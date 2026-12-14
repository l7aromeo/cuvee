//! Debug registers for a process whose processor has none.
//!
//! Rosetta has no debug registers. Wine keeps each thread's Dr0 to Dr3, Dr6
//! and Dr7 in the thread's TEB, and the shim makes Wine read them back from
//! there; this module decides what those values mean. A breakpoint is
//! watched by taking an access away from its 4 KiB page: execute for an
//! instruction breakpoint, write for a write breakpoint, every access for a
//! read/write one. A fault on such a page is a hit or a miss. A hit becomes
//! the debug exception the processor would raise. A miss opens the page for
//! one instruction, with the trap flag set, and the trap after it closes the
//! page again.
//!
//! Instruction breakpoints are faults, reported before the instruction runs;
//! data breakpoints are traps, reported after it (SDM p3828-3829).

use crate::insn::Access;
use crate::memory::{Protection, overlaps, page_of};

#[cfg(test)]
mod tests;

/// The breakpoint registers, Dr0 to Dr3.
pub const BREAKPOINTS: usize = 4;

/// The registers kept per thread, in the order of Wine's TEB slots and the
/// x64 `CONTEXT`: Dr0, Dr1, Dr2, Dr3, Dr6, Dr7.
pub const SLOTS: usize = 6;

/// Dr6's slot.
const DR6: usize = 4;

/// Dr7's slot.
const DR7: usize = 5;

/// The bits Dr6 reads as 1 when no condition clears them: 4 to 11 and 16
/// to 31 (SDM p3824).
pub const DR6_FIXED: u64 = 0xffff_0ff0;

/// Dr6.BS: the exception came from the trap flag (SDM p3824).
pub const DR6_SINGLE_STEP: u64 = 1 << 14;

/// RFLAGS.TF, the trap flag: a debug exception after each instruction
/// (SDM p3830).
pub const TRAP_FLAG: u64 = 1 << 8;

/// RFLAGS.RF, the resume flag: instruction breakpoints are ignored for the
/// next instruction (SDM p3828).
pub const RESUME_FLAG: u64 = 1 << 16;

/// Dr6 after a debug exception: the fixed bits, B0 to B3 for the
/// breakpoints `hits` names, and BS when the trap flag raised it.
fn dr6_value(hits: u64, single_step: bool) -> u64 {
    let bs = if single_step { DR6_SINGLE_STEP } else { 0 };
    DR6_FIXED | hits | bs
}

/// What a breakpoint watches: Dr7's R/W field (SDM p3825-3826).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// R/W 00: executing the instruction at the address.
    Execute,
    /// R/W 01: writing the range.
    Write,
    /// R/W 11: reading or writing the range.
    ReadWrite,
}

/// One enabled breakpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Breakpoint {
    /// 0 to 3, the register holding the address.
    pub index: usize,
    /// What it watches.
    pub kind: Kind,
    /// The first byte watched.
    pub start: u64,
    /// The bytes watched: 1 for an instruction breakpoint; 1, 2, 4 or 8 for
    /// a data breakpoint.
    pub len: u64,
}

impl Breakpoint {
    /// The page whose protection watches it. A data range is aligned to its
    /// length, so it never crosses a page.
    #[must_use]
    pub fn page(&self) -> u64 {
        page_of(self.start)
    }

    /// The access taken away from its page.
    #[must_use]
    pub fn removal(&self) -> Protection {
        match self.kind {
            Kind::Execute => Protection::EXECUTE,
            Kind::Write => Protection::WRITE,
            Kind::ReadWrite => Protection::ALL,
        }
    }
}

/// One thread's Dr0 to Dr3, Dr6 and Dr7.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DebugRegisters {
    /// Dr0, Dr1, Dr2, Dr3, Dr6, Dr7.
    pub slots: [u64; SLOTS],
}

impl DebugRegisters {
    /// Breakpoint `index`, if Dr7 enables it locally or globally and it is
    /// not an I/O breakpoint, which a user-mode program cannot hit.
    #[must_use]
    pub fn breakpoint(&self, index: usize) -> Option<Breakpoint> {
        if index >= BREAKPOINTS {
            return None;
        }
        let dr7 = self.slots[DR7];
        // L0 and G0 are bits 0 and 1, L1 and G1 bits 2 and 3, and so on.
        if (dr7 >> (2 * index)) & 0b11 == 0 {
            return None;
        }
        // R/W0 is bits 16-17 and LEN0 bits 18-19; each next pair is 4 bits on.
        let control = dr7 >> (16 + 4 * index);
        let address = self.slots[index];
        let kind = match control & 0b11 {
            0b00 => {
                return Some(Breakpoint {
                    index,
                    kind: Kind::Execute,
                    start: address,
                    len: 1,
                });
            }
            0b01 => Kind::Write,
            0b11 => Kind::ReadWrite,
            _ => return None,
        };
        let len = match (control >> 2) & 0b11 {
            0b00 => 1,
            0b01 => 2,
            0b10 => 8,
            _ => 4,
        };
        // The processor masks the low address bits to the length (SDM p3826).
        Some(Breakpoint {
            index,
            kind,
            start: address & !(len - 1),
            len,
        })
    }

    /// The enabled breakpoints.
    pub fn breakpoints(&self) -> impl Iterator<Item = Breakpoint> + '_ {
        (0..BREAKPOINTS).filter_map(|index| self.breakpoint(index))
    }

    /// The instruction breakpoint at `rip`, if any: the lowest-numbered one.
    #[must_use]
    pub fn execute_hit(&self, rip: u64) -> Option<usize> {
        self.breakpoints()
            .find(|b| b.kind == Kind::Execute && b.start == rip)
            .map(|b| b.index)
    }

    /// Dr6's B0 to B3 bits for the data breakpoints `accesses` hit.
    #[must_use]
    pub fn data_hits(&self, accesses: &[Access]) -> u64 {
        let mut bits = 0;
        for breakpoint in self.breakpoints() {
            let writes_only = match breakpoint.kind {
                Kind::Execute => continue,
                Kind::Write => true,
                Kind::ReadWrite => false,
            };
            let hit = accesses.iter().any(|a| {
                (a.write || !writes_only)
                    && overlaps(a.start, a.len, breakpoint.start, breakpoint.len)
            });
            if hit {
                bits |= 1 << breakpoint.index;
            }
        }
        bits
    }

    /// Every access these breakpoints take away from `page`.
    #[must_use]
    pub fn removal_on(&self, page: u64) -> Protection {
        self.breakpoints()
            .filter(|b| b.page() == page)
            .fold(Protection::NONE, |all, b| all.with(b.removal()))
    }

    /// Dr6, which a hit sets.
    #[must_use]
    pub fn dr6(&self) -> u64 {
        self.slots[DR6]
    }

    /// Sets Dr6.
    pub fn set_dr6(&mut self, value: u64) {
        self.slots[DR6] = value;
    }
}

/// The most pages one stepped instruction opens: its code may cross a page,
/// each of two memory operands may, and the stack is one more.
const MAX_OPEN_PAGES: usize = 8;

/// Pages, without repeats, in a fixed array.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pages {
    items: [u64; MAX_OPEN_PAGES],
    len: usize,
}

impl Pages {
    /// The pages.
    #[must_use]
    pub fn as_slice(&self) -> &[u64] {
        &self.items[..self.len]
    }

    /// Adds a page unless it is there; `false` when full.
    fn add(&mut self, page: u64) -> bool {
        if self.as_slice().contains(&page) {
            return true;
        }
        if self.len == MAX_OPEN_PAGES {
            return false;
        }
        self.items[self.len] = page;
        self.len += 1;
        true
    }
}

/// How many threads may be armed before they start. A thread is in the
/// table only from the `SetThreadContext` that arms it while it has not
/// run, until its first `NtContinue`; programs arm few threads that way at
/// a time.
pub const PENDING_THREADS: usize = 16;

/// Debug registers set on threads that have not started, by thread id.
/// Such a thread has no TEB to hold them yet; it takes them when it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pending {
    /// Thread id and registers; id 0 marks a free entry, as no thread has it.
    entries: [(u64, DebugRegisters); PENDING_THREADS],
}

impl Default for Pending {
    fn default() -> Self {
        Self::new()
    }
}

impl Pending {
    /// An empty table, made in a `static`.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: [(0, DebugRegisters { slots: [0; SLOTS] }); PENDING_THREADS],
        }
    }

    /// Sets `thread`'s registers, replacing earlier ones; `false` when the
    /// id is 0 or the table is full.
    pub fn set(&mut self, thread: u64, registers: DebugRegisters) -> bool {
        if thread == 0 {
            return false;
        }
        let entry = match self.entries.iter().position(|e| e.0 == thread) {
            Some(index) => index,
            None => match self.entries.iter().position(|e| e.0 == 0) {
                Some(index) => index,
                None => return false,
            },
        };
        self.entries[entry] = (thread, registers);
        true
    }

    /// `thread`'s registers, if set.
    #[must_use]
    pub fn get(&self, thread: u64) -> Option<DebugRegisters> {
        let entry = self.entries.iter().find(|e| thread != 0 && e.0 == thread)?;
        Some(entry.1)
    }

    /// Takes `thread`'s registers out of the table.
    pub fn take(&mut self, thread: u64) -> Option<DebugRegisters> {
        let entry = self
            .entries
            .iter_mut()
            .find(|e| thread != 0 && e.0 == thread)?;
        let registers = entry.1;
        *entry = (0, DebugRegisters::default());
        Some(registers)
    }
}

/// An instruction running with its pages open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Step {
    pages: Pages,
    /// The program had set the trap flag itself.
    program_trap: bool,
    /// Where the instruction pushes RFLAGS, if it does.
    pushed_flags: Option<u64>,
}

/// A fault on a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageFault {
    /// The address the processor could not access.
    pub address: u64,
    /// The access was an instruction fetch.
    pub fetch: bool,
    /// Some thread's breakpoint has taken an access away from its page.
    pub armed: bool,
}

/// The instruction that faulted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Faulting<'a> {
    /// Its address.
    pub rip: u64,
    /// RFLAGS.
    pub rflags: u64,
    /// The memory it touches.
    pub accesses: &'a [Access],
    /// Where it pushes RFLAGS, if it does.
    pub pushed_flags: Option<u64>,
}

/// Where the signal goes after the handler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// To Wine's handler, as it came.
    Pass,
    /// Back to the program.
    Resume,
    /// To Wine's handler as a debug exception, which Wine reports as
    /// `EXCEPTION_SINGLE_STEP`.
    Report,
}

/// What the handler does with a signal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// Where the signal goes.
    pub action: Action,
    /// The value to store in the thread's Dr6.
    pub dr6: Option<u64>,
    /// A page to open, with its original protection, for one instruction.
    pub open: Option<u64>,
    /// Pages to close again, back to their watched protection.
    pub close: Pages,
    /// Set (`true`) or clear the trap flag in the thread state.
    pub trap_flag: Option<bool>,
    /// The address of an RFLAGS the instruction pushed, whose trap flag to
    /// clear.
    pub clear_pushed_trap: Option<u64>,
}

impl Outcome {
    /// Nothing to change.
    fn only(action: Action) -> Self {
        Self {
            action,
            dr6: None,
            open: None,
            close: Pages::default(),
            trap_flag: None,
            clear_pushed_trap: None,
        }
    }
}

/// One thread's breakpoints and where it is in stepping an instruction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Thread {
    /// The registers the thread set.
    pub registers: DebugRegisters,
    /// The resume flag: the instruction breakpoint at this address is not
    /// taken once.
    skip: Option<u64>,
    step: Option<Step>,
    /// B0 to B3 of data breakpoints the stepped instruction hit.
    pending: u64,
}

impl Thread {
    /// Whether the thread holds nothing worth keeping: no breakpoint
    /// registers, no skip, no step. Its slot can then be given back.
    #[must_use]
    pub fn holds_nothing(&self) -> bool {
        self.registers.breakpoints().next().is_none() && self.skip.is_none() && self.step.is_none()
    }

    /// Whether an instruction is running with pages open.
    #[must_use]
    pub fn is_stepping(&self) -> bool {
        self.step.is_some()
    }

    /// A page fault: a hit, a miss, or not a watched page.
    pub fn on_fault(&mut self, fault: PageFault, faulting: &Faulting<'_>) -> Outcome {
        if !fault.armed {
            return self.end_step(Action::Pass);
        }
        if fault.fetch && fault.address == faulting.rip && !self.is_stepping() {
            if self.skip.take() == Some(faulting.rip) {
                return self.open(fault.address, faulting);
            }
            if let Some(index) = self.registers.execute_hit(faulting.rip) {
                let mut outcome = Outcome::only(Action::Report);
                outcome.dr6 = Some(dr6_value(1 << index, false));
                return outcome;
            }
        } else if !fault.fetch {
            self.pending |= self.registers.data_hits(faulting.accesses);
        }
        self.open(fault.address, faulting)
    }

    /// Opens the page holding `address` for one instruction.
    fn open(&mut self, address: u64, faulting: &Faulting<'_>) -> Outcome {
        let page = page_of(address);
        let step = self.step.get_or_insert(Step {
            pages: Pages::default(),
            program_trap: faulting.rflags & TRAP_FLAG != 0,
            pushed_flags: faulting.pushed_flags,
        });
        // A fault on a page this step has already opened is the page's own
        // protection refusing the access: a real fault, for Wine.
        if step.pages.as_slice().contains(&page) || !step.pages.add(page) {
            return self.end_step(Action::Pass);
        }
        let mut outcome = Outcome::only(Action::Resume);
        outcome.open = Some(page);
        outcome.trap_flag = Some(true);
        outcome
    }

    /// A trap, numbered `number` (1 for a single step): the end of a stepped
    /// instruction, or not one of this library's.
    pub fn on_trap(&mut self, number: u32) -> Outcome {
        /// #DB, which the trap flag raises.
        const DEBUG: u32 = 1;
        let Some(step) = self.step.take() else {
            return Outcome::only(Action::Pass);
        };
        let hits = std::mem::take(&mut self.pending);
        let mut outcome = Outcome::only(Action::Resume);
        outcome.close = step.pages;
        if !step.program_trap {
            outcome.trap_flag = Some(false);
            outcome.clear_pushed_trap = step.pushed_flags;
        }
        if number != DEBUG {
            outcome.action = Action::Pass;
            return outcome;
        }
        if hits != 0 || step.program_trap {
            outcome.action = Action::Report;
            outcome.dr6 = Some(dr6_value(hits, step.program_trap));
        }
        outcome
    }

    /// Ends a step the instruction did not finish, because it raised a fault
    /// of its own, and sends the signal to `action`.
    fn end_step(&mut self, action: Action) -> Outcome {
        let mut outcome = Outcome::only(action);
        if let Some(step) = self.step.take() {
            self.pending = 0;
            outcome.close = step.pages;
            if !step.program_trap {
                outcome.trap_flag = Some(false);
            }
        }
        outcome
    }

    /// Any other signal while an instruction steps: the instruction raised
    /// it, so the step ends and Wine gets the signal.
    pub fn on_other_signal(&mut self) -> Outcome {
        self.end_step(Action::Pass)
    }

    /// The thread continues with a context: `NtContinue`, or an exception
    /// handler's return. `registers` is there when the context carries debug
    /// registers. With the resume flag set at an instruction breakpoint, that
    /// breakpoint is not taken once.
    pub fn on_continue(&mut self, registers: Option<DebugRegisters>, rflags: u64, rip: u64) {
        if let Some(registers) = registers {
            self.registers = registers;
        }
        let resume = rflags & RESUME_FLAG != 0;
        self.skip = (resume && self.registers.execute_hit(rip).is_some()).then_some(rip);
    }
}

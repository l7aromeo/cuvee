//! The signal handler in front of Wine's, and the calls Wine makes through
//! the shim: `sigaction`, `mprotect`, `mmap` and `munmap`.
//!
//! The handler is async-signal-safe: it allocates nothing, takes only the
//! shim's lock (which blocks signals while held) and prints nothing.

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use cuvee_cpu::debug::{Action, DebugRegisters, Faulting, Outcome, PageFault, TRAP_FLAG};
use cuvee_cpu::fault::{self, Illegal, trap};
use cuvee_cpu::insn::{self, Accesses, FaultingAccess, MAX_INSTRUCTION_LEN, Registers};
use cuvee_cpu::memory::{PAGE_SIZE, Protection, page_of};

use crate::{darwin, state};

/// The machine context a SA_SIGINFO handler gets: exception state, thread
/// state, float state.
type MachineContext = libc::__darwin_mcontext64;

/// The signals the handler sits in front of.
const SIGNALS: [i32; 4] = [libc::SIGILL, libc::SIGSEGV, libc::SIGBUS, libc::SIGTRAP];

/// The highest signal number, plus one.
const NSIG: usize = 32;

/// The page-fault error code's I/D bit: the access was an instruction fetch
/// (SDM p3298).
const ERROR_FETCH: u32 = 1 << 4;

/// The page-fault error code's W/R bit: the access was a write (SDM p3298).
const ERROR_WRITE: u32 = 1 << 1;

/// `si_code` of a single-step trap.
const TRAP_TRACE: i32 = 2;

/// `si_code` of a fault on an address with no mapping.
const SEGV_MAPERR: i32 = 1;

/// Where Wine keeps a thread's Dr0, Dr1, Dr2, Dr3, Dr6 and Dr7: the TEB's
/// `amd64_thread_data` (`signal_x86_64.c`).
const TEB_DEBUG_REGISTERS: usize = 0x2f0;

/// Wine's handler for each signal, as Wine installed it. Stored whole as
/// three words, so the handler reads it without a lock.
static WINE: [[AtomicUsize; 3]; NSIG] = [const { [const { AtomicUsize::new(0) }; 3] }; NSIG];

/// libSystem's `sigaction`, `mprotect`, `mmap` and `munmap`.
pub(crate) static REAL_SIGACTION: AtomicUsize = AtomicUsize::new(0);
pub(crate) static REAL_MPROTECT: AtomicUsize = AtomicUsize::new(0);
pub(crate) static REAL_MMAP: AtomicUsize = AtomicUsize::new(0);
pub(crate) static REAL_MUNMAP: AtomicUsize = AtomicUsize::new(0);

/// Counts for `CUVEE_TRACE`.
pub(crate) static RAN: AtomicU64 = AtomicU64::new(0);
pub(crate) static HITS: AtomicU64 = AtomicU64::new(0);
pub(crate) static STEPS: AtomicU64 = AtomicU64::new(0);
pub(crate) static PASSED: AtomicU64 = AtomicU64::new(0);

type SigactionFn = unsafe extern "C" fn(i32, *const libc::sigaction, *mut libc::sigaction) -> i32;
type MprotectFn = unsafe extern "C" fn(*mut c_void, usize, i32) -> i32;
type MmapFn = unsafe extern "C" fn(*mut c_void, usize, i32, i32, i32, libc::off_t) -> *mut c_void;
type MunmapFn = unsafe extern "C" fn(*mut c_void, usize) -> i32;

/// The TEB of the running thread. On macOS Wine keeps it in TSD slot 6,
/// so `%gs:0x30` is the TEB in Windows and Unix code alike.
pub(crate) fn current_teb() -> usize {
    let teb: usize;
    // SAFETY: reads one word at %gs:0x30, the thread's own TSD slot 6, which
    // macOS maps for every thread; it writes only the output register.
    unsafe {
        std::arch::asm!("mov {}, gs:[0x30]", out(reg) teb, options(nostack, readonly, preserves_flags))
    };
    teb
}

/// Reads a thread's debug registers from Wine's TEB slots.
///
/// # Safety
///
/// `teb` is a live TEB: the running thread's, or one Wine's own
/// `NtQueryInformationThread` returned for a thread that has not ended.
pub(crate) unsafe fn teb_registers(teb: usize) -> DebugRegisters {
    let base = (teb + TEB_DEBUG_REGISTERS) as *const u64;
    DebugRegisters {
        slots: std::array::from_fn(|i| {
            // SAFETY: the caller's contract; the slots lie inside the TEB,
            // which Wine keeps mapped while the thread lives.
            unsafe { base.add(i).read_volatile() }
        }),
    }
}

/// Writes a thread's debug registers to Wine's TEB slots.
///
/// # Safety
///
/// As [`teb_registers`].
pub(crate) unsafe fn set_teb_registers(teb: usize, registers: DebugRegisters) {
    let base = (teb + TEB_DEBUG_REGISTERS) as *mut u64;
    for (i, value) in registers.slots.into_iter().enumerate() {
        // SAFETY: the caller's contract; Wine reads these slots only when it
        // builds a context, and writes them only where the hooks do.
        unsafe { base.add(i).write_volatile(value) };
    }
}

/// Copies up to `out.len()` bytes from `address` without faulting: stops at
/// the first page that cannot be read. Returns the count copied.
pub(crate) fn copy_from(address: u64, out: &mut [u8]) -> usize {
    let mut done = 0;
    while done < out.len() {
        let at = address.wrapping_add(done as u64);
        let in_page = (PAGE_SIZE - (at - page_of(at))) as usize;
        let want = in_page.min(out.len() - done);
        let got = darwin::read(at, &mut out[done..done + want]);
        if got == 0 {
            break;
        }
        done += got;
    }
    done
}

/// Whether the byte at `address` can be read.
fn readable(address: u64) -> bool {
    copy_from(address, &mut [0]) == 1
}

/// The core's register view of a thread state.
fn registers_of(ss: &libc::__darwin_x86_thread_state64) -> Registers {
    Registers {
        gpr: [
            ss.__rax, ss.__rcx, ss.__rdx, ss.__rbx, ss.__rsp, ss.__rbp, ss.__rsi, ss.__rdi,
            ss.__r8, ss.__r9, ss.__r10, ss.__r11, ss.__r12, ss.__r13, ss.__r14, ss.__r15,
        ],
        rip: ss.__rip,
    }
}

/// The general-purpose register with encoding number `index`.
fn gpr_mut(ss: &mut libc::__darwin_x86_thread_state64, index: usize) -> Option<&mut u64> {
    Some(match index {
        0 => &mut ss.__rax,
        1 => &mut ss.__rcx,
        2 => &mut ss.__rdx,
        3 => &mut ss.__rbx,
        4 => &mut ss.__rsp,
        5 => &mut ss.__rbp,
        6 => &mut ss.__rsi,
        7 => &mut ss.__rdi,
        8 => &mut ss.__r8,
        9 => &mut ss.__r9,
        10 => &mut ss.__r10,
        11 => &mut ss.__r11,
        12 => &mut ss.__r12,
        13 => &mut ss.__r13,
        14 => &mut ss.__r14,
        15 => &mut ss.__r15,
        _ => return None,
    })
}

/// The processor the thread runs on, as Wine's NtGetCurrentProcessorNumber
/// reads it.
fn processor_number() -> u64 {
    let mut cpu = 0;
    // SAFETY: writes the number to a live local.
    unsafe { libc::pthread_cpu_number_np(&mut cpu) };
    cpu as u64
}

/// A value from the system's random source, as RDSEED gives one, or `None`
/// when the source gave none.
fn random_seed() -> Option<u64> {
    let mut seed = [0u8; 8];
    // SAFETY: getentropy writes at most the 8 bytes it is given, into a live
    // local; it is a system call, safe in a signal handler.
    let status = unsafe { libc::getentropy(seed.as_mut_ptr().cast(), seed.len()) };
    (status == 0).then(|| u64::from_ne_bytes(seed))
}

/// The handler for SIGILL, SIGSEGV, SIGBUS and SIGTRAP.
pub(crate) extern "C" fn handle(signal: i32, info: *mut libc::siginfo_t, context: *mut c_void) {
    let uc = context.cast::<libc::ucontext_t>();
    // SAFETY: the kernel passes a SA_SIGINFO handler a valid ucontext whose
    // machine context it owns until the handler returns; nothing else holds
    // a reference to it on this thread.
    let mc: &mut MachineContext = unsafe { &mut *(*uc).uc_mcontext };
    let teb = current_teb();
    match signal {
        libc::SIGILL => on_illegal(info, context, mc, teb),
        libc::SIGTRAP => on_trap(info, context, mc, teb),
        _ => on_fault(signal, info, context, mc, teb),
    }
}

fn on_illegal(
    info: *mut libc::siginfo_t,
    context: *mut c_void,
    mc: &mut MachineContext,
    teb: usize,
) {
    let mut bytes = [0; MAX_INSTRUCTION_LEN];
    let len = copy_from(mc.__ss.__rip, &mut bytes);
    let registers = registers_of(&mc.__ss);
    match fault::on_illegal(&bytes[..len], &registers, readable) {
        Illegal::Skip { len } => {
            mc.__ss.__rip = mc.__ss.__rip.wrapping_add(len);
            RAN.fetch_add(1, Ordering::Relaxed);
        }
        Illegal::ProcessorNumber { register, len } => {
            if let Some(slot) = gpr_mut(&mut mc.__ss, register) {
                *slot = processor_number();
            }
            mc.__ss.__rip = mc.__ss.__rip.wrapping_add(len);
            RAN.fetch_add(1, Ordering::Relaxed);
        }
        Illegal::Seed {
            register,
            width,
            len,
        } => {
            let rflags = mc.__ss.__rflags;
            if let Some(slot) = gpr_mut(&mut mc.__ss, register) {
                let (value, rflags) = fault::seeded(*slot, rflags, width, random_seed());
                *slot = value;
                mc.__ss.__rflags = rflags;
            }
            mc.__ss.__rip = mc.__ss.__rip.wrapping_add(len);
            RAN.fetch_add(1, Ordering::Relaxed);
        }
        Illegal::Raise { fault, operand } => {
            let state = fault.trap_state(operand);
            mc.__es.__trapno = state.number as u16;
            mc.__es.__err = state.error;
            mc.__es.__faultvaddr = state.address;
            // SAFETY: `info` is the kernel's siginfo for this signal; the copy
            // is a plain value.
            let mut segv = unsafe { info.read() };
            segv.si_signo = libc::SIGSEGV;
            segv.si_code = SEGV_MAPERR;
            segv.si_addr = state.address as *mut c_void;
            RAN.fetch_add(1, Ordering::Relaxed);
            chain(libc::SIGSEGV, &mut segv, context);
        }
        Illegal::NotOurs => {
            end_step_for_other_signal(mc, teb);
            chain(libc::SIGILL, info, context);
        }
    }
}

fn on_fault(
    signal: i32,
    info: *mut libc::siginfo_t,
    context: *mut c_void,
    mc: &mut MachineContext,
    teb: usize,
) {
    let address = mc.__es.__faultvaddr;
    let (armed, slot) = {
        let mut state = state::lock();
        let armed = state.is_watched(page_of(address));
        let slot = if armed {
            state.claim(teb)
        } else {
            state.slot(teb)
        };
        (armed, slot)
    };
    let Some(slot) = slot else {
        pass_fault(signal, info, context, mc);
        return;
    };
    // SAFETY: this is the slot's own thread, in its signal handler, which
    // cannot run while this thread holds the lock.
    let owned = unsafe { slot.owned() };
    owned.thread.registers = slot.registers();
    let registers = registers_of(&mc.__ss);
    let write = mc.__es.__err & ERROR_WRITE != 0;
    let mut bytes = [0; MAX_INSTRUCTION_LEN];
    let len = copy_from(mc.__ss.__rip, &mut bytes);
    let decoded = insn::decode(&bytes[..len], mc.__ss.__rip);
    let faulting_access = FaultingAccess { address, write };
    let accesses = match &decoded {
        Some(instruction) => insn::accesses(
            instruction,
            &registers,
            &mut owned.analyzer,
            faulting_access,
        ),
        None => {
            let mut only = Accesses::default();
            only.push(insn::Access {
                start: address,
                len: 1,
                write,
            });
            only
        }
    };
    let faulting = Faulting {
        rip: mc.__ss.__rip,
        rflags: mc.__ss.__rflags,
        accesses: accesses.as_slice(),
        pushed_flags: decoded
            .as_ref()
            .and_then(|i| insn::pushed_flags(i, &registers)),
    };
    let fault = PageFault {
        address,
        fetch: mc.__es.__err & ERROR_FETCH != 0,
        armed,
    };
    let outcome = owned.thread.on_fault(fault, &faulting);
    finish(slot, outcome, teb, mc);
    match outcome.action {
        Action::Pass => pass_fault(signal, info, context, mc),
        Action::Resume => {
            STEPS.fetch_add(1, Ordering::Relaxed);
        }
        Action::Report => report(info, context, mc),
    }
}

fn on_trap(info: *mut libc::siginfo_t, context: *mut c_void, mc: &mut MachineContext, teb: usize) {
    let slot = state::lock().slot(teb);
    let Some(slot) = slot else {
        PASSED.fetch_add(1, Ordering::Relaxed);
        chain(libc::SIGTRAP, info, context);
        return;
    };
    // SAFETY: the slot's own thread, in its signal handler.
    let owned = unsafe { slot.owned() };
    let outcome = owned.thread.on_trap(u32::from(mc.__es.__trapno));
    finish(slot, outcome, teb, mc);
    match outcome.action {
        Action::Pass => {
            PASSED.fetch_add(1, Ordering::Relaxed);
            chain(libc::SIGTRAP, info, context);
        }
        Action::Resume => {}
        Action::Report => report(info, context, mc),
    }
}

/// Ends a step the instruction cut short by raising another signal.
fn end_step_for_other_signal(mc: &mut MachineContext, teb: usize) {
    let Some(slot) = state::lock().slot(teb) else {
        return;
    };
    // SAFETY: the slot's own thread, in its signal handler.
    let owned = unsafe { slot.owned() };
    if owned.thread.is_stepping() {
        let outcome = owned.thread.on_other_signal();
        finish(slot, outcome, teb, mc);
    }
}

/// Applies an outcome's changes to the thread state, the pages and the
/// thread's Dr6, and gives the slot back once it holds nothing.
fn finish(slot: &state::Slot, outcome: Outcome, teb: usize, mc: &mut MachineContext) {
    if let Some(address) = outcome.clear_pushed_trap {
        let mut bytes = [0; 8];
        if copy_from(address, &mut bytes) == bytes.len() {
            let flags = u64::from_le_bytes(bytes) & !TRAP_FLAG;
            // SAFETY: the stepped PUSHF just wrote these 8 bytes of the
            // thread's own stack, and its page is still open.
            unsafe { (address as *mut u64).write_unaligned(flags) };
        }
    }
    match outcome.trap_flag {
        Some(true) => mc.__ss.__rflags |= TRAP_FLAG,
        Some(false) => mc.__ss.__rflags &= !TRAP_FLAG,
        None => {}
    }
    if let Some(dr6) = outcome.dr6 {
        let mut registers = slot.registers();
        registers.set_dr6(dr6);
        slot.store(registers);
        // SAFETY: the slot was found by `teb`, which is the running thread's
        // own TEB and not 0.
        let mut in_teb = unsafe { teb_registers(teb) };
        in_teb.set_dr6(dr6);
        // SAFETY: as above.
        unsafe { set_teb_registers(teb, in_teb) };
        HITS.fetch_add(1, Ordering::Relaxed);
    }
    let mut state = state::lock();
    if let Some(page) = outcome.open {
        // The page is open to every thread until this one's instruction ends,
        // so another thread touching it meanwhile is not caught. Closing that
        // window would mean stopping every other thread for each stepped
        // instruction, which can deadlock one stopped inside Rosetta.
        state.open(page);
    }
    for &page in outcome.close.as_slice() {
        state.close(page);
    }
    // SAFETY: the slot's own thread; the lock is held, so its handler cannot
    // run again before this reference ends.
    if unsafe { slot.owned() }.thread.holds_nothing()
        && slot.registers().breakpoints().next().is_none()
    {
        state.release(teb);
    }
}

/// Hands Wine a debug exception at the current instruction.
fn report(info: *mut libc::siginfo_t, context: *mut c_void, mc: &mut MachineContext) {
    mc.__es.__trapno = trap::DEBUG as u16;
    mc.__es.__err = 0;
    // SAFETY: `info` is the kernel's siginfo for this signal; the copy is a
    // plain value.
    let mut debug = unsafe { info.read() };
    debug.si_signo = libc::SIGTRAP;
    debug.si_code = TRAP_TRACE;
    chain(libc::SIGTRAP, &mut debug, context);
}

/// Hands Wine a fault as it came, with #GP for a non-canonical address.
fn pass_fault(
    signal: i32,
    info: *mut libc::siginfo_t,
    context: *mut c_void,
    mc: &mut MachineContext,
) {
    if let Some(number) = fault::corrected_trap(u32::from(mc.__es.__trapno), mc.__es.__faultvaddr) {
        mc.__es.__trapno = number as u16;
        mc.__es.__err = 0;
    }
    PASSED.fetch_add(1, Ordering::Relaxed);
    chain(signal, info, context);
}

/// Runs the handler Wine installed for `signal`, or the default action.
fn chain(signal: i32, info: *mut libc::siginfo_t, context: *mut c_void) {
    let Some(entry) = WINE.get(signal as usize) else {
        return;
    };
    let handler = entry[0].load(Ordering::Acquire);
    let flags = entry[2].load(Ordering::Acquire) as i32;
    if handler == libc::SIG_IGN {
        return;
    }
    if handler == libc::SIG_DFL {
        let default = libc::sigaction {
            sa_sigaction: libc::SIG_DFL,
            sa_mask: 0,
            sa_flags: 0,
        };
        // SAFETY: installs the default action with a live, complete struct;
        // returning then re-runs the faulting instruction or delivers the
        // signal again, which ends the process as it would have without
        // the shim.
        unsafe { real_sigaction(signal, &default, ptr::null_mut()) };
        if signal == libc::SIGTRAP {
            // SAFETY: raise is async-signal-safe.
            unsafe { libc::raise(signal) };
        }
        return;
    }
    if flags & libc::SA_SIGINFO != 0 {
        // SAFETY: Wine installed this SA_SIGINFO handler for `signal`; it gets
        // the same three arguments the kernel would give it.
        let wine: extern "C" fn(i32, *mut libc::siginfo_t, *mut c_void) =
            unsafe { std::mem::transmute(handler) };
        wine(signal, info, context);
    } else {
        // SAFETY: Wine installed this one-argument handler for `signal`.
        let wine: extern "C" fn(i32) = unsafe { std::mem::transmute(handler) };
        wine(signal);
    }
}

/// libSystem's sigaction.
///
/// # Safety
///
/// As `sigaction(2)`.
unsafe fn real_sigaction(
    signal: i32,
    action: *const libc::sigaction,
    old: *mut libc::sigaction,
) -> i32 {
    let address = REAL_SIGACTION.load(Ordering::Acquire);
    if address == 0 {
        return -1;
    }
    // SAFETY: the address is libSystem's sigaction, found by dlsym.
    let real: SigactionFn = unsafe { std::mem::transmute(address) };
    // SAFETY: the caller's contract.
    unsafe { real(signal, action, old) }
}

/// Wine's `sigaction`: for the four signals, records Wine's action and
/// installs the shim's handler in its place, with Wine's flags and mask.
///
/// # Safety
///
/// As `sigaction(2)`.
pub(crate) unsafe extern "C" fn sigaction(
    signal: i32,
    action: *const libc::sigaction,
    old: *mut libc::sigaction,
) -> i32 {
    if !SIGNALS.contains(&signal) || action.is_null() {
        // SAFETY: the caller's contract.
        return unsafe { real_sigaction(signal, action, old) };
    }
    let entry = &WINE[signal as usize];
    if !old.is_null() {
        let previous = libc::sigaction {
            sa_sigaction: entry[0].load(Ordering::Acquire),
            sa_mask: entry[1].load(Ordering::Acquire) as libc::sigset_t,
            sa_flags: entry[2].load(Ordering::Acquire) as i32,
        };
        // SAFETY: the caller passed a writable sigaction.
        unsafe { old.write(previous) };
    }
    // SAFETY: the caller passed a readable sigaction.
    let wine = unsafe { action.read() };
    entry[1].store(wine.sa_mask as usize, Ordering::Release);
    entry[2].store(wine.sa_flags as usize, Ordering::Release);
    entry[0].store(wine.sa_sigaction, Ordering::Release);
    let ours = libc::sigaction {
        sa_sigaction: handle as *const () as usize,
        sa_mask: wine.sa_mask,
        sa_flags: wine.sa_flags | libc::SA_SIGINFO,
    };
    // SAFETY: installs a complete action for a valid signal.
    unsafe { real_sigaction(signal, &ours, ptr::null_mut()) }
}

/// Wine's `mprotect`: the new protection becomes the original of any
/// watched page in the range, which then loses its accesses again.
///
/// # Safety
///
/// As `mprotect(2)`.
pub(crate) unsafe extern "C" fn mprotect(address: *mut c_void, len: usize, protection: i32) -> i32 {
    // SAFETY: the address is libSystem's mprotect, found by dlsym.
    let real: MprotectFn = unsafe { std::mem::transmute(REAL_MPROTECT.load(Ordering::Acquire)) };
    let mut state = state::lock();
    // SAFETY: the caller's contract.
    let result = unsafe { real(address, len, protection) };
    if result == 0 {
        state.protected(
            address as u64,
            len as u64,
            Protection(protection as u32 & Protection::ALL.0),
        );
    }
    result
}

/// Wine's `mmap`: a new mapping over a watched page, fixed or placed where
/// an unmapped one was, gives it a new original protection.
///
/// # Safety
///
/// As `mmap(2)`.
pub(crate) unsafe extern "C" fn mmap(
    address: *mut c_void,
    len: usize,
    protection: i32,
    flags: i32,
    fd: i32,
    offset: libc::off_t,
) -> *mut c_void {
    // SAFETY: the address is libSystem's mmap, found by dlsym.
    let real: MmapFn = unsafe { std::mem::transmute(REAL_MMAP.load(Ordering::Acquire)) };
    let mut state = state::lock();
    // SAFETY: the caller's contract.
    let result = unsafe { real(address, len, protection, flags, fd, offset) };
    if result != libc::MAP_FAILED {
        state.protected(
            result as u64,
            len as u64,
            Protection(protection as u32 & Protection::ALL.0),
        );
    }
    result
}

/// Wine's `munmap`: an unmapped watched page has nothing to protect.
///
/// # Safety
///
/// As `munmap(2)`.
pub(crate) unsafe extern "C" fn munmap(address: *mut c_void, len: usize) -> i32 {
    // SAFETY: the address is libSystem's munmap, found by dlsym.
    let real: MunmapFn = unsafe { std::mem::transmute(REAL_MUNMAP.load(Ordering::Acquire)) };
    let mut state = state::lock();
    // SAFETY: the caller's contract.
    let result = unsafe { real(address, len) };
    if result == 0 {
        state.protected(address as u64, len as u64, Protection::NONE);
    }
    result
}

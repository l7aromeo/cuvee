//! What the shim remembers: each thread's slot and each watched page.
//!
//! Every change happens under one spin lock, taken with all signals
//! blocked, so a signal handler can take it too without waiting on its own
//! thread. Nothing under the lock allocates: tables grow before it is taken.

use std::cell::UnsafeCell;
use std::ops::{Deref, DerefMut};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, AtomicUsize, Ordering};

use cuvee_cpu::debug::{DebugRegisters, Pending, SLOTS, Thread};
use cuvee_cpu::insn::{self, Analyzer};
use cuvee_cpu::memory::{PAGE_SIZE, Protection};

/// Slots added at a time.
const CHUNK: usize = 64;

/// Free slots kept ready, for threads that fault on a watched page before
/// they ever set a breakpoint. Each holds a slot only while it steps.
const SPARE: usize = 32;

/// The breakpoints of one thread, plus a page per breakpoint for which a
/// fault may open the page.
const PAGES_PER_THREAD: usize = 2 * cuvee_cpu::debug::BREAKPOINTS;

/// One thread's slot.
pub(crate) struct Slot {
    /// The thread's TEB, 0 when the slot is free.
    teb: AtomicUsize,
    /// Dr0 to Dr3, Dr6, Dr7 as the thread or another set them.
    registers: [AtomicU64; SLOTS],
    /// Touched only by the thread whose TEB `teb` holds.
    owned: UnsafeCell<Owned>,
}

/// What only the slot's own thread reads and writes.
pub(crate) struct Owned {
    pub(crate) thread: Thread,
    pub(crate) analyzer: Analyzer,
}

// SAFETY: `teb` and `registers` are atomics. `owned` is reached only through
// `Slot::owned`, whose contract is that the caller is the thread the slot
// belongs to, with the lock held or inside its own signal handler, which
// never runs while that thread holds the lock (the lock blocks signals).
unsafe impl Sync for Slot {}

impl Slot {
    fn new() -> Self {
        Self {
            teb: AtomicUsize::new(0),
            registers: Default::default(),
            owned: UnsafeCell::new(Owned {
                thread: Thread::default(),
                analyzer: insn::analyzer(),
            }),
        }
    }

    /// The registers last stored.
    pub(crate) fn registers(&self) -> DebugRegisters {
        DebugRegisters {
            slots: std::array::from_fn(|i| self.registers[i].load(Ordering::Acquire)),
        }
    }

    /// Stores the registers.
    pub(crate) fn store(&self, registers: DebugRegisters) {
        for (slot, value) in self.registers.iter().zip(registers.slots) {
            slot.store(value, Ordering::Release);
        }
    }

    /// The thread's own state.
    ///
    /// # Safety
    ///
    /// The caller is the thread this slot belongs to, and no other reference
    /// from this call is alive: it is called once per handler or hook, and
    /// a hook calls it with the lock held, so its own handler cannot run.
    #[allow(clippy::mut_from_ref)]
    pub(crate) unsafe fn owned(&self) -> &mut Owned {
        // SAFETY: the caller's contract above: one thread, one live reference.
        unsafe { &mut *self.owned.get() }
    }
}

/// A batch of slots, linked newest first and never freed.
struct Chunk {
    slots: [Slot; CHUNK],
    next: *mut Chunk,
}

/// The newest chunk.
static CHUNKS: AtomicPtr<Chunk> = AtomicPtr::new(ptr::null_mut());

/// Every slot, newest chunk first.
fn slots() -> impl Iterator<Item = &'static Slot> {
    let mut chunk = CHUNKS.load(Ordering::Acquire);
    std::iter::from_fn(move || {
        // SAFETY: a chunk is leaked when it is linked in and never freed or
        // unlinked, so a non-null pointer read from the list stays valid for
        // the process's life.
        let current = unsafe { chunk.as_ref() }?;
        chunk = current.next;
        Some(current)
    })
    .flat_map(|c| c.slots.iter())
}

/// Adds a chunk when fewer than [`SPARE`] slots are free. Allocates, so call
/// it outside a signal handler and without the lock.
pub(crate) fn keep_spare_slots() {
    let free = slots()
        .filter(|s| s.teb.load(Ordering::Acquire) == 0)
        .count();
    if free >= SPARE {
        return;
    }
    let chunk = Box::into_raw(Box::new(Chunk {
        slots: std::array::from_fn(|_| Slot::new()),
        next: ptr::null_mut(),
    }));
    let mut head = CHUNKS.load(Ordering::Acquire);
    loop {
        // SAFETY: `chunk` came from Box::into_raw above and is not shared
        // until the exchange below publishes it.
        unsafe { (*chunk).next = head };
        match CHUNKS.compare_exchange(head, chunk, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return,
            Err(now) => head = now,
        }
    }
}

/// A watched page.
#[derive(Clone, Copy)]
struct Page {
    page: u64,
    /// Its protection without Cuvee's change.
    original: Protection,
    /// What breakpoints take away from it.
    removal: Protection,
    /// The protection last set.
    applied: Protection,
    /// Threads running one instruction with it open.
    open: u32,
}

/// What the lock guards.
pub(crate) struct State {
    pages: Vec<Page>,
    /// Registers set on threads that have not started yet.
    pub(crate) pending: Pending,
}

/// The lock and its state.
struct Locked {
    held: AtomicBool,
    state: UnsafeCell<State>,
}

// SAFETY: `state` is reached only through a `Guard`, which exists only while
// `held` is set by its owner.
unsafe impl Sync for Locked {}

static LOCKED: Locked = Locked {
    held: AtomicBool::new(false),
    state: UnsafeCell::new(State {
        pages: Vec::new(),
        pending: Pending::new(),
    }),
};

/// The lock, held; signals are blocked until it drops.
pub(crate) struct Guard {
    mask: libc::sigset_t,
}

/// Takes the lock.
pub(crate) fn lock() -> Guard {
    let mut mask: libc::sigset_t = 0;
    let all: libc::sigset_t = !0;
    // SAFETY: both pointers are to live locals; pthread_sigmask is
    // async-signal-safe.
    unsafe { libc::pthread_sigmask(libc::SIG_BLOCK, &all, &mut mask) };
    while LOCKED
        .held
        .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        std::hint::spin_loop();
    }
    Guard { mask }
}

impl Drop for Guard {
    fn drop(&mut self) {
        LOCKED.held.store(false, Ordering::Release);
        // SAFETY: restores the mask saved by `lock`, from a live field.
        unsafe { libc::pthread_sigmask(libc::SIG_SETMASK, &self.mask, ptr::null_mut()) };
    }
}

impl Deref for Guard {
    type Target = State;
    fn deref(&self) -> &State {
        // SAFETY: this guard holds the lock, so no other reference exists.
        unsafe { &*LOCKED.state.get() }
    }
}

impl DerefMut for Guard {
    fn deref_mut(&mut self) -> &mut State {
        // SAFETY: this guard holds the lock, so no other reference exists.
        unsafe { &mut *LOCKED.state.get() }
    }
}

/// Room for at least `more` pages beyond those watched. Allocates, so call
/// it outside a signal handler and without the lock.
pub(crate) fn reserve_pages(more: usize) {
    loop {
        let (len, capacity) = {
            let state = lock();
            (state.pages.len(), state.pages.capacity())
        };
        if capacity >= len + more {
            return;
        }
        let mut bigger = Vec::with_capacity((len + more).max(2 * capacity));
        let mut state = lock();
        if state.pages.capacity() >= state.pages.len() + more {
            return;
        }
        bigger.extend_from_slice(&state.pages);
        let old = std::mem::replace(&mut state.pages, bigger);
        drop(state);
        drop(old);
    }
}

/// Room for every page the live threads' breakpoints may watch.
pub(crate) fn reserve_for_threads() {
    let live = slots()
        .filter(|s| s.teb.load(Ordering::Acquire) != 0)
        .count()
        + 1;
    reserve_pages(live * PAGES_PER_THREAD);
}

/// Sets a page's protection.
fn protect(page: u64, protection: Protection) {
    // SAFETY: a watched page loses only the accesses a breakpoint names, and
    // the handler gives them back for each instruction that faults on it; an
    // unmapped page makes the call fail, which leaves nothing to protect.
    unsafe { crate::darwin::protect(page, PAGE_SIZE, protection, false) };
}

impl State {
    /// The slot of the thread with this TEB.
    pub(crate) fn slot(&self, teb: usize) -> Option<&'static Slot> {
        if teb == 0 {
            return None;
        }
        slots().find(|s| s.teb.load(Ordering::Acquire) == teb)
    }

    /// The slot of the thread with this TEB, taking a free one if it has
    /// none. `None` when no slot is free.
    pub(crate) fn claim(&mut self, teb: usize) -> Option<&'static Slot> {
        if let Some(slot) = self.slot(teb) {
            return Some(slot);
        }
        if teb == 0 {
            return None;
        }
        let slot = slots().find(|s| s.teb.load(Ordering::Acquire) == 0)?;
        // SAFETY: the slot is free, so no thread owns its state, and the lock
        // keeps any other from claiming it before `teb` is stored.
        unsafe { slot.owned() }.thread = Thread::default();
        slot.store(DebugRegisters::default());
        slot.teb.store(teb, Ordering::Release);
        Some(slot)
    }

    /// Gives a thread's slot back.
    pub(crate) fn release(&mut self, teb: usize) {
        if let Some(slot) = self.slot(teb) {
            slot.store(DebugRegisters::default());
            slot.teb.store(0, Ordering::Release);
        }
    }

    /// Whether a breakpoint takes an access away from `page`.
    pub(crate) fn is_watched(&self, page: u64) -> bool {
        self.pages
            .iter()
            .any(|p| p.page == page && !p.removal.is_empty())
    }

    /// Sets each page's protection from every live thread's breakpoints.
    /// Pages must have been reserved ([`reserve_for_threads`]).
    pub(crate) fn rearm(&mut self) {
        for page in &mut self.pages {
            page.removal = Protection::NONE;
        }
        for slot in slots().filter(|s| s.teb.load(Ordering::Acquire) != 0) {
            for breakpoint in slot.registers().breakpoints() {
                let page = breakpoint.page();
                let index = match self.pages.iter().position(|p| p.page == page) {
                    Some(index) => index,
                    None if self.pages.len() < self.pages.capacity() => {
                        let original = crate::darwin::protection_of(page);
                        self.pages.push(Page {
                            page,
                            original,
                            removal: Protection::NONE,
                            applied: original,
                            open: 0,
                        });
                        self.pages.len() - 1
                    }
                    // No room: the breakpoint stays unwatched until the next
                    // rearm, which reserves room first.
                    None => continue,
                };
                let entry = &mut self.pages[index];
                entry.removal = entry.removal.with(breakpoint.removal());
            }
        }
        for page in &mut self.pages {
            apply(page);
        }
        self.pages.retain(|p| !p.removal.is_empty() || p.open > 0);
    }

    /// Opens `page` for one instruction.
    pub(crate) fn open(&mut self, page: u64) {
        if let Some(entry) = self.pages.iter_mut().find(|p| p.page == page) {
            entry.open += 1;
            apply(entry);
        }
    }

    /// Closes `page` after an instruction.
    pub(crate) fn close(&mut self, page: u64) {
        if let Some(entry) = self.pages.iter_mut().find(|p| p.page == page) {
            entry.open = entry.open.saturating_sub(1);
            apply(entry);
        }
    }

    /// Wine changed the protection of `[start, start + len)` to
    /// `protection`, or mapped it anew with it: that becomes the original,
    /// and watched pages lose their accesses again.
    pub(crate) fn protected(&mut self, start: u64, len: u64, protection: Protection) {
        for page in self
            .pages
            .iter_mut()
            .filter(|p| cuvee_cpu::memory::overlaps(p.page, PAGE_SIZE, start, len))
        {
            page.original = protection;
            page.applied = protection;
            apply(page);
        }
    }
}

/// Sets a page to what it should be now: its original protection while
/// open or unwatched, without the removed accesses otherwise.
fn apply(page: &mut Page) {
    let wanted = if page.open > 0 {
        page.original
    } else {
        page.original.without(page.removal)
    };
    if wanted != page.applied {
        protect(page.page, wanted);
        page.applied = wanted;
    }
}

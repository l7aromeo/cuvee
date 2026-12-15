//! The system calls the shim sees through Wine's system-call table.
//!
//! Wine's own `NtSetContextThread` stores a thread's debug registers in its
//! TEB under Rosetta, and the patched `NtGetContextThread` reads them back
//! for the calling thread. These hooks add what Wine leaves out: other
//! threads' registers, threads armed before they start, watching the pages,
//! the resume flag, and forgetting threads that end.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use cuvee_cpu::debug::{DebugRegisters, RESUME_FLAG, SLOTS};

use crate::handler::{current_teb, set_teb_registers, teb_registers};
use crate::state;

/// Wine's functions the hooks replace, and `NtQueryInformationThread`.
pub(crate) static SET_CONTEXT: AtomicUsize = AtomicUsize::new(0);
pub(crate) static GET_CONTEXT: AtomicUsize = AtomicUsize::new(0);
pub(crate) static CONTINUE: AtomicUsize = AtomicUsize::new(0);
pub(crate) static CONTINUE_EX: AtomicUsize = AtomicUsize::new(0);
pub(crate) static TERMINATE: AtomicUsize = AtomicUsize::new(0);
pub(crate) static QUERY_THREAD: AtomicUsize = AtomicUsize::new(0);

type Nt2 = unsafe extern "C" fn(usize, usize) -> i32;
type QueryFn = unsafe extern "C" fn(usize, i32, *mut c_void, u32, *mut u32) -> i32;

/// `GetCurrentThread()`'s pseudo-handle, (HANDLE)-2.
const CURRENT_THREAD: usize = usize::MAX - 1;

/// `NtTerminateThread`'s handle for the calling thread.
const NO_HANDLE: usize = 0;

/// Offsets in the x64 `CONTEXT` (`winnt.h`).
const CONTEXT_FLAGS: usize = 0x30;
const CONTEXT_EFLAGS: usize = 0x44;
const CONTEXT_DR0: usize = 0x48;
const CONTEXT_RIP: usize = 0xf8;

/// `CONTEXT_DEBUG_REGISTERS` without the architecture bit.
const CONTEXT_DEBUG_REGISTERS: u32 = 0x10;

/// `ThreadBasicInformation`.
const THREAD_BASIC_INFORMATION: i32 = 0;

/// Where a TEB holds its thread's id: `ClientId.UniqueThread`, after the
/// 0x38-byte `NT_TIB`, the environment pointer and `UniqueProcess`.
const TEB_THREAD_ID: usize = 0x48;

/// `THREAD_BASIC_INFORMATION`.
#[repr(C)]
#[derive(Default)]
struct ThreadBasicInformation {
    exit_status: i32,
    teb: usize,
    process: usize,
    thread: usize,
    affinity: usize,
    priority: i32,
    base_priority: i32,
}

/// Calls the Wine function stored in `function`.
///
/// # Safety
///
/// `function` holds a two-argument Wine system call, and the arguments are
/// valid for it.
unsafe fn call(function: &AtomicUsize, a: usize, b: usize) -> i32 {
    // SAFETY: the caller's contract; the address came from Wine's table.
    let wine: Nt2 = unsafe { std::mem::transmute(function.load(Ordering::Acquire)) };
    // SAFETY: the caller's contract.
    unsafe { wine(a, b) }
}

/// A thread as Wine knows it: its TEB, 0 until the thread has started,
/// and its id, which Wine gives from its creation.
#[derive(Clone, Copy)]
struct ThreadOf {
    teb: usize,
    id: u64,
}

/// The id of the thread whose TEB is `teb`.
///
/// # Safety
///
/// `teb` is a live TEB, as for [`teb_registers`].
unsafe fn own_id(teb: usize) -> u64 {
    // SAFETY: the caller's contract; the id lies inside the TEB.
    unsafe { ((teb + TEB_THREAD_ID) as *const u64).read() }
}

/// The thread behind `handle`; `None` for a bad handle.
fn thread_of(handle: usize) -> Option<ThreadOf> {
    if handle == CURRENT_THREAD {
        let teb = current_teb();
        // SAFETY: the running thread's own TEB, when it has one.
        let id = if teb == 0 { 0 } else { unsafe { own_id(teb) } };
        return Some(ThreadOf { teb, id });
    }
    let query = QUERY_THREAD.load(Ordering::Acquire);
    if query == 0 {
        return None;
    }
    // SAFETY: the address is Wine's exported NtQueryInformationThread.
    let query: QueryFn = unsafe { std::mem::transmute(query) };
    let mut info = ThreadBasicInformation::default();
    // SAFETY: Wine writes at most the structure's size into the local.
    let status = unsafe {
        query(
            handle,
            THREAD_BASIC_INFORMATION,
            (&raw mut info).cast(),
            size_of::<ThreadBasicInformation>() as u32,
            std::ptr::null_mut(),
        )
    };
    (status == 0).then_some(ThreadOf {
        teb: info.teb,
        id: info.thread as u64,
    })
}

/// A `CONTEXT`'s flags, EFlags and RIP.
///
/// # Safety
///
/// `context` points at a readable x64 `CONTEXT`.
unsafe fn control(context: usize) -> (u32, u64, u64) {
    let base = context as *const u8;
    // SAFETY: the caller's contract; every offset lies inside a CONTEXT.
    unsafe {
        (
            base.add(CONTEXT_FLAGS).cast::<u32>().read_unaligned(),
            u64::from(base.add(CONTEXT_EFLAGS).cast::<u32>().read_unaligned()),
            base.add(CONTEXT_RIP).cast::<u64>().read_unaligned(),
        )
    }
}

/// A `CONTEXT`'s Dr0 to Dr3, Dr6 and Dr7, which it lays out as the TEB does.
///
/// # Safety
///
/// As [`control`].
unsafe fn context_registers(context: usize) -> DebugRegisters {
    let base = (context + CONTEXT_DR0) as *const u64;
    DebugRegisters {
        slots: std::array::from_fn(|i| {
            // SAFETY: the caller's contract; Dr0 to Dr7 lie inside a CONTEXT.
            unsafe { base.add(i).read_unaligned() }
        }),
    }
}

/// Writes Dr0 to Dr3, Dr6 and Dr7 into a `CONTEXT`.
///
/// # Safety
///
/// `context` points at a writable x64 `CONTEXT`.
unsafe fn set_context_registers(context: usize, registers: DebugRegisters) {
    let base = (context + CONTEXT_DR0) as *mut u64;
    for (i, value) in registers.slots.into_iter().enumerate().take(SLOTS) {
        // SAFETY: the caller's contract; Dr0 to Dr7 lie inside a CONTEXT.
        unsafe { base.add(i).write_unaligned(value) };
    }
}

/// Stores another thread's registers and watches their pages.
fn store_for(teb: usize, registers: DebugRegisters) {
    state::keep_spare_slots();
    state::reserve_for_threads();
    let mut state = state::lock();
    let slot = if registers.breakpoints().next().is_some() {
        state.claim(teb)
    } else {
        state.slot(teb)
    };
    if let Some(slot) = slot {
        slot.store(registers);
    }
    state.rearm();
}

/// `NtSetContextThread`. The registers are stored before Wine's call,
/// which does not return when the thread sets its own control registers.
///
/// # Safety
///
/// As Wine's `NtSetContextThread`: `context` is null or a readable CONTEXT.
pub(crate) unsafe extern "C" fn set_context(handle: usize, context: usize) -> i32 {
    // SAFETY: the caller's contract, checked for null.
    if context != 0 && unsafe { control(context) }.0 & CONTEXT_DEBUG_REGISTERS != 0 {
        // SAFETY: as above.
        let registers = unsafe { context_registers(context) };
        match thread_of(handle) {
            Some(ThreadOf { teb: 0, id }) => {
                // Too many threads armed before they start leaves the rest
                // unarmed, as Wine alone does.
                state::lock().pending.set(id, registers);
            }
            Some(ThreadOf { teb, .. }) => {
                // SAFETY: Wine gave `teb` for a thread its handle names.
                unsafe { set_teb_registers(teb, registers) };
                store_for(teb, registers);
            }
            None => {}
        }
    }
    // SAFETY: Wine's own function, with its caller's arguments.
    unsafe { call(&SET_CONTEXT, handle, context) }
}

/// `NtGetContextThread`: another thread's registers come from its TEB.
///
/// # Safety
///
/// As Wine's `NtGetContextThread`: `context` is a writable CONTEXT.
pub(crate) unsafe extern "C" fn get_context(handle: usize, context: usize) -> i32 {
    // SAFETY: Wine's own function, with its caller's arguments.
    let status = unsafe { call(&GET_CONTEXT, handle, context) };
    if status != 0 || handle == CURRENT_THREAD {
        return status;
    }
    // SAFETY: Wine succeeded, so `context` was a CONTEXT it could write.
    if unsafe { control(context) }.0 & CONTEXT_DEBUG_REGISTERS == 0 {
        return status;
    }
    // A thread armed before it started holds its registers in the table
    // until its first NtContinue, even once it has a TEB.
    let registers = match thread_of(handle) {
        Some(ThreadOf { teb, id }) => match state::lock().pending.get(id) {
            Some(pending) => Some(pending),
            // SAFETY: Wine gave `teb` for the thread the handle names.
            None if teb != 0 && teb != current_teb() => Some(unsafe { teb_registers(teb) }),
            None => None,
        },
        None => None,
    };
    if let Some(registers) = registers {
        // SAFETY: `context` is writable, as above.
        unsafe { set_context_registers(context, registers) };
    }
    status
}

/// The calling thread continues with `context`: store its registers, or
/// those set before it started, which Wine's thread start ends by
/// continuing; and skip the instruction breakpoint the resume flag names.
///
/// # Safety
///
/// `context` is null or a readable CONTEXT.
unsafe fn continuing(context: usize) {
    let teb = current_teb();
    if context == 0 || teb == 0 {
        return;
    }
    // SAFETY: the caller's contract, checked for null.
    let (flags, eflags, rip) = unsafe { control(context) };
    // SAFETY: as above.
    let from_context =
        (flags & CONTEXT_DEBUG_REGISTERS != 0).then(|| unsafe { context_registers(context) });
    state::keep_spare_slots();
    state::reserve_for_threads();
    let mut state = state::lock();
    // SAFETY: the running thread's own TEB, not 0.
    let pending = state.pending.take(unsafe { own_id(teb) });
    let registers = from_context.or(pending);
    if let Some(registers) = registers {
        // SAFETY: as above.
        unsafe { set_teb_registers(teb, registers) };
    }
    let wants_slot =
        registers.is_some_and(|r| r.breakpoints().next().is_some()) || eflags & RESUME_FLAG != 0;
    let slot = if wants_slot {
        state.claim(teb)
    } else {
        state.slot(teb)
    };
    let Some(slot) = slot else { return };
    // SAFETY: the calling thread's own slot, with the lock held so its
    // signal handler cannot run.
    let owned = unsafe { slot.owned() };
    owned.thread.registers = slot.registers();
    owned.thread.on_continue(registers, eflags, rip);
    slot.store(owned.thread.registers);
    if registers.is_some() {
        state.rearm();
    }
    if owned.thread.holds_nothing() {
        state.release(teb);
    }
}

/// `NtContinue`.
///
/// # Safety
///
/// As Wine's `NtContinue`: `context` is a readable CONTEXT.
pub(crate) unsafe extern "C" fn continue_(context: usize, alert: usize) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { continuing(context) };
    // SAFETY: Wine's own function, with its caller's arguments.
    unsafe { call(&CONTINUE, context, alert) }
}

/// `NtContinueEx`.
///
/// # Safety
///
/// As Wine's `NtContinueEx`: `context` is a readable CONTEXT.
pub(crate) unsafe extern "C" fn continue_ex(context: usize, argument: usize) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { continuing(context) };
    // SAFETY: Wine's own function, with its caller's arguments.
    unsafe { call(&CONTINUE_EX, context, argument) }
}

/// `NtTerminateThread`: the thread's slot is given back and its
/// breakpoints stop being watched, or, for one that never started, its
/// registers are dropped.
///
/// # Safety
///
/// As Wine's `NtTerminateThread`.
pub(crate) unsafe extern "C" fn terminate(handle: usize, status: usize) -> i32 {
    let thread = thread_of(if handle == NO_HANDLE {
        CURRENT_THREAD
    } else {
        handle
    });
    if let Some(ThreadOf { teb, id }) = thread {
        let mut state = state::lock();
        state.pending.take(id);
        if state.slot(teb).is_some() {
            state.release(teb);
            state.rearm();
        }
    }
    // SAFETY: Wine's own function, with its caller's arguments.
    unsafe { call(&TERMINATE, handle, status) }
}

//! `SetLatencyMarker`, `SetAsyncFrameMarker` and `SetSleepMode`, read on
//! their way to D3DMetal: each real frame's content time, the frame that
//! frame generation makes a batch of, and the game's Reflex mode and frame
//! cap, for pacing. `Sleep` after D3DMetal's, which returns at once: the
//! game is held there until its next frame may begin, and it answers OK.
//! `GetSleepStatus` and `GetLatency` are answered here, from what the game
//! set and the markers it sent.
//!
//! They run on the game's threads, so they only add to a short list under
//! a lock of their own; D3DMetal's threads take it into the pacers, and so
//! does the game's in `Sleep`.

use std::cell::Cell;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use cuvee_d3dmetal::nvapi::{Status, check_version};
use cuvee_d3dmetal::pacing::latency::{GET_LATENCY, Latency, LatencyParams};
use cuvee_d3dmetal::pacing::reflex::{
    GET_SLEEP_STATUS, Kind, MARKER_BYTES, MOST_STARTS, SET_ASYNC_FRAME_MARKER, SET_LATENCY_MARKER,
    SET_SLEEP_MODE, SLEEP, SLEEP_BYTES, Seen, SleepMode, SleepStatus, SleepStatusParams, Starts,
    read_marker, sleep_mode, sleep_status,
};

use super::lock::Lock;
use super::{clock, screen};
use crate::apple;

/// Content times kept until they are taken: a few frames' worth, as the
/// game runs at most a few frames ahead of its presents.
const MOST_CONTENTS: usize = 16;

/// The game's `PRESENT_START`s: recorded on the game's thread, read when
/// NGX evaluates (inside the game's present) and when a batch begins.
fn starts() -> &'static Lock<Starts> {
    static STARTS: OnceLock<Lock<Starts>> = OnceLock::new();
    STARTS.get_or_init(|| Lock::new(Starts::default()))
}

thread_local! {
    /// The frame whose batch this thread submits for frame generation,
    /// between its markers of that. Streamline sends them on the thread
    /// that evaluates the batch.
    static SUBMITS: Cell<Option<u64>> = const { Cell::new(None) };
}

/// What an evaluation on this thread sees of the game's `PRESENT_START`s.
pub(super) fn seen() -> Seen {
    let starts = starts().lock();
    Seen {
        own: SUBMITS.get().and_then(|frame| starts.number(frame)),
        last: starts.last(),
    }
}

/// The frame of `PRESENT_START` number `start`, while it is kept.
pub(super) fn frame_of(start: u64) -> Option<u64> {
    starts().lock().frame(start)
}

/// The game presents real frame `frame`: numbered, and told to the
/// pacers.
pub(super) fn record_start(frame: u64) {
    let number = {
        let mut starts = starts().lock();
        starts.record(frame);
        starts.last()
    };
    if let Some(number) = number {
        let mut told = told().lock();
        if told.starts.len() == MOST_STARTS {
            told.starts.pop_front();
        }
        told.starts.push_back((number, frame));
    }
}

/// What the game's thread told, not yet taken.
#[derive(Default)]
pub(super) struct Told {
    /// Real frames' content times, oldest first.
    pub(super) contents: VecDeque<(u64, f64)>,
    /// `PRESENT_START`s by number, with their frames, oldest first.
    pub(super) starts: VecDeque<(u64, u64)>,
    /// The game's frame cap, when it changed: `Some(None)` for none.
    pub(super) cap: Option<Option<f64>>,
}

/// The Reflex mode the game last set, None before it set one.
fn mode() -> &'static Lock<Option<SleepMode>> {
    static MODE_SET: OnceLock<Lock<Option<SleepMode>>> = OnceLock::new();
    MODE_SET.get_or_init(|| Lock::new(None))
}

/// The game's last frames' markers, for `GetLatency`.
fn latency() -> &'static Lock<Latency> {
    static LATENCY: OnceLock<Lock<Latency>> = OnceLock::new();
    LATENCY.get_or_init(|| Lock::new(Latency::default()))
}

/// Whether the game has called `Sleep`.
static SLEPT: AtomicBool = AtomicBool::new(false);

fn told() -> &'static Lock<Told> {
    static TOLD: OnceLock<Lock<Told>> = OnceLock::new();
    TOLD.get_or_init(|| Lock::new(Told::default()))
}

/// What was told since the last take.
pub(super) fn take() -> Told {
    std::mem::take(&mut *told().lock())
}

windows! {
    /// The type of `SetLatencyMarker` and `SetSleepMode`, a device and a
    /// parameters struct, and of `SetAsyncFrameMarker`, a command queue and
    /// one.
    type Call = fn(*mut c_void, *const u8) -> Status;
}

windows! {
    /// The type of `Sleep`: a device.
    type Wait = fn(*mut c_void) -> Status;
}

windows! {
    /// The type of `GetSleepStatus`: a device and the struct it fills.
    type Report = fn(*mut c_void, *mut SleepStatusParams) -> Status;
}

windows! {
    /// The type of `GetLatency`: a device and the struct it fills.
    type LatencyReport = fn(*mut c_void, *mut LatencyParams) -> Status;
}

static MARKER: OnceLock<Call> = OnceLock::new();
static ASYNC_MARKER: OnceLock<Call> = OnceLock::new();
static MODE: OnceLock<Call> = OnceLock::new();
static WAIT: OnceLock<Wait> = OnceLock::new();

/// Pacing's function for NVAPI's `id`, when it reads or answers that
/// call: its own answer, or one that passes the call to D3DMetal's. None
/// when it does neither, or D3DMetal has no function to pass it to.
pub(super) fn function(id: u32) -> Option<*mut c_void> {
    if id == GET_SLEEP_STATUS {
        return Some((get_sleep_status as Report as *const ()).cast_mut().cast());
    }
    if id == GET_LATENCY {
        return Some(
            (get_latency as LatencyReport as *const ())
                .cast_mut()
                .cast(),
        );
    }
    if !matches!(
        id,
        SET_LATENCY_MARKER | SET_ASYNC_FRAME_MARKER | SET_SLEEP_MODE | SLEEP
    ) {
        return None;
    }
    let theirs = apple::look_up(id);
    if theirs.is_null() {
        return None;
    }
    // D3DMetal gives the same function for an id every time.
    let ours = if id == SLEEP {
        // SAFETY: D3DMetal's `Sleep`, which NVAPI defines with this type.
        let _ = WAIT.set(unsafe { std::mem::transmute::<*mut c_void, Wait>(theirs) });
        sleep as Wait as *const ()
    } else {
        // SAFETY: D3DMetal's function for this id, which NVAPI defines
        // with this type.
        let theirs = unsafe { std::mem::transmute::<*mut c_void, Call>(theirs) };
        let (original, ours): (&OnceLock<Call>, Call) = match id {
            SET_LATENCY_MARKER => (&MARKER, set_latency_marker),
            SET_ASYNC_FRAME_MARKER => (&ASYNC_MARKER, set_async_frame_marker),
            _ => (&MODE, set_sleep_mode),
        };
        let _ = original.set(theirs);
        ours as *const ()
    };
    Some(ours.cast_mut().cast())
}

/// Copies the first `N` bytes of the game's parameters struct, when its
/// version word says it holds at least that many.
///
/// # Safety
///
/// `params` is null or the struct NVAPI's call takes, whose first word is
/// its version: its size in the low half.
unsafe fn read<const N: usize>(params: *const u8) -> Option<[u8; N]> {
    if params.is_null() {
        return None;
    }
    let mut version = [0; 4];
    // SAFETY: every NVAPI parameters struct starts with its version word.
    unsafe { std::ptr::copy_nonoverlapping(params, version.as_mut_ptr(), version.len()) };
    if (u32::from_le_bytes(version) & 0xffff) < N as u32 {
        return None;
    }
    let mut bytes = [0; N];
    // SAFETY: the struct says it holds at least N bytes.
    unsafe { std::ptr::copy_nonoverlapping(params, bytes.as_mut_ptr(), N) };
    Some(bytes)
}

windows! {
    /// Records the marker for `GetLatency`, and a real frame's content time
    /// or the frame being presented for pacing, then D3DMetal's call.
    ///
    /// # Safety
    ///
    /// As for NVAPI's `D3D_SetLatencyMarker`.
    fn set_latency_marker(device: *mut c_void, params: *const u8) -> Status {
        let now = clock::now();
        // SAFETY: the game's own argument, as NVAPI defines it.
        let read = unsafe { read::<MARKER_BYTES>(params) }.and_then(|bytes| read_marker(&bytes));
        if let Some((frame, kind)) = read {
            super::events::marker(now, kind, frame);
            latency().lock().mark(frame, kind, now);
            match kind {
                Kind::SimulationStart => {
                    let mut told = told().lock();
                    if told.contents.len() == MOST_CONTENTS {
                        told.contents.pop_front();
                    }
                    told.contents.push_back((frame, now));
                }
                Kind::PresentStart => {
                    record_start(frame);
                    // Frame generation may be off with nothing else to say
                    // its generator is unused: the game's frames tell.
                    crate::interpolator::idle();
                }
                _ => {}
            }
        }
        match MARKER.get() {
            // SAFETY: D3DMetal's function, with the game's arguments.
            Some(theirs) => unsafe { theirs(device, params) },
            None => Status::ERROR,
        }
    }
}

windows! {
    /// Records the frame whose batch this thread submits, for the batch's
    /// evaluations to be numbered by, then D3DMetal's call.
    ///
    /// # Safety
    ///
    /// As for NVAPI's `D3D12_SetAsyncFrameMarker`.
    fn set_async_frame_marker(queue: *mut c_void, params: *const u8) -> Status {
        // SAFETY: the caller's own argument, as NVAPI defines it.
        let read = unsafe { read::<MARKER_BYTES>(params) }.and_then(|bytes| read_marker(&bytes));
        match read {
            Some((frame, Kind::OutOfBandSubmitStart)) => SUBMITS.set(Some(frame)),
            Some((_, Kind::OutOfBandSubmitEnd)) => SUBMITS.set(None),
            _ => {}
        }
        match ASYNC_MARKER.get() {
            // SAFETY: D3DMetal's function, with the caller's arguments.
            Some(theirs) => unsafe { theirs(queue, params) },
            None => Status::ERROR,
        }
    }
}

windows! {
    /// Records the game's Reflex mode and frame cap, then D3DMetal's
    /// call.
    ///
    /// # Safety
    ///
    /// As for NVAPI's `D3D_SetSleepMode`.
    fn set_sleep_mode(device: *mut c_void, params: *const u8) -> Status {
        // SAFETY: the game's own argument, as NVAPI defines it.
        if let Some(bytes) = unsafe { read::<SLEEP_BYTES>(params) }
            && let Some(set) = sleep_mode(&bytes)
        {
            *mode().lock() = Some(set);
            told().lock().cap = Some(set.cap());
            super::commits::low_latency(set.low_latency);
        }
        match MODE.get() {
            // SAFETY: D3DMetal's function, with the game's arguments.
            Some(theirs) => unsafe { theirs(device, params) },
            None => Status::ERROR,
        }
    }
}

windows! {
    /// D3DMetal's `Sleep`, which returns at once, then the game held until
    /// its next frame may begin. Answers OK whatever D3DMetal's says: the
    /// game is held here, and Streamline turns Reflex's low latency off for
    /// good after a single failed `Sleep`, which would end pacing's hold.
    ///
    /// # Safety
    ///
    /// As for NVAPI's `D3D_Sleep`.
    fn sleep(device: *mut c_void) -> Status {
        if let Some(theirs) = WAIT.get() {
            // SAFETY: D3DMetal's function, with the game's argument.
            let _ = unsafe { theirs(device) };
        }
        SLEPT.store(true, Ordering::Relaxed);
        super::sleep(clock::now());
        Status::OK
    }
}

windows! {
    /// Reports the Reflex mode the game set, whether it calls `Sleep`, and
    /// whether its screen varies its refresh. D3DMetal's answers nothing
    /// the game set.
    ///
    /// # Safety
    ///
    /// As for NVAPI's `D3D_GetSleepStatus`.
    fn get_sleep_status(_device: *mut c_void, params: *mut SleepStatusParams) -> Status {
        if params.is_null() {
            return Status::INVALID_POINTER;
        }
        // SAFETY: every NVAPI parameters struct starts with its version
        // word, which may be read before the version is known.
        let version = unsafe { params.cast::<u32>().read_unaligned() };
        if let Err(refusal) = check_version::<SleepStatusParams>(version) {
            return refusal.status;
        }
        let status = SleepStatus {
            mode: *mode().lock(),
            vrr: screen::varies(),
            game_sleep: SLEPT.load(Ordering::Relaxed),
        };
        // SAFETY: the version says the game's struct is
        // `NV_GET_SLEEP_STATUS_PARAMS_V1`, which `SleepStatusParams` lays
        // out, and the game owns it for the call.
        match sleep_status(unsafe { &mut *params }, status) {
            Ok(()) => Status::OK,
            Err(refusal) => refusal.status,
        }
    }
}

windows! {
    /// Reports the game's last frames from the markers it sent. D3DMetal's
    /// report is all zeros.
    ///
    /// # Safety
    ///
    /// As for NVAPI's `D3D_GetLatency`.
    fn get_latency(_device: *mut c_void, params: *mut LatencyParams) -> Status {
        if params.is_null() {
            return Status::INVALID_POINTER;
        }
        // SAFETY: every NVAPI parameters struct starts with its version
        // word, which may be read before the version is known.
        let version = unsafe { params.cast::<u32>().read_unaligned() };
        if let Err(refusal) = check_version::<LatencyParams>(version) {
            return refusal.status;
        }
        super::commits::asked();
        // SAFETY: the version says the game's struct is
        // `NV_LATENCY_RESULT_PARAMS_V1`, which `LatencyParams` lays out,
        // and the game owns it for the call.
        let params = unsafe { &mut *params };
        let report = super::commits::with_gpu(|gpu| latency().lock().report(params, gpu));
        match report {
            Ok(()) => Status::OK,
            Err(refusal) => refusal.status,
        }
    }
}

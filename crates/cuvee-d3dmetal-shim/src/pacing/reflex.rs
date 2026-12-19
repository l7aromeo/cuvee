//! `SetLatencyMarker` and `SetSleepMode`, read on their way to D3DMetal:
//! each real frame's content time and the game's frame cap, for pacing.
//! `Sleep` after D3DMetal's, which returns at once: the game is held there
//! until its next frame may begin.
//!
//! Both run on the game's thread, so they only add to a short list under
//! a lock of their own; D3DMetal's thread takes it into the pacers.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::OnceLock;

use cuvee_d3dmetal::nvapi::Status;
use cuvee_d3dmetal::pacing::reflex::{
    MARKER_BYTES, MOST_STARTS, Marker, SET_LATENCY_MARKER, SET_SLEEP_MODE, SLEEP, SLEEP_BYTES,
    Starts, marker, sleep_cap,
};

use super::clock;
use super::lock::Lock;
use crate::apple;

/// Content times kept until D3DMetal's thread takes them: a few frames'
/// worth, as the game runs at most a few frames ahead of its presents.
const MOST_CONTENTS: usize = 16;

/// The game's `PRESENT_START`s: recorded on the game's thread, read when
/// NGX evaluates (inside the game's present) and when a batch begins.
fn starts() -> &'static Lock<Starts> {
    static STARTS: OnceLock<Lock<Starts>> = OnceLock::new();
    STARTS.get_or_init(|| Lock::new(Starts::default()))
}

/// The number of the game's last `PRESENT_START`, once it has made one.
pub(super) fn started() -> Option<u64> {
    starts().lock().last()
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

fn told() -> &'static Lock<Told> {
    static TOLD: OnceLock<Lock<Told>> = OnceLock::new();
    TOLD.get_or_init(|| Lock::new(Told::default()))
}

/// What was told since the last take.
pub(super) fn take() -> Told {
    std::mem::take(&mut *told().lock())
}

windows! {
    /// The type of `SetLatencyMarker` and `SetSleepMode`: a device and a
    /// parameters struct.
    type Call = fn(*mut c_void, *const u8) -> Status;
}

windows! {
    /// The type of `Sleep`: a device.
    type Wait = fn(*mut c_void) -> Status;
}

static MARKER: OnceLock<Call> = OnceLock::new();
static MODE: OnceLock<Call> = OnceLock::new();
static WAIT: OnceLock<Wait> = OnceLock::new();

/// Pacing's function for NVAPI's `id`, when it reads that call: one that
/// passes the call to D3DMetal's. None when it does not read it, or
/// D3DMetal has no such function.
pub(super) fn function(id: u32) -> Option<*mut c_void> {
    if !matches!(id, SET_LATENCY_MARKER | SET_SLEEP_MODE | SLEEP) {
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
        let (original, ours): (&OnceLock<Call>, Call) = if id == SET_LATENCY_MARKER {
            (&MARKER, set_latency_marker)
        } else {
            (&MODE, set_sleep_mode)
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
    /// Records a real frame's content time, or the frame being presented,
    /// then D3DMetal's call.
    ///
    /// # Safety
    ///
    /// As for NVAPI's `D3D_SetLatencyMarker`.
    fn set_latency_marker(device: *mut c_void, params: *const u8) -> Status {
        let now = clock::now();
        // SAFETY: the game's own argument, as NVAPI defines it.
        match unsafe { read::<MARKER_BYTES>(params) }.map(|bytes| marker(&bytes)) {
            Some(Marker::Content { frame }) => {
                let mut told = told().lock();
                if told.contents.len() == MOST_CONTENTS {
                    told.contents.pop_front();
                }
                told.contents.push_back((frame, now));
            }
            Some(Marker::Present { frame }) => record_start(frame),
            Some(Marker::Other) | None => {}
        }
        match MARKER.get() {
            // SAFETY: D3DMetal's function, with the game's arguments.
            Some(theirs) => unsafe { theirs(device, params) },
            None => Status::ERROR,
        }
    }
}

windows! {
    /// Records the game's frame cap, then D3DMetal's call.
    ///
    /// # Safety
    ///
    /// As for NVAPI's `D3D_SetSleepMode`.
    fn set_sleep_mode(device: *mut c_void, params: *const u8) -> Status {
        // SAFETY: the game's own argument, as NVAPI defines it.
        if let Some(bytes) = unsafe { read::<SLEEP_BYTES>(params) }
            && let Some(cap) = sleep_cap(&bytes)
        {
            told().lock().cap = Some(cap);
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
    /// its next frame may begin.
    ///
    /// # Safety
    ///
    /// As for NVAPI's `D3D_Sleep`.
    fn sleep(device: *mut c_void) -> Status {
        let status = match WAIT.get() {
            // SAFETY: D3DMetal's function, with the game's argument.
            Some(theirs) => unsafe { theirs(device) },
            None => Status::ERROR,
        };
        super::sleep(clock::now());
        status
    }
}

//! What pacing reads from the game's Reflex calls: each real frame's
//! content time and the frame whose present comes next from
//! `SetLatencyMarker`, the frame that frame generation makes a batch of
//! from its `SetAsyncFrameMarker`, and the game's Reflex mode and frame cap
//! from `SetSleepMode`. The calls still go to D3DMetal; pacing only reads
//! their arguments. `Sleep` goes to D3DMetal too, which returns at once,
//! and then holds the game ([`sleep`](super::sleep)), answering OK.
//! `GetSleepStatus` is answered here, from what the game set.
//!
//! `SetReflexSync`, which Streamline calls with frame generation once the
//! driver claims flip metering, is not answered: D3DMetal does not have
//! it, and pacing takes the frames per batch it carries (byte 20 of
//! `NV_SET_REFLEX_SYNC_PARAMS`) from the NGX layer instead.

use std::collections::VecDeque;

use crate::nvapi::{Refusal, check_version};

#[cfg(test)]
mod tests;

/// `NvAPI_D3D_SetLatencyMarker`'s interface id.
pub const SET_LATENCY_MARKER: u32 = 0xd998_4c05;
/// `NvAPI_D3D12_SetAsyncFrameMarker`'s interface id: `SetLatencyMarker`
/// for work off the game's own queue. Streamline marks its frame
/// generation's with it, each step with the game's frame it is for.
pub const SET_ASYNC_FRAME_MARKER: u32 = 0x13c9_8f73;
/// `NvAPI_D3D_SetSleepMode`'s interface id.
pub const SET_SLEEP_MODE: u32 = 0xac1c_a9e0;
/// `NvAPI_D3D_Sleep`'s interface id.
pub const SLEEP: u32 = 0x852c_d1d2;
/// `NvAPI_D3D_GetSleepStatus`'s interface id.
pub const GET_SLEEP_STATUS: u32 = 0xaef9_6ca1;

/// Bytes of `NV_LATENCY_MARKER_PARAMS` and `NV_ASYNC_FRAME_MARKER_PARAMS`
/// pacing reads: version, frame id at 8 and marker type at 16.
pub const MARKER_BYTES: usize = 20;
/// Bytes of `NV_SET_SLEEP_MODE_PARAMS` pacing reads: version, low latency
/// mode at 4, Boost at 5, the minimum interval in microseconds at 8, and
/// whether markers may be used to optimise at 12.
pub const SLEEP_BYTES: usize = 13;

/// The struct version both calls' first version has, in the high half of
/// the version word (its low half is the struct's size).
const VERSION_1: u32 = 1;

/// A marker's type, as `NV_LATENCY_MARKER_TYPE` has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The game begins a frame's simulation: the time its content shows.
    SimulationStart,
    SimulationEnd,
    RenderSubmitStart,
    RenderSubmitEnd,
    /// The game presents a frame. Frame generation's batch for it begins
    /// inside that present or after it.
    PresentStart,
    PresentEnd,
    InputSample,
    /// Frame generation begins the work it submits for a frame: on the
    /// same thread, the evaluations of that frame's batch follow, up to
    /// its [`OutOfBandSubmitEnd`](Self::OutOfBandSubmitEnd).
    OutOfBandSubmitStart,
    OutOfBandSubmitEnd,
    /// Flash, latency ping and out-of-band present markers, which pacing
    /// and the reports have no use for.
    Other,
}

impl Kind {
    /// The type `NV_LATENCY_MARKER_TYPE` numbers `number`.
    fn of(number: u32) -> Self {
        match number {
            0 => Self::SimulationStart,
            1 => Self::SimulationEnd,
            2 => Self::RenderSubmitStart,
            3 => Self::RenderSubmitEnd,
            4 => Self::PresentStart,
            5 => Self::PresentEnd,
            6 => Self::InputSample,
            9 => Self::OutOfBandSubmitStart,
            10 => Self::OutOfBandSubmitEnd,
            _ => Self::Other,
        }
    }
}

/// What a `SetLatencyMarker` tells pacing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Marker {
    /// Real frame `frame`'s content is of this moment.
    Content { frame: u64 },
    /// Real frame `frame` is being presented: the next batch is its.
    Present { frame: u64 },
    /// Any other marker, or a struct pacing does not know.
    Other,
}

/// Reads a marker's parameters: its frame and type, None for a struct
/// pacing does not know.
pub fn read_marker(bytes: &[u8; MARKER_BYTES]) -> Option<(u64, Kind)> {
    let version = u32_at(bytes, 0);
    let size = (version & 0xffff) as usize;
    if version >> 16 != VERSION_1 || size < MARKER_BYTES {
        return None;
    }
    let mut frame = [0; 8];
    frame.copy_from_slice(&bytes[8..16]);
    Some((u64::from_le_bytes(frame), Kind::of(u32_at(bytes, 16))))
}

/// What a `SetLatencyMarker`'s parameters tell pacing.
pub fn marker(bytes: &[u8; MARKER_BYTES]) -> Marker {
    match read_marker(bytes) {
        Some((frame, Kind::SimulationStart)) => Marker::Content { frame },
        Some((frame, Kind::PresentStart)) => Marker::Present { frame },
        _ => Marker::Other,
    }
}

/// What a `SetSleepMode` asks for: the game's Reflex menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SleepMode {
    /// Reflex's low latency mode is on (On, or Boost with `boost`).
    pub low_latency: bool,
    /// Boost: on a PC, the GPU's clocks are held high as well.
    pub boost: bool,
    /// The least time between frames' starts, in microseconds; 0 for no
    /// cap.
    pub interval_us: u32,
    /// Whether latency markers may be used to optimise.
    pub use_markers: bool,
}

impl SleepMode {
    /// The frame rate the mode caps the game at, None for no cap.
    pub fn cap(&self) -> Option<f64> {
        (self.interval_us > 0).then(|| MICROS / f64::from(self.interval_us))
    }
}

/// Reads a `SetSleepMode`'s parameters: None for a struct pacing does not
/// know, after which the mode it had is kept.
pub fn sleep_mode(bytes: &[u8; SLEEP_BYTES]) -> Option<SleepMode> {
    let version = u32_at(bytes, 0);
    let size = (version & 0xffff) as usize;
    if version >> 16 != VERSION_1 || size < SLEEP_BYTES {
        return None;
    }
    Some(SleepMode {
        low_latency: bytes[4] != 0,
        boost: bytes[5] != 0,
        interval_us: u32_at(bytes, 8),
        use_markers: bytes[12] != 0,
    })
}

/// `NV_GET_SLEEP_STATUS_PARAMS_V1`, laid out as NVIDIA's `nvapi.h` has it,
/// with the bytes from 13 on as one: newer headers name some of them (full
/// screen iFlip, frame generation's multiplier, and dynamic frame
/// generation's control and target), which are left as the game gave them.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SleepStatusParams {
    pub version: u32,
    pub low_latency_mode: u8,
    pub fullscreen_vrr: u8,
    pub control_panel_vsync: u8,
    pub sleep_interval_us: u32,
    pub use_game_sleep: u8,
    pub reserved: [u8; 121],
}

/// What `GetSleepStatus` reports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SleepStatus {
    /// The mode the game last set, None before it set one.
    pub mode: Option<SleepMode>,
    /// Whether the window's screen varies its refresh (VRR).
    pub vrr: bool,
    /// Whether the game calls `Sleep`.
    pub game_sleep: bool,
}

/// Fills a `GetSleepStatus`'s parameters with `status`. The sleep
/// interval reported is the one the game set; no control panel forces
/// V-Sync on a Mac. The reserved bytes are left as the game gave them.
///
/// # Errors
///
/// For a struct of another version.
pub fn sleep_status(params: &mut SleepStatusParams, status: SleepStatus) -> Result<(), Refusal> {
    check_version::<SleepStatusParams>(params.version)?;
    let mode = status.mode.unwrap_or_default();
    params.low_latency_mode = mode.low_latency.into();
    params.fullscreen_vrr = status.vrr.into();
    params.control_panel_vsync = 0;
    params.sleep_interval_us = mode.interval_us;
    params.use_game_sleep = status.game_sleep.into();
    Ok(())
}

/// Microseconds in a second.
const MICROS: f64 = 1e6;

/// `PRESENT_START`s kept, newest last: a batch is named within a few
/// frames of the start it is named by, as the game runs at most a few
/// frames ahead of its presents.
pub const MOST_STARTS: usize = 16;

/// The game's `PRESENT_START`s, numbered from 1 in the order they came.
/// A batch is named by a start's number rather than its frame id, so ids
/// a game skips or begins again from do not matter.
#[derive(Debug, Default)]
pub struct Starts {
    /// The number of the last start: 0 before any.
    count: u64,
    /// The frames of the last [`MOST_STARTS`] starts, oldest first.
    frames: VecDeque<u64>,
}

impl Starts {
    /// The game presents real frame `frame`.
    pub fn record(&mut self, frame: u64) {
        if self.frames.len() == MOST_STARTS {
            self.frames.pop_front();
        }
        self.frames.push_back(frame);
        self.count += 1;
    }

    /// The number of the last start, once there is one.
    pub fn last(&self) -> Option<u64> {
        (self.count > 0).then_some(self.count)
    }

    /// The frame of start `number`, while it is kept: None for one not
    /// come yet, or aged out.
    pub fn frame(&self, number: u64) -> Option<u64> {
        let oldest = self.count + 1 - self.frames.len() as u64;
        let at = number.checked_sub(oldest)?;
        self.frames.get(usize::try_from(at).ok()?).copied()
    }

    /// The number of frame `frame`'s start, the last one when the game used
    /// the id again, while it is kept.
    pub fn number(&self, frame: u64) -> Option<u64> {
        let since = self.frames.iter().rev().position(|&f| f == frame)?;
        Some(self.count - since as u64)
    }
}

/// The starts ([`Starts`]) an evaluation tells its batch's number by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// The start of the frame it is for, when frame generation says which
    /// ([`Kind::OutOfBandSubmitStart`]).
    pub own: Option<u64>,
    /// The game's last start as it came: its own frame's, or a later one's.
    pub last: Option<u64>,
}

/// The most frames an evaluation is late by: Streamline holds one frame
/// waiting and one being presented. A batch that saw a start further on
/// comes after frames presented without one (frame generation was off).
pub const LATEST: u64 = 2;

/// Numbers each batch by its real frame's `PRESENT_START` ([`Starts`]):
/// the one frame generation says it is for, else by count.
///
/// Frame generation makes one batch of each frame the game presents, and
/// evaluates it after that frame's start. So counted, a batch's number is
/// the one after the last batch's, and never past the start its evaluation
/// saw. That start is no number by itself: an evaluation can come after the
/// next frame's start, at 2x for minutes on end, and a batch named by it
/// would take the next frame's content time, which the next batch then has
/// again. A frame presented without a batch leaves the count a frame
/// behind, which keeps the pace: the steady delay is learned a frame longer
/// too.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Numbers {
    /// The last batch's number: 0 before any.
    last: u64,
}

impl Numbers {
    pub const fn new() -> Self {
        Self { last: 0 }
    }

    /// The number of the next batch, whose evaluation saw `seen`: None
    /// before any start.
    pub fn next(&mut self, seen: Seen) -> Option<u64> {
        let last = seen.last?;
        let counted = self.last + 1;
        // The first batch, or the first after a while without any; or
        // counted too far until now.
        let begins = self.last == 0 || last > counted + LATEST || last < counted;
        self.last = seen.own.unwrap_or(if begins { last } else { counted });
        Some(self.last)
    }
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    let mut word = [0; 4];
    word.copy_from_slice(&bytes[at..at + 4]);
    u32::from_le_bytes(word)
}

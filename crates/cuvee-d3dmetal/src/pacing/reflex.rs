//! What pacing reads from the game's Reflex calls: each real frame's
//! content time and the frame whose present comes next from
//! `SetLatencyMarker`, and the game's frame cap from
//! `SetSleepMode`. Both calls still go to D3DMetal; pacing only reads
//! their arguments. `Sleep` goes to D3DMetal too, which returns at once,
//! and then holds the game ([`sleep`](super::sleep)).
//!
//! `SetReflexSync`, which Streamline also calls with frame generation,
//! is not read: D3DMetal does not have it, and of its private struct only
//! the frames per batch (byte 20) are known, which the NGX layer already
//! tells pacing.

use std::collections::VecDeque;

#[cfg(test)]
mod tests;

/// `NvAPI_D3D_SetLatencyMarker`'s interface id.
pub const SET_LATENCY_MARKER: u32 = 0xd998_4c05;
/// `NvAPI_D3D_SetSleepMode`'s interface id.
pub const SET_SLEEP_MODE: u32 = 0xac1c_a9e0;
/// `NvAPI_D3D_Sleep`'s interface id.
pub const SLEEP: u32 = 0x852c_d1d2;

/// Bytes of `NV_LATENCY_MARKER_PARAMS` pacing reads: version, frame id
/// at 8 and marker type at 16.
pub const MARKER_BYTES: usize = 20;
/// Bytes of `NV_SET_SLEEP_MODE_PARAMS` pacing reads: version, and the
/// minimum interval in microseconds at 8.
pub const SLEEP_BYTES: usize = 12;

/// The struct version both calls' first version has, in the high half of
/// the version word (its low half is the struct's size).
const VERSION_1: u32 = 1;

/// `NV_LATENCY_MARKER_TYPE`'s `SIMULATION_START`: the game begins a
/// frame's simulation, the time its content shows.
const SIMULATION_START: u32 = 0;
/// `NV_LATENCY_MARKER_TYPE`'s `PRESENT_START`: the game presents a
/// frame, and frame generation's batch for it begins inside that present.
const PRESENT_START: u32 = 5;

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

/// Reads a `SetLatencyMarker`'s parameters.
pub fn marker(bytes: &[u8; MARKER_BYTES]) -> Marker {
    let version = u32_at(bytes, 0);
    let size = (version & 0xffff) as usize;
    if version >> 16 != VERSION_1 || size < MARKER_BYTES {
        return Marker::Other;
    }
    let mut frame = [0; 8];
    frame.copy_from_slice(&bytes[8..16]);
    let frame = u64::from_le_bytes(frame);
    match u32_at(bytes, 16) {
        SIMULATION_START => Marker::Content { frame },
        PRESENT_START => Marker::Present { frame },
        _ => Marker::Other,
    }
}

/// The frame rate a `SetSleepMode` caps the game at: `Some(None)` for no
/// cap, and None for a struct pacing does not know, after which the cap it
/// had is kept.
pub fn sleep_cap(bytes: &[u8; SLEEP_BYTES]) -> Option<Option<f64>> {
    let version = u32_at(bytes, 0);
    let size = (version & 0xffff) as usize;
    if version >> 16 != VERSION_1 || size < SLEEP_BYTES {
        return None;
    }
    let interval_us = u32_at(bytes, 8);
    Some((interval_us > 0).then(|| MICROS / f64::from(interval_us)))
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
}

/// The start that names a batch whose evaluation saw start `seen` (None
/// before any), after a batch named by start `last` (0 for none). It is
/// `seen` when that is newer. Otherwise the game's `PRESENT_START` for
/// this batch's frame came after the evaluation (NGX does not order the
/// two), so the batch is named by the start after `last`.
pub fn batch_start(seen: Option<u64>, last: u64) -> Option<u64> {
    let seen = seen?;
    Some(if seen > last { seen } else { last + 1 })
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    let mut word = [0; 4];
    word.copy_from_slice(&bytes[at..at + 4]);
    u32::from_le_bytes(word)
}

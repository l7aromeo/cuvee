//! The vsync queue: what DXGI's flip-model FIFO does for a game that
//! presents with an interval of 1 or more. D3DMetal asks the drawable for
//! it (`presentAfterMinimumDuration:`), and the library's drawables answer
//! by this queue.
//!
//! Each present gets a refresh of its own, `interval` refreshes after the
//! one before, and a present waits while the swap chain's maximum frame
//! latency of presents is queued. A present counts as queued until its lead
//! ([`lead`](super::lead)) before its slot, when its copy-out starts at the
//! latest. That last stage is the library's own (Windows has none), so it
//! takes no place in the game's queue, and a latency of 1 holds the display
//! rate as it does on Windows.

use std::collections::VecDeque;

use super::lead::FIRST_LEAD;
use super::{copy_start, nearest_refresh, next_refresh};

#[cfg(test)]
mod tests;

/// DXGI's maximum frame latency when a game never sets one
/// (`IDXGIDevice1::SetMaximumFrameLatency`).
pub const DEFAULT_LATENCY: u32 = 3;
/// The largest latency DXGI accepts (`DXGI_MAX_FRAME_LATENCY`).
pub const MOST_LATENCY: u32 = 16;

/// The queue of one swap chain's presents.
#[derive(Clone, Debug)]
pub struct Fifo {
    refresh: f64,
    /// How long before its slot a copy-out starts.
    ahead: f64,
    /// A time a frame reached the display: the refresh grid's phase.
    anchor: Option<f64>,
    /// The latest slot placed.
    last: Option<f64>,
    latency: u32,
    /// Copy-out starts still ahead, in order.
    queued: VecDeque<f64>,
}

impl Default for Fifo {
    fn default() -> Self {
        Self {
            refresh: 0.0,
            ahead: 0.0,
            anchor: None,
            last: None,
            latency: DEFAULT_LATENCY,
            queued: VecDeque::new(),
        }
    }
}

impl Fifo {
    /// The display's `refresh` in seconds (0 while unknown); copy-outs
    /// start half a refresh ahead until [`Fifo::set_ahead`].
    pub fn display(&mut self, refresh: f64) {
        self.refresh = refresh;
        self.ahead = FIRST_LEAD * refresh;
    }

    /// Copy-outs start `ahead` seconds before their slot.
    pub fn set_ahead(&mut self, ahead: f64) {
        self.ahead = ahead;
    }

    /// A drawable reached the display at `presented`; 0, a dropped one, is
    /// ignored.
    pub fn shown(&mut self, presented: f64) {
        if presented > 0.0 {
            self.anchor = Some(presented);
        }
    }

    /// `SetMaximumFrameLatency`'s value, held as DXGI holds it: 0 restores
    /// the default, more than the most is held to the most.
    pub fn set_latency(&mut self, frames: u32) {
        self.latency = match frames {
            0 => DEFAULT_LATENCY,
            n => n.min(MOST_LATENCY),
        };
    }

    pub fn latency(&self) -> u32 {
        self.latency
    }

    /// Whether slots can be placed: the refresh and its phase are known.
    pub fn active(&self) -> bool {
        self.refresh > 0.0 && self.anchor.is_some()
    }

    /// The slot for a present that can make no refresh before `soonest`,
    /// at least `interval` refreshes after the last slot (an interval of 0
    /// counts as 1: it never reaches here, a present without vsync is not
    /// queued). It counts as queued. None while the queue is not active.
    pub fn place(&mut self, soonest: f64, interval: u32) -> Option<f64> {
        let anchor = self.anchor.filter(|_| self.refresh > 0.0)?;
        let mut at = next_refresh(anchor, self.refresh, soonest);
        if let Some(last) = self.last {
            // Rounded, not raised: the anchor is a shown time, which wanders
            // by microseconds around the display's refresh, and raising a
            // time a hair past a refresh to the next one skipped a refresh
            // in about half the steps (46 % measured at 4x on a 36 base).
            let next = last + f64::from(interval.max(1)) * self.refresh;
            at = at.max(nearest_refresh(anchor, self.refresh, next));
        }
        self.placed(at);
        Some(at)
    }

    /// A slot placed by the meter: it counts as queued, and later slots
    /// follow it.
    pub fn placed(&mut self, at: f64) {
        let copy = copy_start(at, self.ahead);
        let i = self.queued.partition_point(|&c| c <= copy);
        self.queued.insert(i, copy);
        self.last = Some(self.last.map_or(at, |last| last.max(at)));
    }

    /// Presents queued at `now`: placed, their copy-out not yet started.
    pub fn queued(&mut self, now: f64) -> usize {
        while self.queued.front().is_some_and(|&c| c <= now) {
            self.queued.pop_front();
        }
        self.queued.len()
    }

    /// When a present at `now` may go on: `now` while fewer than the
    /// latency are queued, else the copy-out start that brings the queue
    /// below it.
    pub fn free_at(&mut self, now: f64) -> f64 {
        let n = self.queued(now);
        let latency = self.latency as usize;
        if n >= latency {
            self.queued[n - latency]
        } else {
            now
        }
    }
}

//! One swap chain's pacing: the meter and the vsync queue together, and
//! the fate of each frame D3DMetal presents.
//!
//! The meter places paced frames. With vsync (a present interval of 1 or
//! more) a frame the meter would pass through unpaced, or a real frame it
//! would drop, gets the queue's next slot instead, so a real frame is
//! never dropped under vsync; a slot the meter placed counts as queued.

#[cfg(test)]
mod tests;

use super::fifo::Fifo;
use super::meter::{Decision, Meter, What};
use super::{COPY_LEAD, refresh_or_default};

/// What becomes of one frame D3DMetal presented.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fate {
    /// Copy it out and present it as soon as it is rendered.
    CopyNow,
    /// Copy it out at `copy_at`, a refresh and [`COPY_LEAD`] before the
    /// refresh at `slot` it is to be shown at.
    CopyAt { copy_at: f64, slot: f64 },
    /// Discard it.
    Drop,
}

/// The pacing of one swap chain.
#[derive(Clone, Debug, Default)]
pub struct Pacer {
    meter: Meter,
    fifo: Fifo,
    interval: u32,
    screen: Option<f64>,
}

impl Pacer {
    /// The refresh of the window's screen in seconds, None while unknown.
    pub fn display(&mut self, screen_refresh: Option<f64>) {
        // A refresh of 0 or less is no screen: nothing is active, and slots
        // are placed by 60 Hz.
        self.screen = screen_refresh;
        let refresh = screen_refresh.unwrap_or(0.0);
        self.meter.display(refresh);
        self.fifo.display(refresh, COPY_LEAD);
    }

    /// The game's present interval: 0 without vsync.
    pub fn set_interval(&mut self, interval: u32) {
        self.interval = interval;
    }

    pub fn interval(&self) -> u32 {
        self.interval
    }

    /// The swap chain's `SetMaximumFrameLatency`.
    pub fn set_latency(&mut self, frames: u32) {
        self.fifo.set_latency(frames);
    }

    pub fn latency(&self) -> u32 {
        self.fifo.latency()
    }

    /// The ring's slots.
    pub fn set_ring(&mut self, slots: usize) {
        self.meter.set_ring(slots);
    }

    /// Real frame `frame`'s `SIMULATION_START` at `t`.
    pub fn content(&mut self, frame: u64, t: f64) {
        self.meter.content(frame, t);
    }

    /// Real frame `frame`'s batch begins, with `generated` frames before
    /// it, as the generator makes them (None: not known).
    pub fn batch(&mut self, frame: u64, generated: Option<u32>) {
        self.meter.batch(frame, generated);
    }

    /// A present at `now` that bypasses the ring.
    pub fn skip(&mut self) {
        self.meter.skip();
    }

    /// D3DMetal presented a frame of the ring at `now`.
    pub fn present(&mut self, now: f64) -> (Fate, Decision) {
        let decision = self.meter.present(now);
        let refresh = refresh_or_default(self.screen);
        let fate = settle(decision, &mut self.fifo, self.interval, now, refresh);
        (fate, decision)
    }

    /// A drawable reached the display at `presented` (0: dropped);
    /// `scheduled` when the presenter placed it.
    pub fn shown(&mut self, presented: f64, scheduled: bool) {
        self.meter.shown(presented, scheduled);
        self.fifo.shown(presented);
    }

    /// When the game's Present at `now` may go on: with vsync, once the
    /// queue holds fewer than the latency; at once without.
    pub fn free_at(&mut self, now: f64) -> f64 {
        if self.interval >= 1 {
            self.fifo.free_at(now)
        } else {
            now
        }
    }

    pub fn meter(&self) -> &Meter {
        &self.meter
    }

    pub fn fifo(&self) -> &Fifo {
        &self.fifo
    }
}

/// The fate of a frame the meter decided on at `now`, with the queue at
/// `interval` and slots of `refresh`.
fn settle(decision: Decision, fifo: &mut Fifo, interval: u32, now: f64, refresh: f64) -> Fate {
    let mut what = decision.what;
    if interval >= 1 {
        let unpaced = match what {
            What::PresentAt(at) => {
                fifo.placed(at);
                false
            }
            What::PassThrough => true,
            What::Drop => decision.real,
        };
        if unpaced && let Some(at) = fifo.place(now + refresh + COPY_LEAD, interval) {
            what = What::PresentAt(at);
        }
    }
    match what {
        What::PassThrough => Fate::CopyNow,
        What::PresentAt(slot) => Fate::CopyAt {
            copy_at: slot - refresh - COPY_LEAD,
            slot,
        },
        What::Drop => Fate::Drop,
    }
}

//! Reflex's `Sleep`: where the game is held while frame generation is
//! paced.
//!
//! Streamline presents a batch's frames on a thread of its own and takes
//! the game's next frame as soon as it is made. Held only at its presents,
//! the game outran the display (39.7 real frames a second at 4x on 144 Hz,
//! where 36 fill it) and Streamline dropped a generated frame from 86 of
//! 200 batches to catch up, measured in a sample scene. Held at the start
//! of each frame instead, as NVIDIA's driver holds it, the game begins its
//! frames a batch span apart, and every frame it hands over gets a refresh
//! of its own.
//!
//! The same hold moves the game's clock ([`Sleep::shift`]): frames begun a
//! little later each, until they come a refresh later than they would have,
//! leave one refresh empty, and Core Animation shows a frame it had queued
//! there. At 2x that is how its queue is drained ([`super::drain`]).

use super::late::LATELY;

#[cfg(test)]
mod tests;

/// How far a shift moves each frame, in refreshes: a quarter, so that none
/// shows as a step on screen (moved half a batch at a time, the first showed
/// as a repeat).
pub const STEP: f64 = 0.25;
/// The steps that make a refresh.
const STEPS: i32 = (1.0 / STEP) as i32;

/// When the game's frames may begin.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sleep {
    /// When the game's last frame was to begin, None before it first asked.
    woke: Option<f64>,
    /// How long its batch lasts on screen, in seconds; 0 while the game is
    /// not held.
    span: f64,
    /// Steps the game's clock is still to be moved by, one at each frame:
    /// later above 0, earlier below.
    steps: i32,
    /// When the last frame that a stall held up began, None for none.
    stalled: Option<f64>,
}

impl Sleep {
    /// The game asks at `now` when its next frame may begin, with its
    /// batch's `span` on screen while it is held: a span after the last
    /// one was to begin, at once when that has passed (a game that asks
    /// late does not make it up, so no burst follows a slow frame), and at
    /// once when not held.
    ///
    /// A shift under way moves the frame by a step of a `refresh`. A game no
    /// longer held keeps its own time, and what is left of the shift is
    /// dropped.
    pub fn wake(&mut self, now: f64, span: Option<f64>, refresh: f64) -> f64 {
        self.span = span.unwrap_or(0.0);
        let wake = if let (Some(span), Some(woke)) = (span, self.woke) {
            let step = self.steps.signum();
            self.steps -= step;
            now.max(woke + span + f64::from(step) * STEP * refresh)
        } else {
            self.steps = 0;
            now
        };
        self.woke = Some(wake);
        wake
    }

    /// The frame [`Sleep::wake`] gave a time began at `at`. The next one
    /// makes up for a late start, so the game keeps its place on the
    /// display's clock.
    ///
    /// A start a refresh late or more is a stall of the whole game, in
    /// `Sleep` or right after it, and the whole refreshes of it are lost:
    /// the display went through them without the frames that are late. Made
    /// up for, those come on top of the ones it takes from then on: in a
    /// traced run at 4x a frame begun 26 ms late had the next follow after
    /// 1.6 ms, the presents were held for 0.6 s and Streamline left a
    /// generated frame out, a jump on screen. So the next frame makes up
    /// for the part of a refresh alone, and the game's frames begin at the
    /// same place between two refreshes as before.
    ///
    /// Stalls no further apart than [`LATELY`] are how the game runs, as on
    /// a Mac short of processor time, and each is made up for in full: the
    /// lead that gives the game is what hides the next. But not one as long
    /// as a batch: every frame would be shown that much later to hide it.
    pub fn began(&mut self, at: f64, refresh: f64) {
        let Some(woke) = self.woke.filter(|_| refresh > 0.0) else {
            return;
        };
        let lost = ((at - woke) / refresh).floor();
        if lost >= 1.0 {
            let alone = self.stalled.is_none_or(|last| at - last > LATELY);
            self.stalled = Some(at);
            if alone || at - woke >= self.span {
                self.woke = Some(woke + lost * refresh);
            }
        }
    }

    /// Moves the game's clock `refreshes` later (below 0: earlier), a step
    /// at each frame from the next one on, so that no frame's step shows.
    pub fn shift(&mut self, refreshes: i32) {
        self.steps = refreshes.saturating_mul(STEPS);
    }

    /// Whether a shift is under way.
    pub fn shifting(&self) -> bool {
        self.steps != 0
    }

    /// Whether the game ever asked: one that never does is held at its
    /// presents alone.
    pub fn asked(&self) -> bool {
        self.woke.is_some()
    }
}

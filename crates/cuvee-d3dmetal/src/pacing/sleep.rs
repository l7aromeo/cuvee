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

#[cfg(test)]
mod tests;

/// How much of the game's lead over the display one `Sleep` takes back:
/// half, so a lead measured a batch late is not taken twice.
pub const DRAIN: f64 = 0.5;
/// The most one `Sleep` takes back, in refreshes: a quarter, so a batch's
/// lead goes over a dozen frames or more, never a step on screen (taken
/// half at a time, the first steps of a batch's lead showed as a repeat).
pub const DRAIN_MOST: f64 = 0.25;

/// When the game's frames may begin.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sleep {
    /// When the game's last frame began, None before it first asked.
    woke: Option<f64>,
    /// The least any frame scheduled since the game last asked was pushed
    /// past its refresh: when every one was, the game is at least this far
    /// ahead of the display. None when none came.
    least_pushed: Option<f64>,
}

impl Sleep {
    /// The game asks at `now` when its next frame may begin, with its
    /// batch's `span` on screen while it is held: a span after the last
    /// one began, at once when that has passed (a frame that came late is
    /// not made up for, so no burst follows a hitch), and at once when
    /// not held.
    ///
    /// A game that began held, or was held only at its presents, can be a
    /// batch ahead of the display: every frame finds the refresh its delay
    /// gives it taken and is pushed later, and reaches the screen that much
    /// late (in a sample scene the real frame's delay stayed at 81 ms).
    /// Each frame then begins [`DRAIN`] of the least push later, at most
    /// [`DRAIN_MOST`] of a `refresh`, until frames are no longer pushed.
    pub fn wake(&mut self, now: f64, span: Option<f64>, refresh: f64) -> f64 {
        let ahead = self.least_pushed.take().unwrap_or(0.0);
        let back = (DRAIN * ahead).min(DRAIN_MOST * refresh);
        let wake = match (span, self.woke) {
            (Some(span), Some(woke)) => now.max(woke + span + back),
            _ => now,
        };
        self.woke = Some(wake);
        wake
    }

    /// A frame was scheduled `seconds` past the refresh its delay gave it
    /// (0 when it got that refresh).
    pub fn pushed(&mut self, seconds: f64) {
        let seconds = seconds.max(0.0);
        self.least_pushed = Some(
            self.least_pushed
                .map_or(seconds, |least| least.min(seconds)),
        );
    }

    /// Whether the game ever asked: one that never does is held at its
    /// presents alone.
    pub fn asked(&self) -> bool {
        self.woke.is_some()
    }
}

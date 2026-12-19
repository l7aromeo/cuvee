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

/// When the game's frames may begin.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sleep {
    /// When the game's last frame began, None before it first asked.
    woke: Option<f64>,
}

impl Sleep {
    /// The game asks at `now` when its next frame may begin, with its
    /// batch's `span` on screen while it is held: a span after the last
    /// one began, at once when that has passed (a frame that came late is
    /// not made up for, so no burst follows a hitch), and at once when
    /// not held.
    pub fn wake(&mut self, now: f64, span: Option<f64>) -> f64 {
        let wake = match (span, self.woke) {
            (Some(span), Some(woke)) => now.max(woke + span),
            _ => now,
        };
        self.woke = Some(wake);
        wake
    }

    /// Whether the game ever asked: one that never does is held at its
    /// presents alone.
    pub fn asked(&self) -> bool {
        self.woke.is_some()
    }
}

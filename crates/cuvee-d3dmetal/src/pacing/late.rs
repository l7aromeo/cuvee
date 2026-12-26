//! The game's late frames, and how much of the queue each used up.
//!
//! A frame that comes later than the game's do is hidden while frames of
//! before it are still queued: the display shows those, one a refresh. Once
//! the game has caught up they are queued again, and they are what hides
//! the next late one. Read as they stand they are lag, more frames queued
//! than the spare, and the drain would take them away in between. So it
//! leaves as many queued as the late frames of the last [`LATELY`] seconds
//! used up ([`Drain::keep`](super::drain::Drain::keep)).
//!
//! How late a frame is shows in how long before the last frame's refresh it
//! could have been shown, had it not been held for a ring slot: in whole
//! refreshes, how much less than any of the last [`RECENT`] frames.

use std::collections::VecDeque;

use super::meter::RECENT;

#[cfg(test)]
mod tests;

/// How long what the game did is taken as how it runs, in seconds: late
/// frames closer together are to be hidden, and so are its stalls
/// ([`Sleep::began`](super::sleep::Sleep::began)); one further apart is
/// shown, rather than every frame until the next be shown later for it. In
/// a simulated 4x game with a frame 20 ms late every 7 s, twice as long hid
/// three in four of them and showed every frame 12 ms later.
pub const LATELY: f64 = 5.0;

/// The late frames of one swap chain's game.
#[derive(Clone, Debug, Default)]
pub struct Late {
    /// How many refreshes early each of the last [`RECENT`] frames was
    /// ([`Self::came`]).
    early: VecDeque<i64>,
    /// The late frames of the last [`LATELY`] seconds: when each came and by
    /// how many refreshes, oldest first. One as late or less than a newer
    /// one tells nothing more and is left out, so the first is the latest.
    late: VecDeque<(f64, u32)>,
}

impl Late {
    /// A frame came at `now` that could have been shown `early` refreshes
    /// before the last frame's. One late by more than `most` refreshes, as
    /// many as can be queued, is a pause no queue hides.
    pub fn came(&mut self, now: f64, early: i64, most: u32) {
        if self.early.len() == RECENT {
            let least = self.early.iter().copied().min().unwrap_or(early);
            let late = u32::try_from(least - early).unwrap_or(0);
            if (1..=most).contains(&late) {
                self.late.retain(|&(_, other)| other > late);
                self.late.push_back((now, late));
            }
            self.early.pop_front();
        }
        self.early.push_back(early);
        self.late.retain(|&(at, _)| now - at <= LATELY);
    }

    /// The most refreshes one of the game's frames was late by lately.
    pub fn most(&self) -> u32 {
        self.late.front().map_or(0, |&(_, late)| late)
    }

    /// The frames that come from now on are paced anew: nothing of the ones
    /// before tells how late they are.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

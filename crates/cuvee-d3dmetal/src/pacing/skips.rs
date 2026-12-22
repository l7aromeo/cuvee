//! The content slots left empty for good.
//!
//! Core Animation shows a queued frame at a slot that got none, so an empty
//! slot leaves its queue a frame shallower, and the drain has to know. But
//! where the frames' content times fall near a refresh's edge, their jitter
//! rounds them to either side of it: one slot is left empty and another gets
//! two frames, in turn, with the queue as deep after both as before. A
//! traced minute at 4x had about 600 of each. Told of the empty ones alone,
//! the drain took the queue for shallower than it was: it refilled a spare
//! that was there, and left alone the frames it should have drained.
//!
//! So slots are counted on balance, an empty one against a shared one, and
//! the drain is told only where the balance passes the most it was in the
//! last [`STEADY`] frames placed, those a round of the drain starts from.

use std::collections::VecDeque;

use super::drain::STEADY;

#[cfg(test)]
mod tests;

/// The slots of one swap chain.
#[derive(Clone, Debug, Default)]
pub struct Skips {
    /// Slots left empty so far, less the frames placed on a slot that had
    /// one.
    balance: i64,
    /// The balance at each of the last [`STEADY`] frames, oldest first.
    recent: VecDeque<i64>,
}

impl Skips {
    /// A frame was placed `slots` content slots after the one before it: 1
    /// for the next slot, 0 for the same one.
    pub fn placed(&mut self, slots: i64) {
        self.balance += slots - 1;
    }

    /// `slots` of the empty ones are not the schedule's (below 0: of the
    /// shared ones): the drain left them itself, and counts them itself.
    pub fn own(&mut self, slots: i64) {
        self.balance -= slots;
    }

    /// How many slots were left empty for good up to the last frame placed,
    /// each told once. Not asked at a frame, its slots count at the next
    /// one asked at.
    pub fn lasting(&mut self) -> u32 {
        let most = self.recent.iter().copied().max();
        let empty = most.map_or(0, |most| (self.balance - most).max(0));
        if self.recent.len() == STEADY {
            self.recent.pop_front();
        }
        self.recent.push_back(self.balance);
        u32::try_from(empty).unwrap_or(u32::MAX)
    }
}

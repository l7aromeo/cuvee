//! The order frames reach the display in: each frame D3DMetal presents is
//! numbered as it is presented, and each copy-out says whether a frame
//! presented after it was copied out first. That would show the picture
//! stepping forward, then back.
//!
//! Copy-outs committed in order can still finish out of order on the GPU,
//! each waiting for its own frame's render, and Core Animation then shows
//! two copies queued for one refresh in the order they finished. A frame
//! that shares its slot with the frame before it (a refilled batch's extra
//! frame) waits for that frame's copy-out on the GPU ([`waits_for`]).

use std::sync::atomic::{AtomicU64, Ordering};

use super::decide::Fate;

#[cfg(test)]
mod tests;

/// Presents numbered and copied out, across threads.
#[derive(Debug, Default)]
pub struct Order {
    /// The last number given.
    presented: AtomicU64,
    /// The highest number copied out.
    copied: AtomicU64,
}

impl Order {
    pub const fn new() -> Self {
        Self {
            presented: AtomicU64::new(0),
            copied: AtomicU64::new(0),
        }
    }

    /// Numbers a present, from 1.
    pub fn presented(&self) -> u64 {
        self.presented
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1)
    }

    /// A frame handed Core Animation's own drawable instead of a ring slot:
    /// shown as soon as it is presented, so numbered and copied out at
    /// once. A ring frame presented before it and copied out after it then
    /// reads as out of order.
    pub fn bypassed(&self) {
        let number = self.presented();
        self.copied(number);
    }

    /// Present `number` is copied out: false when one presented after it
    /// was copied out first. 0, a frame never numbered, is in order, and so
    /// is the same frame copied again: the picture does not step back.
    pub fn copied(&self, number: u64) -> bool {
        number == 0 || self.copied.fetch_max(number, Ordering::Relaxed) <= number
    }
}

/// Whether a frame's copy-out, by its `fate`, waits on the GPU for the
/// copy-out of the frame before it, which the presenter runs at `before`
/// (None: committed already, or discarded). Only a copy-out committed
/// after that frame's may wait: both go on one queue, and one waiting for
/// a signal committed behind it would hold the queue for good. Copy-outs
/// of one time run in the order they came, so the same time waits.
pub fn waits_for(before: Option<f64>, fate: Fate) -> bool {
    match (before, fate) {
        (None, Fate::CopyNow | Fate::CopyAt { .. }) => true,
        (Some(before), Fate::CopyAt { copy_at, .. }) => copy_at >= before,
        (Some(_), Fate::CopyNow) | (_, Fate::Drop) => false,
    }
}

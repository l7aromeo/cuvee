//! The order frames reach the display in: each frame D3DMetal presents is
//! numbered as it is presented, and each copy-out says whether a frame
//! presented after it was copied out first. That would show the picture
//! stepping forward, then back.
//!
//! Copied out in order, two frames can still be shown in the other one:
//! Core Animation showed copies whose GPU work ended together in either
//! order. So each copy-out waits on the GPU for the one before it
//! ([`Before`]).

use std::sync::atomic::{AtomicU64, Ordering};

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

/// The copy-out before each one: what it waits for on the GPU, so that
/// its copy ends after that one's. Two frames are copied out together when
/// one waits behind the other for the next refresh
/// ([`Meter::copy_at`](super::meter::Meter::copy_at)), and when a refilled
/// batch's extra frame follows the frame before it; in a sample scene the
/// copies of 21 of 344 such pairs ended within a microsecond, and 4 of
/// those were shown in the other order.
#[derive(Debug)]
pub struct Before<E> {
    /// The last copy-out: its layer, and the event and value it signals
    /// when its copy has ended.
    last: Option<(usize, E, u64)>,
}

impl<E> Default for Before<E> {
    fn default() -> Self {
        Self::new()
    }
}

impl<E> Before<E> {
    pub const fn new() -> Self {
        Self { last: None }
    }

    /// A copy-out for `layer` that signals `event` with `value` when its
    /// copy has ended: the event and value of the copy-out before it, when
    /// that was the same layer's. Another layer's is shown apart from it.
    pub fn copy(&mut self, layer: usize, event: E, value: u64) -> Option<(E, u64)> {
        let (before, event, value) = self.last.replace((layer, event, value))?;
        (before == layer).then_some((event, value))
    }
}

/// Whether a copy-out that signals `value` is still to end, its event
/// being at `signaled`: one that ended needs no waiting for.
pub fn unended(signaled: u64, value: u64) -> bool {
    signaled < value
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

    /// A frame handed Core Animation's own drawable instead of a ring slot,
    /// before those scheduled earlier were copied out: shown as soon as it
    /// is presented, so numbered and copied out at once. Each of them,
    /// copied out after it, then reads as out of order.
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

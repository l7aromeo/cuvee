//! Counting what happens every frame without a line for each time.

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicU64, Ordering};

use crate::nvapi::Call;

/// The first times are all told.
const TOLD_IN_FULL: u64 = 3;

/// Counts an event and says when to log it: the first three times, then at
/// the 10th, 100th, 1000th and so on.
#[derive(Debug, Default)]
pub struct Tally(AtomicU64);

impl Tally {
    #[must_use]
    pub const fn new() -> Self {
        Self(AtomicU64::new(0))
    }

    /// Counts one; which time it is, when that is one to log.
    pub fn count(&self) -> Option<u64> {
        let time = self.0.fetch_add(1, Ordering::Relaxed) + 1;
        (time <= TOLD_IN_FULL || is_power_of_ten(time)).then_some(time)
    }
}

/// A tally for each call, so that the first times of every one are told.
#[derive(Debug, Default)]
pub struct Tallies([Tally; Call::ALL.len()]);

impl Tallies {
    #[must_use]
    pub const fn new() -> Self {
        Self([const { Tally::new() }; Call::ALL.len()])
    }

    /// The tally of `call`.
    #[must_use]
    pub fn of(&self, call: Call) -> &Tally {
        &self.0[call as usize]
    }
}

/// Whether `number` is 1, 10, 100 and so on.
fn is_power_of_ten(number: u64) -> bool {
    number
        .checked_ilog10()
        .is_some_and(|digits| 10_u64.pow(digits) == number)
}

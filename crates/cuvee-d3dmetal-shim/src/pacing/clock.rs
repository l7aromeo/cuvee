//! The host clock pacing runs on: `mach_absolute_time` in seconds, the
//! base Core Animation's present times, `presentedTime` and Metal's GPU
//! times all share.

use std::sync::OnceLock;

use mach2::mach_time::{
    mach_absolute_time, mach_timebase_info, mach_timebase_info_data_t, mach_wait_until,
};

/// Seconds per host tick.
fn tick() -> f64 {
    static TICK: OnceLock<f64> = OnceLock::new();
    *TICK.get_or_init(|| {
        let mut base = mach_timebase_info_data_t { numer: 0, denom: 0 };
        // SAFETY: fills the struct it is given.
        let ok = unsafe { mach_timebase_info(&mut base) } == 0;
        if ok && base.denom > 0 {
            f64::from(base.numer) / f64::from(base.denom) * 1e-9
        } else {
            // Apple silicon's and Intel's ticks are both nanoseconds where
            // the base cannot be read.
            1e-9
        }
    })
}

/// The host time now, in seconds.
pub(crate) fn now() -> f64 {
    // SAFETY: takes nothing, returns the tick count.
    (unsafe { mach_absolute_time() }) as f64 * tick()
}

/// Host ticks in `seconds`.
pub(crate) fn ticks(seconds: f64) -> u64 {
    (seconds.max(0.0) / tick()) as u64
}

/// Waits precisely until the host time `at`: a timed wait not coalesced
/// with other timers, unlike a condition variable's.
pub(crate) fn wait_until(at: f64) {
    let deadline = (at.max(0.0) / tick()) as u64;
    // SAFETY: waits until the given tick count; an interrupted wait only
    // returns early, and the caller looks at the time again.
    unsafe { mach_wait_until(deadline) };
}

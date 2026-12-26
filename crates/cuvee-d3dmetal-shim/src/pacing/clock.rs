//! The host clock pacing runs on: `mach_absolute_time` in seconds, the
//! base Core Animation's present times, `presentedTime` and Metal's GPU
//! times all share.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::OnceLock;

use libc::{EV_ADD, EV_ERROR, EV_ONESHOT, EVFILT_TIMER, NOTE_CRITICAL, NOTE_NSECONDS};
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

/// Waits until the host time `at`, or until interrupted. On a
/// time-constraint thread, as the presenter is, it ends on time. On an
/// ordinary thread macOS ends it late, by up to half its length and at most
/// 10 ms, to wake the processor less often: there it is for short steps
/// alone, and [`sleep_until`] for the rest.
pub(crate) fn wait_until(at: f64) {
    let deadline = (at.max(0.0) / tick()) as u64;
    // SAFETY: waits until the given tick count; an interrupted wait only
    // returns early, and the caller looks at the time again.
    unsafe { mach_wait_until(deadline) };
}

/// Sleeps until the host time `at` and wakes on time on any thread, the
/// game's included: on a timer marked critical, which macOS does not put
/// off, and on an ordinary timed wait where there is none to be had.
pub(crate) fn sleep_until(at: f64) {
    let mut left = at - now();
    // An interrupted wait returns early.
    while left > 0.0 {
        if !wait_critical(left) {
            wait_until(at);
        }
        left = at - now();
    }
}

/// Waits `seconds`, or until interrupted, on a critical timer in a kernel
/// queue made for it. False without waiting when the queue or the timer
/// cannot be made, as in a game with no file descriptor left.
fn wait_critical(seconds: f64) -> bool {
    // SAFETY: takes nothing; returns a new descriptor, or -1.
    let queue = unsafe { libc::kqueue() };
    if queue < 0 {
        return false;
    }
    // SAFETY: a descriptor just made, which nothing else owns or closes.
    let queue = unsafe { OwnedFd::from_raw_fd(queue) };
    let timer = libc::kevent {
        ident: 0,
        filter: EVFILT_TIMER,
        flags: EV_ADD | EV_ONESHOT,
        fflags: NOTE_NSECONDS | NOTE_CRITICAL,
        data: (seconds * 1e9) as isize,
        udata: std::ptr::null_mut(),
    };
    let mut fired = timer;
    // SAFETY: reads the one change and writes at most one event, both of
    // which outlive the call; without a timeout the timer ends the wait.
    let events = unsafe {
        libc::kevent(
            queue.as_raw_fd(),
            &raw const timer,
            1,
            &raw mut fired,
            1,
            std::ptr::null(),
        )
    };
    match events {
        1 => fired.flags & EV_ERROR == 0,
        _ => std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted,
    }
}

//! The presenter's plan: which copy-out runs next, and how a thread waits
//! for a time precisely.
//!
//! A scheduled frame's copy-out runs on the presenter thread at its time
//! ([`Meter::copy_at`](super::meter::Meter::copy_at)). Timed waits on a
//! condition variable wake late (up to 3.3 ms on the presenter, a steady
//! 2 ms on D3DMetal's ordinary thread while the user was idle: timer
//! coalescing), so a wait sleeps on the condition variable until a little
//! before its time and spends the rest in timed waits of its own
//! (`mach_wait_until`) ([`wake`]).
//!
//! The presenter is a time-constraint thread, as Core Animation's and
//! audio's are, whose waits are not coalesced with other timers and end on
//! time ([`policy`]). D3DMetal's thread is not: its waits end late by up to
//! half their length, so it waits the rest in short steps
//! ([`SHORT_SLEEP`]).

#[cfg(test)]
mod tests;

/// The presenter leaves its condition variable this long before a
/// copy-out, in seconds, and waits the rest precisely.
pub const WAKE_EARLY: f64 = 0.001;
/// A request for a slot on a full ring leaves the condition variable this
/// long before its limit, in seconds, and looks again in short sleeps.
pub const RING_WAKE_EARLY: f64 = 0.003;
/// The short sleeps between looks for a free slot, in seconds.
pub const SHORT_SLEEP: f64 = 0.00025;
/// The CPU one copy-out needs per refresh, in seconds: an acquire, a blit
/// encode and a commit take 0.04 to 0.12 ms (measured on an M4 Pro),
/// four times over for headroom.
pub const COMPUTATION: f64 = 0.0005;
/// How soon a copy-out must be done once due, in seconds: the scheduler
/// runs the thread with the nearest such limit first. With this one the
/// presenter began at most 0.13 ms after its time in traced runs, well
/// inside the lead's margin ([`MARGIN`](super::lead::MARGIN)).
pub const CONSTRAINT: f64 = 0.002;

/// How to wait for a time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wake {
    /// It is due.
    Now,
    /// Sleep this long on the condition variable; something may come
    /// sooner.
    Sleep(f64),
    /// Wait this long precisely, then look again.
    Exact(f64),
}

/// How to wait at `now` for `deadline`: on the condition variable until
/// `early` before it, then precisely, at most `step` at a time when given.
pub fn wake(now: f64, deadline: f64, early: f64, step: Option<f64>) -> Wake {
    let wait = deadline - now;
    if wait <= 0.0 {
        Wake::Now
    } else if wait > early {
        Wake::Sleep(wait - early)
    } else {
        Wake::Exact(step.map_or(wait, |s| wait.min(s)))
    }
}

/// The presenter thread's time-constraint policy, in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Policy {
    /// One screen refresh: about one copy-out per shown frame.
    pub period: f64,
    pub computation: f64,
    pub constraint: f64,
}

/// The policy for a screen of `refresh` (60 Hz while none is known); set
/// again whenever the period changes.
pub fn policy(refresh: Option<f64>) -> Policy {
    Policy {
        period: super::refresh_or_default(refresh),
        computation: COMPUTATION,
        constraint: CONSTRAINT,
    }
}

/// One scheduled copy-out.
#[derive(Clone, Debug, PartialEq)]
pub struct Job<T> {
    pub item: T,
    /// When its copy-out runs.
    pub copy_at: f64,
    /// The refresh it is to be shown at.
    pub slot: f64,
    /// When it was scheduled.
    pub queued_at: f64,
}

/// What the presenter does next.
#[derive(Clone, Debug, PartialEq)]
pub enum Next<T> {
    /// Nothing is scheduled: sleep until something is.
    Idle,
    Wait(Wake),
    /// Copy this frame out now.
    Run(Job<T>),
}

/// The copy-outs scheduled, by time, and how late they ran.
#[derive(Clone, Debug)]
pub struct Jobs<T> {
    jobs: Vec<Job<T>>,
    /// When the last copy-out was done.
    idle_since: Option<f64>,
    worst_late: f64,
    backlogged: u64,
}

impl<T> Default for Jobs<T> {
    fn default() -> Self {
        Self {
            jobs: Vec::new(),
            idle_since: None,
            worst_late: 0.0,
            backlogged: 0,
        }
    }
}

impl<T> Jobs<T> {
    /// Schedules `item`'s copy-out at `copy_at` for the refresh at `slot`,
    /// at `now`. Jobs due at the same time run in the order scheduled.
    pub fn push(&mut self, item: T, copy_at: f64, slot: f64, now: f64) {
        let i = self.jobs.partition_point(|j| j.copy_at <= copy_at);
        self.jobs.insert(
            i,
            Job {
                item,
                copy_at,
                slot,
                queued_at: now,
            },
        );
    }

    /// What to do at `now`. A job handed out to run counts how late it
    /// runs, unless the presenter was still busy with the one before
    /// (counted apart: due together, or a backlog).
    pub fn next(&mut self, now: f64) -> Next<T> {
        let Some(first) = self.jobs.first() else {
            return Next::Idle;
        };
        match wake(now, first.copy_at, WAKE_EARLY, None) {
            Wake::Now => {}
            w => return Next::Wait(w),
        }
        let job = self.jobs.remove(0);
        // A job scheduled after its time is late from when it came.
        let due = job.copy_at.max(job.queued_at);
        if self.idle_since.is_none_or(|idle| idle <= due) {
            self.worst_late = self.worst_late.max(now - due);
        } else {
            self.backlogged += 1;
        }
        Next::Run(job)
    }

    /// The copy-out handed out last was done at `now`.
    pub fn done(&mut self, now: f64) {
        self.idle_since = Some(now);
    }

    pub fn len(&self) -> usize {
        self.jobs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.jobs.is_empty()
    }

    /// The latest any copy-out began after its time, in seconds.
    pub fn worst_late(&self) -> f64 {
        self.worst_late
    }

    /// Copy-outs that waited for the one before.
    pub fn backlogged(&self) -> u64 {
        self.backlogged
    }
}

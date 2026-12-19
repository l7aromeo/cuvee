//! The presenter thread: each scheduled frame's copy-out at its time, its
//! lead ([`lead`](cuvee_d3dmetal::pacing::lead)) before its slot.
//!
//! It is a time-constraint thread, as Core Animation's and audio's are, so
//! its timed waits are not coalesced with other timers. It sleeps on a
//! condition variable until a little before a copy-out is due and waits
//! the rest precisely ([`presenter::wake`]).

use std::sync::OnceLock;

use cuvee_d3dmetal::pacing::presenter::{self, Jobs, Next, Wake};
use mach2::thread_policy::{
    THREAD_TIME_CONSTRAINT_POLICY, THREAD_TIME_CONSTRAINT_POLICY_COUNT, thread_policy_set,
    thread_policy_t, thread_time_constraint_policy,
};
use objc2::DefinedClass;
use objc2::rc::{Retained, autoreleasepool};

use super::drawable::Drawable;
use super::lock::{Condvar, Lock};
use super::{clock, copy, events};
use crate::log;

/// A drawable waiting for its copy-out, handed to the presenter thread.
struct Sent(Retained<Drawable>);

// SAFETY: the drawable's state is atomics and retained objects Metal and
// Core Animation allow on any thread; retain and release are thread-safe.
// D3DMetal's thread hands it over and only the presenter uses it then.
unsafe impl Send for Sent {}

struct Plan {
    jobs: Lock<Jobs<Sent>>,
    changed: Condvar,
}

fn plan() -> &'static Plan {
    static PLAN: OnceLock<Plan> = OnceLock::new();
    PLAN.get_or_init(|| Plan {
        jobs: Lock::new(Jobs::default()),
        changed: Condvar::new(),
    })
}

/// Starts the presenter, once: with the first ring, so it is already a
/// time-constraint thread waiting when the first frame is scheduled
/// (started at that frame, with every core busy, it began its first
/// copy-out 2.4 ms late).
pub(super) fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        let spawned = std::thread::Builder::new()
            .name("cuvee-presenter".into())
            .spawn(run);
        if spawned.is_err() {
            log::say(format_args!("pacing: the presenter thread could not start"));
        }
    });
}

/// Schedules `drawable`'s copy-out at `copy_at`, for the refresh at `slot`,
/// a frame of real frame `batch`'s batch.
pub(super) fn schedule(drawable: Retained<Drawable>, copy_at: f64, slot: f64, batch: u64) {
    let plan = plan();
    let mut jobs = plan.jobs.lock();
    jobs.push(Sent(drawable), copy_at, slot, batch, clock::now());
    // Notified under the lock: a producer preempted between the two would
    // leave the presenter asleep with a job it does not know of.
    plan.changed.notify_all();
}

/// The latest a copy-out began after its time, copy-outs that waited for
/// the one before, and frames let go to drain Core Animation's queue.
pub(super) fn lateness() -> (f64, u64, u64) {
    let jobs = plan().jobs.lock();
    (jobs.worst_late(), jobs.backlogged(), jobs.drained())
}

/// Layer `key`'s copy-out begun at `copied_at` was shown `late` seconds
/// past its refresh: whether Core Animation's queue is backed up.
pub(super) fn shown(key: usize, copied_at: f64, late: f64) {
    plan().jobs.lock().shown(key, copied_at, late);
}

/// Layer `key`'s copy-out begun at `copied_at` waited `waited` seconds
/// for a drawable: a long wait says Core Animation's queue is backed up.
pub(super) fn waited(key: usize, copied_at: f64, waited: f64) {
    plan().jobs.lock().waited(key, copied_at, waited);
}

fn run() {
    let plan = plan();
    let mut period = None;
    let mut jobs = plan.jobs.lock();
    loop {
        real_time(&mut period);
        jobs.set_screen(super::screen::refresh(), super::screen::number());
        match jobs.next(clock::now()) {
            Next::Idle => plan.changed.wait(&mut jobs),
            Next::Wait(Wake::Sleep(seconds)) => plan.changed.wait_for(&mut jobs, seconds),
            Next::Wait(Wake::Exact(seconds)) => {
                drop(jobs);
                clock::wait_until(clock::now() + seconds);
                jobs = plan.jobs.lock();
            }
            Next::Wait(Wake::Now) => {}
            Next::Run(job) => {
                drop(jobs);
                events::job(clock::now(), job.copy_at);
                autoreleasepool(|_| {
                    copy::copy_out(job.item.0.ivars(), Some(job.slot), job.item.0.ring())
                });
                drop(job);
                events::job_done(clock::now());
                jobs = plan.jobs.lock();
                jobs.done(clock::now());
            }
            Next::Drain(job) => {
                drop(jobs);
                events::drained(clock::now(), job.item.0.ring());
                copy::drain(job.item.0.ivars(), job.slot);
                drop(job);
                jobs = plan.jobs.lock();
            }
        }
    }
}

/// Makes the calling thread a time-constraint thread with a period of one
/// screen refresh, again whenever the refresh changes.
fn real_time(period: &mut Option<f64>) {
    let wanted = presenter::policy(super::screen::refresh());
    if *period == Some(wanted.period) {
        return;
    }
    *period = Some(wanted.period);
    let mut policy = thread_time_constraint_policy {
        period: clock::ticks(wanted.period) as u32,
        computation: clock::ticks(wanted.computation) as u32,
        constraint: clock::ticks(wanted.constraint) as u32,
        preemptible: 1,
    };
    // SAFETY: sets this thread's policy from a policy struct of the flavor
    // and count named; the struct outlives the call. The thread's port
    // comes without a new reference, so nothing leaks.
    let result = unsafe {
        thread_policy_set(
            libc::pthread_mach_thread_np(libc::pthread_self()),
            THREAD_TIME_CONSTRAINT_POLICY,
            (&raw mut policy).cast::<i32>() as thread_policy_t,
            THREAD_TIME_CONSTRAINT_POLICY_COUNT,
        )
    };
    if result != 0 {
        log::say(format_args!(
            "pacing: the presenter runs without a time constraint ({result})"
        ));
    }
}

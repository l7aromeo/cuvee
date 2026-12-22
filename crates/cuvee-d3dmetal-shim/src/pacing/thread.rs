//! The presenter thread: each scheduled frame's copy-out at its time
//! ([`Meter::copy_at`](cuvee_d3dmetal::pacing::meter::Meter::copy_at)).
//!
//! It is a time-constraint thread, as Core Animation's and audio's are, so
//! its timed waits are not coalesced with other timers. It sleeps on a
//! condition variable until a little before a copy-out is due and waits
//! the rest precisely ([`presenter::wake`]).
//!
//! What goes to Core Animation on another thread waits for it first
//! ([`follow`]).

use std::sync::OnceLock;

use cuvee_d3dmetal::pacing::presenter::{self, Go, Jobs, Next, Wake};
use cuvee_d3dmetal::tally::Tally;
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
    /// A copy-out was scheduled.
    changed: Condvar,
    /// A copy-out was done.
    done: Condvar,
}

fn plan() -> &'static Plan {
    static PLAN: OnceLock<Plan> = OnceLock::new();
    PLAN.get_or_init(|| Plan {
        jobs: Lock::new(Jobs::default()),
        changed: Condvar::new(),
        done: Condvar::new(),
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

/// Schedules `drawable`'s copy-out at `copy_at`, to be shown at `slot`.
pub(super) fn schedule(drawable: Retained<Drawable>, copy_at: f64, slot: f64) {
    let plan = plan();
    let layer = drawable.ivars().key;
    let mut jobs = plan.jobs.lock();
    jobs.push(Sent(drawable), layer, copy_at, slot, clock::now());
    // Notified under the lock: a producer preempted between the two would
    // leave the presenter asleep with a job it does not know of.
    plan.changed.notify_all();
}

/// Frames that went out before one scheduled earlier.
static FIRST: Tally = Tally::new();

/// Waits until the presenter has copied out every frame scheduled on
/// `layer`, so what the calling thread gives Core Animation for it next
/// comes after them; false when they took too long and it goes first. Called
/// with no lock of Cuvee's held: a copy-out takes them.
pub(super) fn follow(layer: usize) -> bool {
    let plan = plan();
    let came = clock::now();
    let mut jobs = plan.jobs.lock();
    loop {
        match jobs.may_go(layer, came, clock::now()) {
            Go::Now => return true,
            Go::Wait(most) => plan.done.wait_for(&mut jobs, most),
            Go::First => break,
        }
    }
    drop(jobs);
    log::count(
        &FIRST,
        format_args!(
            "pacing: the frames scheduled before one were not copied out in {:.0} ms; it goes out first",
            (clock::now() - came) * 1e3
        ),
    );
    false
}

/// The latest a copy-out began after its time, and copy-outs that waited
/// for the one before.
pub(super) fn lateness() -> (f64, u64) {
    let jobs = plan().jobs.lock();
    (jobs.worst_late(), jobs.backlogged())
}

fn run() {
    let plan = plan();
    let mut period = None;
    let mut jobs = plan.jobs.lock();
    loop {
        real_time(&mut period);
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
                plan.done.notify_all();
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

//! A mutex whose holder inherits the priority of a thread waiting for it,
//! and a condition variable to wait on it.
//!
//! The presenter is a time-constraint thread that shares pacing's state
//! with D3DMetal's ordinary threads. Without inheritance (std's mutex has
//! none on macOS) a preempted holder kept the presenter waiting up to
//! 5.5 ms with every core busy.

use std::cell::UnsafeCell;
use std::ops::{Deref, DerefMut};
use std::time::Duration;

use libc::{
    PTHREAD_PRIO_INHERIT, pthread_cond_broadcast, pthread_cond_init, pthread_cond_t,
    pthread_cond_timedwait_relative_np, pthread_cond_wait, pthread_mutex_init, pthread_mutex_lock,
    pthread_mutex_t, pthread_mutex_trylock, pthread_mutex_unlock, pthread_mutexattr_destroy,
    pthread_mutexattr_init, pthread_mutexattr_t, timespec,
};

unsafe extern "C" {
    /// POSIX's; libc does not declare it for Apple's systems.
    fn pthread_mutexattr_setprotocol(
        attributes: *mut pthread_mutexattr_t,
        protocol: libc::c_int,
    ) -> libc::c_int;
}

/// A value guarded by a priority-inheriting mutex.
pub(crate) struct Lock<T> {
    /// Boxed: a pthread mutex must not move once initialised.
    raw: Box<UnsafeCell<pthread_mutex_t>>,
    value: UnsafeCell<T>,
}

// SAFETY: the value is only reached through a guard, which holds the mutex,
// so one thread at a time touches it; T itself must be sendable.
unsafe impl<T: Send> Send for Lock<T> {}
// SAFETY: as above; shared references only lead to the guard.
unsafe impl<T: Send> Sync for Lock<T> {}

impl<T> Lock<T> {
    pub(crate) fn new(value: T) -> Self {
        // SAFETY: zeroed storage is what pthread_mutex_init initialises;
        // it is not used before then.
        let raw: Box<UnsafeCell<pthread_mutex_t>> =
            Box::new(UnsafeCell::new(unsafe { std::mem::zeroed() }));
        // SAFETY: an attribute object is initialised, set to priority
        // inheritance, used once to initialise the boxed mutex, which does
        // not move afterwards, and destroyed. A failure leaves an ordinary
        // mutex (init with null attributes), which still excludes.
        unsafe {
            let mut attributes: pthread_mutexattr_t = std::mem::zeroed();
            let ready = pthread_mutexattr_init(&mut attributes) == 0
                && pthread_mutexattr_setprotocol(&mut attributes, PTHREAD_PRIO_INHERIT) == 0;
            if ready {
                pthread_mutex_init(raw.get(), &attributes);
                pthread_mutexattr_destroy(&mut attributes);
            } else {
                pthread_mutex_init(raw.get(), std::ptr::null());
            }
        }
        Self {
            raw,
            value: UnsafeCell::new(value),
        }
    }

    /// Waits for the mutex and holds it until the guard goes.
    pub(crate) fn lock(&self) -> Guard<'_, T> {
        // SAFETY: an initialised mutex, locked by this thread for the
        // guard's life and unlocked once in its drop.
        unsafe { pthread_mutex_lock(self.raw.get()) };
        Guard { lock: self }
    }

    /// Holds the mutex when no thread holds it, this one included, and
    /// never waits.
    pub(crate) fn try_lock(&self) -> Option<Guard<'_, T>> {
        // SAFETY: an initialised mutex; taken (0), this thread holds it
        // for the guard's life and unlocks it once in the guard's drop.
        let taken = unsafe { pthread_mutex_trylock(self.raw.get()) } == 0;
        // Made only when taken: a guard dropped unlocks the mutex, whoever
        // holds it.
        taken.then(|| Guard { lock: self })
    }
}

/// The mutex held, and the value it guards.
pub(crate) struct Guard<'a, T> {
    lock: &'a Lock<T>,
}

impl<T> Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: the guard holds the mutex, so no other reference to the
        // value exists.
        unsafe { &*self.lock.value.get() }
    }
}

impl<T> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: as in deref, and the guard is borrowed mutably.
        unsafe { &mut *self.lock.value.get() }
    }
}

impl<T> Drop for Guard<'_, T> {
    fn drop(&mut self) {
        // SAFETY: this thread locked the mutex when the guard was made.
        unsafe { pthread_mutex_unlock(self.lock.raw.get()) };
    }
}

/// A condition variable for one [`Lock`].
pub(crate) struct Condvar {
    raw: Box<UnsafeCell<pthread_cond_t>>,
}

// SAFETY: a pthread condition variable may be signalled and waited on from
// any thread.
unsafe impl Send for Condvar {}
// SAFETY: as above.
unsafe impl Sync for Condvar {}

impl Condvar {
    pub(crate) fn new() -> Self {
        // SAFETY: zeroed storage, initialised in place before any use, and
        // boxed so it never moves.
        let raw: Box<UnsafeCell<pthread_cond_t>> =
            Box::new(UnsafeCell::new(unsafe { std::mem::zeroed() }));
        // SAFETY: initialises the boxed condition variable with defaults.
        unsafe { pthread_cond_init(raw.get(), std::ptr::null()) };
        Self { raw }
    }

    /// Releases the guard's mutex until notified, then holds it again.
    pub(crate) fn wait<T>(&self, guard: &mut Guard<'_, T>) {
        // SAFETY: the guard holds this thread's lock on its mutex, as the
        // wait requires; it holds it again on return.
        unsafe { pthread_cond_wait(self.raw.get(), guard.lock.raw.get()) };
    }

    /// As [`wait`](Self::wait), at most `seconds`.
    pub(crate) fn wait_for<T>(&self, guard: &mut Guard<'_, T>, seconds: f64) {
        let duration = Duration::try_from_secs_f64(seconds.max(0.0)).unwrap_or(Duration::MAX);
        let timeout = timespec {
            tv_sec: duration.as_secs().try_into().unwrap_or(libc::time_t::MAX),
            tv_nsec: duration.subsec_nanos().into(),
        };
        // SAFETY: as in wait; the timeout is a valid relative time.
        unsafe {
            pthread_cond_timedwait_relative_np(self.raw.get(), guard.lock.raw.get(), &timeout)
        };
    }

    /// Wakes every waiter.
    pub(crate) fn notify_all(&self) {
        // SAFETY: an initialised condition variable.
        unsafe { pthread_cond_broadcast(self.raw.get()) };
    }
}

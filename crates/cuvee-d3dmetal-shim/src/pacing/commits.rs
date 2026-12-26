//! Metal's command buffer commits, wrapped for Reflex's GPU times: each
//! commit takes a sequence from [`Commits`] and adds a handler that writes
//! the buffer's GPU start and end into it when it completes. Both kinds of
//! queue D3DMetal commits on are wrapped: `-[MTLCommandBuffer commit]` of
//! each class this Mac's Metal makes buffers of, and Metal 4's
//! `-[MTL4CommandQueue commit:count:options:]` (and `commit:count:`, sent
//! on through it), whose GPU times come once per commit through the
//! options' feedback. Pacing's own copy-outs ([`own`]) are left out: they
//! are no frame's work. The wrappers pass every commit straight on unless
//! the game uses Reflex ([`timed`]): a handler costs Metal a few
//! microseconds a commit, which only a game asking for Reflex pays.
//!
//! A Metal 4 command buffer the frame generator encoded into ([`watch`]) is
//! also told when its commit fails on the GPU: Metal 4's buffers have no
//! completed handler, so the commit's feedback is the only place its error
//! comes. A frame that fails there is lost, and the game's next frames wait
//! behind it; the log then says why.

#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::collections::VecDeque;
use std::mem::transmute;
use std::ptr::NonNull;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, ProtocolObject, Sel};
use objc2::{msg_send, sel};
use objc2_foundation::NSError;
use objc2_metal::{
    MTL4CommitFeedback, MTL4CommitOptions, MTLCommandBuffer, MTLCommandQueue,
    MTLCreateSystemDefaultDevice, MTLDevice,
};

use cuvee_d3dmetal::pacing::gpu::{Commits, Frames, timed};
use cuvee_d3dmetal::tally::Tally;

use super::lock::Lock;
use crate::log;

/// Whether commits are timed now, and why: Reflex's low latency mode, and
/// a latency report asked for (which stays: a game that asked once asks
/// every frame).
static TIMED: AtomicBool = AtomicBool::new(false);
static LOW_LATENCY: AtomicBool = AtomicBool::new(false);
static ASKED: AtomicBool = AtomicBool::new(false);

/// The generator's buffers not yet committed, by address ([`watch`]).
fn watched() -> &'static Lock<VecDeque<usize>> {
    static WATCHED: OnceLock<Lock<VecDeque<usize>>> = OnceLock::new();
    WATCHED.get_or_init(|| Lock::new(VecDeque::with_capacity(MOST_WATCHED)))
}
/// Whether any buffer is watched: a commit checks its buffers only then.
static WATCHING: AtomicBool = AtomicBool::new(false);
/// Buffers watched at most. D3DMetal keeps at most three frames in flight,
/// each with one interpolator buffer; a buffer D3DMetal never commits
/// leaves the list as later ones come.
const MOST_WATCHED: usize = 8;
static FAILED: Tally = Tally::new();

/// The frame generator encoded into `buffer`, one of D3DMetal's Metal 4
/// command buffers: its commit says if it fails on the GPU.
pub(super) fn watch(buffer: *const AnyObject) {
    let mut watched = watched().lock();
    if watched.contains(&(buffer as usize)) {
        return;
    }
    if watched.len() == MOST_WATCHED {
        watched.pop_front();
    }
    watched.push_back(buffer as usize);
    WATCHING.store(true, Ordering::Release);
}

/// Whether a commit of `buffers` holds a watched one; those are watched no
/// more.
fn committed_watched(buffers: &[*const AnyObject]) -> bool {
    if !WATCHING.load(Ordering::Acquire) {
        return false;
    }
    let mut watched = watched().lock();
    let before = watched.len();
    watched.retain(|w| !buffers.iter().any(|b| *b as usize == *w));
    WATCHING.store(!watched.is_empty(), Ordering::Release);
    watched.len() != before
}

/// Whether a commit gets a feedback handler: for its GPU times when the
/// game uses Reflex (`timed`), and for its error when it holds a buffer the
/// generator encoded into (`ours`), with Reflex or without.
fn needs_feedback(timed: bool, ours: bool) -> bool {
    timed || ours
}

/// What to say of a commit's `error`, from its feedback, when it failed.
fn failure(error: Option<Retained<NSError>>) -> Option<String> {
    error.map(|error| {
        format!(
            "pacing: a frame with generated frames failed on the GPU: {} {} ({})",
            error.domain(),
            error.code(),
            error.localizedDescription()
        )
    })
}

/// The ring every wrapped commit takes a sequence from.
static COMMITS: Commits = Commits::new();

/// Command buffer classes whose `commit` is wrapped at most: Metal makes
/// buffers of one or two (with retained references and without).
const CLASSES: usize = 2;

/// The original `commit` of each wrapped class, by the wrapper's index.
static CLASSIC: [OnceLock<Imp>; CLASSES] = [OnceLock::new(), OnceLock::new()];
/// The original `commit:count:options:` of Metal 4's queue class.
static FOUR: OnceLock<Imp> = OnceLock::new();

thread_local! {
    /// Set while pacing commits its own work on this thread.
    static OWN: Cell<bool> = const { Cell::new(false) };
}

type Commit = unsafe extern "C-unwind" fn(&AnyObject, Sel);
type CommitFour =
    unsafe extern "C-unwind" fn(&AnyObject, Sel, *const *const AnyObject, usize, *mut AnyObject);
type CommitFourPlain = unsafe extern "C-unwind" fn(&AnyObject, Sel, *const *const AnyObject, usize);

/// The real frames' buffers, read when the game asks for its report.
fn frames() -> &'static Lock<Frames> {
    static FRAMES: OnceLock<Lock<Frames>> = OnceLock::new();
    FRAMES.get_or_init(|| Lock::new(Frames::default()))
}

/// The game set Reflex's low latency mode on or off.
pub(super) fn low_latency(on: bool) {
    LOW_LATENCY.store(on, Ordering::Relaxed);
    retime();
}

/// The game asked for its latency report.
pub(super) fn asked() {
    if !ASKED.swap(true, Ordering::Relaxed) {
        retime();
    }
}

/// Times commits from now on, or stops, as [`timed`] says; a switch
/// leaves the frame in progress without GPU times.
fn retime() {
    let frames = frames();
    // Under the frames' lock, so a switch and a real present do not cross.
    let mut frames = frames.lock();
    let on = timed(
        LOW_LATENCY.load(Ordering::Relaxed),
        ASKED.load(Ordering::Relaxed),
    );
    if TIMED.swap(on, Ordering::Relaxed) != on {
        frames.switched();
    }
}

/// Whether this commit is timed: Reflex in use, and not pacing's own.
fn timing() -> bool {
    TIMED.load(Ordering::Relaxed) && !OWN.with(Cell::get)
}

/// Runs `commit`, pacing's own work, with its commits left out.
pub(super) fn own<R>(commit: impl FnOnce() -> R) -> R {
    let _back = Restore(OWN.with(|own| own.replace(true)));
    commit()
}

/// Puts [`OWN`] back as it was when dropped, so it holds after an inner
/// `own` and after `commit` unwinds (in tests: the library itself aborts).
struct Restore(bool);

impl Drop for Restore {
    fn drop(&mut self) {
        OWN.with(|own| own.set(self.0));
    }
}

/// Real frame `frame` was presented: the buffers committed since the last
/// real present are its own.
pub(super) fn presented(frame: u64) {
    frames().lock().presented(frame, COMMITS.next());
}

/// The real frames' GPU work, every finished frame's read, for `read`.
pub(super) fn with_gpu<R>(read: impl FnOnce(&Frames) -> R) -> R {
    let mut frames = frames().lock();
    frames.finish(&COMMITS);
    read(&frames)
}

/// Set once the commits are wrapped.
static WRAPPED: OnceLock<()> = OnceLock::new();

/// Metal devices made to find the classes to wrap: one at most.
static DEVICES_MADE: AtomicUsize = AtomicUsize::new(0);

/// Wraps the commits the first time it is called, and says what was
/// wrapped. Called at pacing's first `nextDrawable` and at the generator's
/// first encode ([`watch`]), before any of Cuvee's locks is taken there
/// (pacing's, the generator's), so no completion handler or wrapped commit
/// can be waiting on one of them meanwhile. Never in the library's constructor: making a
/// Metal device loads Metal's GPU plugin under NSBundle's lock, while dyld
/// runs a constructor under its own lock, and another thread making a device
/// takes the two the other way round, so the start would hang.
pub(super) fn ready() {
    WRAPPED.get_or_init(|| log::say(format_args!("pacing: {}", install())));
}

/// Whether a watched buffer is still waiting for its commit.
#[cfg(test)]
pub(super) fn watching() -> bool {
    WATCHING.load(Ordering::Acquire)
}

/// How many Metal devices [`install`] has made.
#[cfg(test)]
pub(super) fn devices_made() -> usize {
    DEVICES_MADE.load(Ordering::Relaxed)
}

/// Wraps the commits; says what was wrapped.
fn install() -> String {
    DEVICES_MADE.fetch_add(1, Ordering::Relaxed);
    let Some(device) = MTLCreateSystemDefaultDevice() else {
        return "no Metal device, so no GPU times".to_owned();
    };
    let mut wrapped = Vec::new();
    if let Some(queue) = device.newCommandQueue() {
        let buffers = [
            queue.commandBuffer(),
            queue.commandBufferWithUnretainedReferences(),
        ];
        for buffer in buffers.into_iter().flatten() {
            let class = AsRef::<AnyObject>::as_ref(&*buffer).class();
            if wrapped.len() < CLASSES
                && !wrapped.contains(&class.name())
                && wrap_classic(class, wrapped.len())
            {
                wrapped.push(class.name());
            }
        }
    }
    let four = device.newMTL4CommandQueue().and_then(|queue| {
        let class = AsRef::<AnyObject>::as_ref(&*queue).class();
        wrap_four(class).then(|| class.name())
    });
    let classic: Vec<_> = wrapped.iter().map(|name| name.to_string_lossy()).collect();
    format!(
        "GPU times from commits of {}; Metal 4 queue {}",
        if classic.is_empty() {
            "no buffer class".to_owned()
        } else {
            classic.join(", ")
        },
        four.map_or_else(|| "none".into(), |name| name.to_string_lossy())
    )
}

/// Wraps `class`'s `commit` with wrapper `index`.
fn wrap_classic(class: &AnyClass, index: usize) -> bool {
    let wrapper: Commit = match index {
        0 => commit::<0>,
        _ => commit::<1>,
    };
    let (Some(method), Some(slot)) = (class.instance_method(sel!(commit)), CLASSIC.get(index))
    else {
        return false;
    };
    // The wrapper calls the original it finds in its slot: stored first,
    // so a commit racing the swap finds it.
    let _ = slot.set(method.implementation());
    // SAFETY: `commit` takes the buffer and the selector and returns
    // nothing, as the wrapper does.
    unsafe { method.set_implementation(transmute::<Commit, Imp>(wrapper)) };
    true
}

/// Wraps Metal 4's `commit:count:options:` and `commit:count:` of `class`.
fn wrap_four(class: &AnyClass) -> bool {
    let Some(method) = class.instance_method(sel!(commit:count:options:)) else {
        return false;
    };
    let _ = FOUR.set(method.implementation());
    // SAFETY: the method takes the queue, the selector, a C array of
    // buffers, its count and the options (or nil), as the wrapper does.
    unsafe { method.set_implementation(transmute::<CommitFour, Imp>(commit_four)) };
    if let Some(plain) = class.instance_method(sel!(commit:count:)) {
        // SAFETY: as above, without the options; the wrapper sends it on
        // through `commit:count:options:`.
        unsafe { plain.set_implementation(transmute::<CommitFourPlain, Imp>(commit_four_plain)) };
    }
    true
}

/// The wrapped `-[MTLCommandBuffer commit]` of class `K`.
unsafe extern "C-unwind" fn commit<const K: usize>(buffer: &AnyObject, selector: Sel) {
    let Some(original) = CLASSIC.get(K).and_then(OnceLock::get) else {
        return;
    };
    if timing() {
        let sequence = COMMITS.take();
        let done = RcBlock::new(move |done: NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
            // SAFETY: Metal passes the command buffer that completed, whose
            // GPU times are CFTimeIntervals on the Mac's clock.
            let (start, end): (f64, f64) = unsafe {
                (
                    msg_send![done.as_ref(), GPUStartTime],
                    msg_send![done.as_ref(), GPUEndTime],
                )
            };
            COMMITS.completed(sequence, start, end);
        });
        // SAFETY: `buffer` is a command buffer (its class's `commit` was
        // wrapped) not yet committed; the handler takes the completed
        // buffer, and the method copies the block.
        unsafe {
            let _: () = msg_send![buffer, addCompletedHandler: RcBlock::as_ptr(&done)];
        }
    }
    // SAFETY: the original implementation of this class's `commit`, of
    // this type (see `wrap_classic`), called as it was.
    unsafe { transmute::<Imp, Commit>(*original)(buffer, selector) }
}

/// The wrapped `-[MTL4CommandQueue commit:count:options:]`.
unsafe extern "C-unwind" fn commit_four(
    queue: &AnyObject,
    selector: Sel,
    buffers: *const *const AnyObject,
    count: usize,
    options: *mut AnyObject,
) {
    let Some(original) = FOUR.get() else {
        return;
    };
    let call = |options: *mut AnyObject| {
        // SAFETY: the original implementation, of this type (see
        // `wrap_four`), called with the caller's arguments.
        unsafe { transmute::<Imp, CommitFour>(*original)(queue, selector, buffers, count, options) }
    };
    if !buffers.is_null() {
        // SAFETY: Metal's method takes `count` buffers at `buffers`.
        super::handover::committed(unsafe { std::slice::from_raw_parts(buffers, count) });
    }
    let ours = !buffers.is_null()
        && committed_watched(
            // SAFETY: Metal's method takes `count` buffers at `buffers`.
            unsafe { std::slice::from_raw_parts(buffers, count) },
        );
    let timed = timing();
    if !needs_feedback(timed, ours) {
        return call(options);
    }
    let sequence = timed.then(|| COMMITS.take());
    let done = RcBlock::new(
        move |feedback: NonNull<ProtocolObject<dyn MTL4CommitFeedback>>| {
            // SAFETY: Metal passes the commit's feedback, alive for the call.
            let feedback = unsafe { feedback.as_ref() };
            if ours && let Some(line) = failure(feedback.error()) {
                log::count(&FAILED, format_args!("{line}"));
            }
            if let Some(sequence) = sequence {
                // SAFETY: the feedback's GPU times are CFTimeIntervals on the
                // Mac's clock.
                let (start, end): (f64, f64) = unsafe {
                    (
                        msg_send![feedback, GPUStartTime],
                        msg_send![feedback, GPUEndTime],
                    )
                };
                COMMITS.completed(sequence, start, end);
            }
        },
    );
    // The caller's options, or Cuvee's own for a commit without them. Metal
    // takes an options' handlers at each commit, so one added to options a
    // caller reuses fires for this commit only.
    let made: Option<Retained<MTL4CommitOptions>> = options.is_null().then(MTL4CommitOptions::new);
    let options = made
        .as_ref()
        .map_or(options, |made| Retained::as_ptr(made).cast_mut().cast());
    // SAFETY: `options` is an MTL4CommitOptions (the caller's, as the
    // method takes, or Cuvee's), alive for the call; the method copies the
    // block, which takes the commit's feedback.
    unsafe {
        let _: () = msg_send![&*options, addFeedbackHandler: RcBlock::as_ptr(&done)];
    }
    call(options);
}

/// The wrapped `-[MTL4CommandQueue commit:count:]`: a commit without
/// options, sent on as one with Cuvee's.
unsafe extern "C-unwind" fn commit_four_plain(
    queue: &AnyObject,
    _selector: Sel,
    buffers: *const *const AnyObject,
    count: usize,
) {
    // SAFETY: the arguments are the caller's, as `commit_four` takes them.
    unsafe {
        commit_four(
            queue,
            sel!(commit:count:options:),
            buffers,
            count,
            std::ptr::null_mut(),
        );
    }
}

//! Frame pacing in front of Core Animation, with frame generation on.
//!
//! D3DMetal gets a slot of Cuvee's own ring from the layer's
//! `nextDrawable` ([`hook`], [`drawable`]); what becomes of each frame it
//! presents is `cuvee_d3dmetal::pacing`'s decision, carried out here: a
//! copy into a real drawable by the presenter thread at the time decided, or
//! at once, behind those the presenter still has ([`copy`], [`thread`]). The
//! game is held in Reflex's `Sleep` before each frame ([`reflex`]), and in
//! `nextDrawable` while the pacer says so: a game that never calls `Sleep`
//! is held there alone.
//!
//! The NGX layer tells pacing of each batch frame generation starts, from
//! the game's thread inside NGX's evaluate and release, so those calls
//! never wait: a push into [`Handoff`], which the thread that holds
//! pacing's state takes from.
//! Which frame of its batch each present shows is told by D3DMetal's
//! copies out of the interpolator's outputs ([`handover`]).
//!
//! A batch the drain refills ([`cuvee_d3dmetal::pacing::drain`]) has one
//! frame D3DMetal never presents: at its first encode a ring slot is kept
//! for it ([`asked`]), the generator copies the extra phase into it with
//! the batch's last index, D3DMetal's queue signals it with the next
//! drawable it signals, and it is presented right after D3DMetal's last
//! generated frame of that batch, as that frame's own present would be. When
//! the batch ends without that, the extra frame is let go ([`left_extra`]).
//!
//! The batches, what the drain asks of them and the extra frame are the
//! layer's D3DMetal last took a drawable of
//! ([`cuvee_d3dmetal::pacing::layers`]): a game's first layer is replaced
//! as it starts, and a layer drawn on no longer takes no part. A layer the
//! game lets go is let go here too, with its ring.
//!
//! Core Animation calls a frame's presented handler holding a lock of the
//! layer's, so the handler never waits for pacing's state: it leaves its
//! frame for the thread that holds the state, which takes it in as it lets
//! go ([`settle`]).

mod clock;
mod commits;
mod copy;
mod drawable;
mod events;
mod handover;
mod hook;
mod lock;
mod reflex;
mod screen;
mod thread;

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use cuvee_cpu::settings::OWN_FRAMES;
use cuvee_d3dmetal::pacing::decide::{Mode, Said};
use cuvee_d3dmetal::pacing::drain::{Ask, DRAIN_ENV, Depth, SPACING_ENV, Spacing};
use cuvee_d3dmetal::pacing::handoff::{Batch, Handoff};
use cuvee_d3dmetal::pacing::layers::{Drawn, Turn};
use cuvee_d3dmetal::pacing::meter::{self, Decision, Lost};
use cuvee_d3dmetal::pacing::presenter::{self, RING_WAKE_EARLY, SHORT_SLEEP, Wake};
use cuvee_d3dmetal::pacing::reflex::{Numbers, Seen};
use cuvee_d3dmetal::pacing::ring::{Need, Refused, Ring, Use, Why};
use cuvee_d3dmetal::pacing::{Fate, Pacer};
use cuvee_d3dmetal::tally::Tally;
use objc2::rc::{Retained, Weak};
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, Message};
use objc2_metal::{
    MTLCommandQueue, MTLDevice, MTLResidencySet, MTLResidencySetDescriptor, MTLSharedEvent,
    MTLTexture, MTLTextureUsage,
};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};

use crate::log;
use drawable::{Drawable, Frame};
use lock::{Condvar, Guard, Lock};

/// The batches between the game's thread and the presenter's.
static BATCHES: Handoff = Handoff::new();

/// Whether pacing runs: the frame generator is on and `nextDrawable` is
/// replaced.
static ON: AtomicBool = AtomicBool::new(false);

/// Whether a round's drains are spaced by a batch ([`Spacing::Spaced`]),
/// as the environment says at start.
static SPACED: AtomicBool = AtomicBool::new(false);

/// Whether the drain goes to Core Animation's own refresh, no spare kept
/// ([`Depth::Full`]), as the environment says at start.
static FULL: AtomicBool = AtomicBool::new(false);

/// What a layer's pacer asks of the next batch ([`ask_code`]): set where
/// frames are seen shown and presented, taken at the next batch's first
/// encode.
static ASK: AtomicU8 = AtomicU8::new(0);

/// An [`Ask`] as [`ASK`] holds it.
fn ask_code(ask: Ask) -> u8 {
    match ask {
        Ask::Nothing => 0,
        Ask::Drain => 1,
        Ask::Refill => 2,
    }
}

fn ask_of(code: u8) -> Ask {
    match code {
        1 => Ask::Drain,
        2 => Ask::Refill,
        _ => Ask::Nothing,
    }
}

/// Sets [`ASK`] as a pacer's drain says, when it says anything.
fn ask(signal: Option<Ask>) {
    if let Some(ask) = signal {
        ASK.store(ask_code(ask), Ordering::Relaxed);
    }
}

/// A refilled batch's extra frame: its batch, by its number, its ring slot,
/// the residency the generator's copy into it needs on D3DMetal's command
/// buffer, and how far it has come.
struct Extra {
    batch: u64,
    drawable: Option<Retained<Drawable>>,
    residency: Retained<ProtocolObject<dyn MTLResidencySet>>,
    copied: bool,
    signaled: bool,
}

// SAFETY: Metal's residency sets and textures may be used from any thread,
// and the drawable's frame is atomic where threads share it; the extra is
// reached only under its lock.
unsafe impl Send for Extra {}

/// The extra frame of the batch being refilled, kept after it is presented
/// until the next refill, so its residency set outlives the GPU's copy.
static EXTRA: Mutex<Option<Extra>> = Mutex::new(None);

/// How much later than the worst so far a real frame's delay must be to be
/// said again, in seconds: a new worst by a millisecond is news, a few
/// microseconds is not.
const WORSE_BY: f64 = 0.001;
/// Seconds between two lines of the drain's state in the events: one a
/// second reads its rounds and floor without a line per frame.
const DRAIN_SAID_EVERY: f64 = 1.0;

/// One layer's ring and pacing.
struct Layer {
    /// The layer, by address.
    key: usize,
    /// The layer itself, for a frame pacing makes of its own. Held
    /// weakly: the game owns the layer, and one it lets go is forgotten
    /// with its ring ([`take`]). A frame holds its layer while it lives.
    object: Weak<CAMetalLayer>,
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    /// Cuvee's own queue for the layer's copy-outs.
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    /// A real drawable's texture usage, so D3DMetal gets the same contract.
    usage: MTLTextureUsage,
    ring: Ring,
    slots: Vec<copy::Slot>,
    /// Its frames in their order, held by each of them too.
    sequence: Arc<copy::Sequence>,
    pacer: Pacer,
    /// The longest a real frame took from its content time to the display.
    worst_real: f64,
    /// When the drain's state was last written to the events.
    drain_said: f64,
    /// A shape no ring could be made for (Metal gave no texture): its
    /// frames are shown as they come until the layer changes.
    failed: Option<cuvee_d3dmetal::pacing::ring::Shape>,
    /// What the trace last said of this layer's pacing, so a change is
    /// said once.
    said: Option<Said>,
    /// The copy-outs' lead last said, so a change is said once.
    told_ahead: Option<f64>,
}

/// Core Animation's own drawable is handed out at `now`, after `waited`,
/// in place of a ring slot: its frame takes its place in the batch.
fn own_drawable(l: &mut Layer, now: f64, waited: f64) {
    events::own_drawable(now, waited);
    l.pacer.skip();
}

/// Core Animation's own drawable of the layer `key` goes out before frames
/// scheduled earlier: each of them, copied out after it, is out of order.
fn bypassed(key: usize) {
    if let Some(l) = shared().state().layer(key) {
        l.sequence.order.bypassed();
    }
}

struct State {
    layers: Vec<Layer>,
    /// The layer frame generation's frames come out on.
    drawn: Drawn,
    mode: Mode,
    /// The game's frame cap through Reflex, for layers made later too.
    target: Option<f64>,
    /// Emptied storage for [`Shared::late`], so taking the frames shown
    /// allocates nothing.
    spare: Vec<Shown>,
}

/// A frame Core Animation showed, as its presented handler tells it:
/// layer `key`'s, at `at` (0 when it never was), for the refresh at `slot`
/// when it was scheduled, its real content of time `content` when it was a
/// real one, its copy-out ended on the GPU at `ready` (0 when that was not
/// told by then).
#[derive(Clone, Copy)]
struct Shown {
    key: usize,
    at: f64,
    slot: Option<f64>,
    content: Option<f64>,
    ready: f64,
}

/// What a frame shown gives to say, once the state is let go.
struct Noted {
    /// How far from its refresh it was shown, when out of its place.
    off: Option<f64>,
    /// The worst delay of a real frame so far, when this one's is.
    worst: Option<f64>,
    /// The refresh frames are paced by from here on, when it is another.
    paced_by: Option<String>,
}

impl Noted {
    fn say(&self) {
        if let Some(paced_by) = &self.paced_by {
            log::say(format_args!("{paced_by}"));
        }
        if let Some(off) = self.off {
            log::count(
                &OFF,
                format_args!(
                    "pacing: a frame was shown {:+.2} ms from its refresh",
                    off * 1e3
                ),
            );
        }
        if let Some(worst) = self.worst {
            let (late, backlogged) = thread::lateness();
            log::say(format_args!(
                "pacing: worst real frame delay so far {:.1} ms, content to display \
                 (copy-outs at most {:.2} ms late, {backlogged} behind another)",
                worst * 1e3,
                late * 1e3
            ));
        }
    }
}

/// The state held. Let go, the frames shown meanwhile are taken in
/// ([`settle`]): the guard goes first, then `after`.
struct Held<'a> {
    guard: Guard<'a, State>,
    #[allow(dead_code, reason = "held for its drop alone")]
    after: Settles<'a>,
}

impl std::ops::Deref for Held<'_> {
    type Target = State;
    fn deref(&self) -> &State {
        &self.guard
    }
}

impl std::ops::DerefMut for Held<'_> {
    fn deref_mut(&mut self) -> &mut State {
        &mut self.guard
    }
}

/// Takes in the frames shown, when dropped.
struct Settles<'a>(&'a Shared);

impl Drop for Settles<'_> {
    fn drop(&mut self) {
        settle(self.0);
    }
}

/// The state, held by one thread at a time.
struct Shared {
    /// Reached through [`Shared::state`], and by [`settle`].
    locked: Lock<State>,
    /// The frames shown that the state has not taken in yet, oldest first.
    /// Held only to put one in or to take them all: never across a call.
    late: Lock<Vec<Shown>>,
    /// Whether `late` holds any, changed with `late` held.
    late_any: AtomicBool,
    /// Notified when a slot is freed, for a `nextDrawable` waiting for one.
    freed: Condvar,
}

// SAFETY: Metal's devices, queues and textures and Core Animation's layers
// may be used from any thread; the state is reached only under its lock.
unsafe impl Send for State {}

fn shared() -> &'static Shared {
    static SHARED: OnceLock<Shared> = OnceLock::new();
    SHARED.get_or_init(|| Shared {
        locked: Lock::new(State {
            layers: Vec::new(),
            drawn: Drawn::default(),
            mode: Mode::default(),
            target: None,
            spare: Vec::new(),
        }),
        late: Lock::new(Vec::new()),
        late_any: AtomicBool::new(false),
        freed: Condvar::new(),
    })
}

impl Shared {
    /// Waits for the state and holds it.
    fn state(&self) -> Held<'_> {
        Held {
            guard: self.locked.lock(),
            after: Settles(self),
        }
    }
}

/// Gives the state the frames shown since it last took them, unless a
/// thread holds it: that thread does this as it lets go.
///
/// Core Animation calls a presented handler holding a lock of the layer's,
/// and a thread holding the state waits for that lock when it sets the
/// layer up again (after a resize, in `nextDrawable`). A handler that
/// waited for the state would stop both threads for good, so it never
/// does: it leaves its frame in [`Shared::late`] and comes here.
fn settle(shared: &Shared) {
    while shared.late_any.load(Ordering::Acquire) {
        let Some(mut state) = shared.locked.try_lock() else {
            return;
        };
        let mut shown = std::mem::take(&mut state.spare);
        {
            let mut late = shared.late.lock();
            std::mem::swap(&mut *late, &mut shown);
            shared.late_any.store(false, Ordering::Release);
        }
        let mut noted = Vec::new();
        for frame in shown.drain(..) {
            noted.extend(state.shown(frame));
        }
        state.spare = shown;
        drop(state);
        for noted in noted {
            noted.say();
        }
    }
}

impl State {
    fn layer(&mut self, key: usize) -> Option<&mut Layer> {
        self.layers.iter_mut().find(|l| l.key == key)
    }

    /// D3DMetal takes a drawable of layer `key`. When that is another
    /// layer than the last, frame generation ended for the layer left, and
    /// what its pacer asked of the next batch is asked no longer.
    fn draw(&mut self, key: usize) {
        let Turn::Moved { left } = self.drawn.draw(key) else {
            return;
        };
        ASK.store(ask_code(Ask::Nothing), Ordering::Relaxed);
        if let Some(left) = left.and_then(|left| self.layer(left)) {
            left.pacer.ended();
            log::count(
                &MOVED,
                format_args!(
                    "pacing: D3DMetal draws on another layer; frame generation starts over there"
                ),
            );
        }
    }

    /// Takes what the game's thread handed over: its markers into every
    /// layer's pacer, its batches into the pacer of the layer drawn on. A
    /// gap (refused pushes) makes the batch unknown until the next one.
    fn drain(&mut self) {
        if BATCHES.refused() > 0 {
            for layer in &mut self.layers {
                layer.pacer.ended();
            }
        }
        let told = reflex::take();
        if let Some(cap) = told.cap {
            self.target = cap;
        }
        for layer in &mut self.layers {
            layer.pacer.set_target(self.target);
        }
        for &(frame, t) in &told.contents {
            for layer in &mut self.layers {
                layer.pacer.content(frame, t);
            }
        }
        for &(number, frame) in &told.starts {
            for layer in &mut self.layers {
                layer.pacer.start(number, frame);
            }
        }
        let drawn = self.drawn;
        let mut layer = self.layers.iter_mut().find(|l| drawn.is(l.key));
        while let Some(batch) = BATCHES.take() {
            // Before any layer is drawn on there is no frame to pace.
            let Some(layer) = layer.as_deref_mut() else {
                continue;
            };
            match batch {
                Batch::Begins {
                    number,
                    start,
                    generated,
                    ready,
                } => layer.pacer.batch(number, start, generated, ready),
                Batch::Encoded => layer.pacer.encoded(),
                Batch::Drained => {
                    let _ = layer.pacer.asked(Ask::Drain);
                }
                Batch::Refilled => {
                    let _ = layer.pacer.asked(Ask::Refill);
                }
                Batch::CalledOff => layer.pacer.called_off(),
                Batch::Ended => layer.pacer.ended(),
            }
        }
    }
}

/// How often frame generation moved to another layer, told now and then:
/// once as a game starts is its window's layer replaced; over and over is
/// a game drawing on two layers in turn, which is not paced.
static MOVED: Tally = Tally::new();

/// The batches' numbers. Reached by [`batch`] alone, on D3DMetal's encode
/// thread.
fn numbers() -> &'static Lock<Numbers> {
    static NUMBERS: OnceLock<Lock<Numbers>> = OnceLock::new();
    NUMBERS.get_or_init(|| Lock::new(Numbers::new()))
}

/// A batch begins, with `generated` frames before its real frame; its
/// evaluation saw the `PRESENT_START`s `seen`. Called at its first
/// interpolator encode, on D3DMetal's thread, ahead of this batch's
/// presents (the batch before's real frame may still come).
pub(crate) fn batch(seen: Seen, generated: u32) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    let ready = clock::now();
    let number = handover::begun();
    let start = numbers().lock().next(seen).unwrap_or(0);
    let frame = reflex::frame_of(start).unwrap_or(0);
    events::batch(ready, number, frame, generated, start, seen);
    BATCHES.push(Batch::Begins {
        number,
        start,
        generated,
        ready,
    });
}

/// A generated frame of the newest batch, its `index` from 1, was encoded
/// into `buffer` to be made into the texture `output`: called at each
/// interpolator encode of a batch, after [`batch`] at its first, on
/// D3DMetal's thread. A copy out of `output` then hands the frame over to
/// be presented ([`handover`]).
pub(crate) fn made(
    buffer: &ProtocolObject<dyn objc2_metal::MTL4CommandBuffer>,
    output: &ProtocolObject<dyn objc2_metal::MTLTexture>,
    index: u32,
) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    handover::made(
        std::ptr::from_ref(buffer).cast(),
        std::ptr::from_ref(output).cast(),
        index,
    );
}

/// Has D3DMetal's texture copies watched for the frames they hand over,
/// from `encoder`, a compute encoder of one of its Metal 4 command
/// buffers. Called with no lock of Cuvee's held.
pub(crate) fn watch_copies(encoder: &ProtocolObject<dyn objc2_metal::MTL4ComputeCommandEncoder>) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    handover::watch(AsRef::<objc2::runtime::AnyObject>::as_ref(encoder).class());
}

/// What an evaluation on this thread sees of the game's `PRESENT_START`s:
/// none before the first, or while pacing does not read its markers.
pub(crate) fn seen() -> Seen {
    reflex::seen()
}

/// Records a `PRESENT_START` of frame `frame`, as the game's marker does.
#[cfg(test)]
#[allow(
    dead_code,
    reason = "for tests/pacing.rs, which builds pacing on its own; the library's tests do not call it"
)]
pub(crate) fn record_start(frame: u64) {
    reflex::record_start(frame);
}

/// What to do with the batch just begun, of `generated` frames before its
/// real frame: drained (its generated frames retimed and its last not
/// shown), refilled (retimed for one more, which pacing presents), or
/// neither. Called at its first encode, on D3DMetal's thread, for a batch
/// Cuvee's generator makes; a drain or refill once for each time a pacer
/// asked. A batch too short to drain is told to the pacer as drained, and
/// the meter refuses it, so the pacer asks the next; the generator makes
/// it as it comes. A refill needs a ring slot free for its extra frame;
/// without one, the pacer asks again.
pub(crate) fn asked(generated: u32) -> Ask {
    if !ON.load(Ordering::Relaxed) {
        return Ask::Nothing;
    }
    match ask_of(ASK.swap(0, Ordering::Relaxed)) {
        Ask::Drain if !meter::drainable(generated) => {
            BATCHES.push(Batch::Drained);
            Ask::Nothing
        }
        Ask::Drain if BATCHES.push(Batch::Drained) => Ask::Drain,
        Ask::Refill if keep_extra() => {
            if BATCHES.push(Batch::Refilled) {
                return Ask::Refill;
            }
            drop_extra();
            Ask::Nothing
        }
        Ask::Refill => {
            // Taken and called off: the pacer asks the next batch.
            BATCHES.push(Batch::Refilled);
            BATCHES.push(Batch::CalledOff);
            Ask::Nothing
        }
        _ => Ask::Nothing,
    }
}

/// The batch being encoded was to be drained or refilled, but MetalFX
/// makes one of its frames, or its extra frame could not be made: it is
/// shown as it comes. On D3DMetal's thread.
pub(crate) fn called_off() {
    if ON.load(Ordering::Relaxed) {
        BATCHES.push(Batch::CalledOff);
        drop_extra();
    }
}

/// Keeps a ring slot of the layer drawn on, when it is paced, for a
/// refilled batch's extra frame: a free one whose last copy-out the GPU has finished, as
/// D3DMetal's own frame would wait for. A slot kept and then not used is
/// given back, never freed: nothing was committed for it, so freeing it
/// would hand its next use a value nothing signals. Each frame not kept
/// is said, not tallied, so a trace can be matched against every one.
fn keep_extra() -> bool {
    keep_extra_of(|l| l.pacer.holds())
}

/// Keeps a slot for the extra frame on the layer drawn on, when `paced`
/// says it is paced: the batch's other frames are presented there, and the
/// extra frame goes between them.
fn keep_extra_of(paced: impl Fn(&Layer) -> bool) -> bool {
    let mut state = shared().state();
    state.drain();
    let drawn = state.drawn;
    let Some(l) = state
        .layers
        .iter_mut()
        .find(|l| drawn.is(l.key) && paced(l))
    else {
        return false;
    };
    // Let go between its last drawable and this encode: nothing to refill.
    let Some(object) = l.object.load() else {
        return false;
    };
    let slots = &l.slots;
    let ready = |used: Use| {
        slots
            .get(used.slot)
            .is_some_and(|slot| slot.event.signaledValue() >= used.render_after())
    };
    let Some(used) = l.ring.take_where(ready) else {
        let why = if l.ring.in_use() < l.ring.len() {
            "ready"
        } else {
            "free"
        };
        log::say(format_args!(
            "pacing: no slot {why} for a refill's extra frame; the next batch is asked"
        ));
        return false;
    };
    // The state lock is held from the take to each give-back below.
    let residency = match l
        .device
        .newResidencySetWithDescriptor_error(&MTLResidencySetDescriptor::new())
    {
        Ok(residency) => residency,
        Err(error) => {
            l.ring.give_back(used);
            log::say(format_args!(
                "pacing: no residency set for a refill's extra frame ({}); the next batch is asked",
                error.localizedDescription()
            ));
            return false;
        }
    };
    let shape = copy::shape_of(&object);
    let Some(drawable) = slot_drawable(l, &object, used, shape) else {
        l.ring.give_back(used);
        log::say(format_args!(
            "pacing: ring slot {} has no texture for a refill's extra frame; the next batch is asked",
            used.slot
        ));
        return false;
    };
    residency.addAllocation(ProtocolObject::from_ref(&*drawable.ivars().texture));
    residency.commit();
    residency.requestResidency();
    drop(state);
    let old = EXTRA.lock().ok().and_then(|mut extra| {
        extra.replace(Extra {
            batch: handover::newest(),
            drawable: Some(drawable),
            residency,
            copied: false,
            signaled: false,
        })
    });
    // Dropped outside the locks: an unpresented frame frees its slot.
    drop(old);
    true
}

/// Lets the extra frame kept for the batch being encoded go, unshown.
fn drop_extra() {
    // Dropped outside the lock: an unpresented frame frees its slot.
    let extra = EXTRA
        .lock()
        .ok()
        .and_then(|mut extra| extra.as_mut()?.drawable.take());
    drop(extra);
}

/// The kept extra frame, when its batch is over by `meter`, the one of the
/// layer drawn on: it was not shown and will not be. To be dropped with no
/// lock held, which frees its slot. One being copied into right now is left
/// for the next present.
fn left_extra(meter: &meter::Meter) -> Option<Retained<Drawable>> {
    let mut extra = EXTRA.try_lock().ok()?;
    let over = extra.as_mut().filter(|e| !meter.to_come(e.batch))?;
    over.drawable.take()
}

/// Runs `copy` with the kept extra frame's texture and residency set, on
/// D3DMetal's thread at the batch's last index; once it succeeds, the
/// frame is one more of the batch's. None without an extra frame.
pub(crate) fn copy_extra<E>(
    copy: impl FnOnce(
        &ProtocolObject<dyn MTLTexture>,
        &ProtocolObject<dyn MTLResidencySet>,
    ) -> Result<(), E>,
) -> Option<Result<(), E>> {
    let mut extra = EXTRA.lock().ok()?;
    let extra = extra.as_mut().filter(|e| !e.copied)?;
    let drawable = extra.drawable.as_ref()?;
    let done = copy(&drawable.ivars().texture, &extra.residency);
    if done.is_ok() {
        extra.copied = true;
        BATCHES.push(Batch::Encoded);
    }
    Some(done)
}

/// Whether the batch being refilled has its extra frame copied.
pub(crate) fn extra_copied() -> bool {
    EXTRA.lock().is_ok_and(|extra| {
        extra
            .as_ref()
            .is_some_and(|e| e.copied && e.drawable.is_some())
    })
}

/// D3DMetal's queue signals a drawable: the copied extra frame is rendered
/// once the queue reaches the same point, its copy being committed before.
fn signal_extra(queue: &objc2::runtime::AnyObject) {
    let Ok(mut extra) = EXTRA.lock() else {
        return;
    };
    let Some(extra) = extra.as_mut().filter(|e| e.copied && !e.signaled) else {
        return;
    };
    let Some(drawable) = &extra.drawable else {
        return;
    };
    let frame = drawable.ivars();
    // SAFETY: the caller checked the queue answers signalEvent:value:,
    // which takes an MTLEvent and a value.
    let () = unsafe {
        objc2::msg_send![queue, signalEvent: &*frame.event, value: frame.used.rendered()]
    };
    frame.signaled.store(true, Ordering::Release);
    extra.signaled = true;
}

/// The extra frame to present after D3DMetal's last generated frame of
/// batch `batch`, a refilled one, once copied.
fn take_extra(batch: u64) -> Option<Retained<Drawable>> {
    let mut extra = EXTRA.lock().ok()?;
    let extra = extra.as_mut().filter(|e| e.copied && e.batch == batch)?;
    extra.drawable.take()
}

/// The frame generator encoded into `buffer`, one of D3DMetal's Metal 4
/// command buffers: its commit says when it fails on the GPU, with pacing
/// on or off. The commits are wrapped here too, before the buffer is
/// committed, so this needs no drawable of pacing's. Called with no lock of
/// Cuvee's held: wrapping makes a Metal device, which takes Metal's own
/// locks.
pub(crate) fn watch_commit(buffer: &ProtocolObject<dyn objc2_metal::MTL4CommandBuffer>) {
    commits::ready();
    commits::watch(std::ptr::from_ref(buffer).cast());
}

/// The latest batch had another generated frame encoded: called at each
/// later interpolator encode of a batch, on D3DMetal's thread.
pub(crate) fn encoded() {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    BATCHES.push(Batch::Encoded);
}

/// Frame generation stopped: its feature was released, or NGX shut down.
pub(crate) fn ended() {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    BATCHES.push(Batch::Ended);
    handover::ended();
}

/// Pacing's own function for NVAPI's `id` when pacing runs and reads that
/// call (one that passes it on to D3DMetal's), else None.
pub(crate) fn function(id: u32) -> Option<*mut std::ffi::c_void> {
    if !ON.load(Ordering::Acquire) {
        return None;
    }
    reflex::function(id)
}

/// Turns pacing on with the frame generator, in the mode the game's
/// environment names, or `settings`, the library's own, where it names none.
/// Called once, as the library loads, after the generator's start.
pub(crate) fn start(settings: Mode) {
    if !crate::interpolator::on() {
        return;
    }
    let setting = std::env::var_os(OWN_FRAMES);
    let text = setting.as_ref().map(|s| s.to_string_lossy());
    let mode = Mode::from_setting(text.as_deref(), settings).unwrap_or_else(|| {
        log::say(format_args!(
            "pacing: {OWN_FRAMES}={} names no mode (paced or uncapped); paced",
            text.as_deref().unwrap_or_default()
        ));
        Mode::Paced
    });
    shared().state().mode = mode;
    let setting = std::env::var_os(DRAIN_ENV);
    let text = setting.as_ref().map(|s| s.to_string_lossy());
    let depth = Depth::from_setting(text.as_deref()).unwrap_or_else(|| {
        log::say(format_args!(
            "pacing: {DRAIN_ENV}={} names no depth (spare or full); spare",
            text.as_deref().unwrap_or_default()
        ));
        Depth::Spare
    });
    FULL.store(depth == Depth::Full, Ordering::Relaxed);
    let setting = std::env::var_os(SPACING_ENV);
    let text = setting.as_ref().map(|s| s.to_string_lossy());
    let spacing = Spacing::from_setting(text.as_deref()).unwrap_or_else(|| {
        log::say(format_args!(
            "pacing: {SPACING_ENV}={} names no spacing (in-a-row or spaced); in a row",
            text.as_deref().unwrap_or_default()
        ));
        Spacing::InARow
    });
    SPACED.store(spacing == Spacing::Spaced, Ordering::Relaxed);
    events::start();
    // The commits are wrapped at the first `nextDrawable` ([`commits::ready`]),
    // not here, in the library's constructor.
    if !hook::install() {
        log::say(format_args!(
            "pacing is off: Core Animation has no nextDrawable"
        ));
        return;
    }
    ON.store(true, Ordering::Release);
    log::say(format_args!(
        "pacing is on: {}",
        match mode {
            Mode::Paced => "every frame on a refresh of its own",
            Mode::Uncapped => "uncapped, frames shown as they are made",
        }
    ));
}

/// The game asked in Reflex's `Sleep` at `now`, before its next frame:
/// held until the layer drawn on lets that frame begin.
fn sleep(now: f64) {
    let mut state = shared().state();
    // Where the last frame really began decides when this one may.
    state.drain();
    let drawn = state.drawn.key();
    let wake = drawn
        .and_then(|key| state.layer(key))
        .map_or(now, |l| l.pacer.wake_at(now));
    drop(state);
    if wake <= now {
        return;
    }
    clock::sleep_until(wake);
    events::slept(now, wake - now, clock::now() - wake);
}

static REFUSED: Tally = Tally::new();
static OUT_OF_RING: Tally = Tally::new();
static NO_DEVICE: Tally = Tally::new();

/// A slot for `layer`'s next frame, the game held until pacing lets it
/// go on; None hands out Core Animation's own drawable.
fn take(layer: &CAMetalLayer) -> Option<Retained<Drawable>> {
    if !ON.load(Ordering::Acquire) {
        return None;
    }
    screen::watch(layer);
    let shape = copy::shape_of(layer);
    if shape.width == 0 || shape.height == 0 {
        return None;
    }
    let key = std::ptr::from_ref(layer) as usize;
    let shared = shared();
    let mut state = shared.state();
    // A layer the game let go is let go here, its ring with it; one made
    // since at the address of a layer let go is a new layer.
    state.layers.retain(|l| l.object.load().is_some());
    let mode = state.mode;
    if state.layer(key).is_none() {
        let mut added = add(layer, key, mode)?;
        added.pacer.set_target(state.target);
        state.layers.push(added);
    }
    // The batches handed over since are this layer's from here on.
    state.draw(key);
    state.drain();
    let now = clock::now();
    let screen = screen::refresh();
    let l = state.layer(key)?;
    let before = l.pacer.meter().refresh();
    l.pacer.display(screen);
    paced_anew(l, before, now);
    keep(layer, mode);
    let said = l.pacer.said();
    if l.said != Some(said) {
        l.said = Some(said);
        log::say(format_args!("{said}"));
    }
    // Uncapped, presents go out as made: Core Animation's own drawables,
    // with no copy, exactly the path without pacing, so a game's vsync is
    // kept as D3DMetal keeps it there (which is not by the layer's
    // displaySyncEnabled: that stays off with vsync on).
    if mode == Mode::Uncapped || l.failed == Some(shape) {
        own_drawable(l, now, 0.0);
        return None;
    }
    let need = Need {
        frames_per_batch: l.pacer.meter().generated() + 1,
        present_interval: l.pacer.interval(),
        frame_latency: l.pacer.latency(),
    };
    match l.ring.fit(shape, need, now) {
        Err(refused) => {
            say_refused(refused);
            own_drawable(l, now, 0.0);
            return None;
        }
        Ok(change) => {
            if !copy::apply(change, &mut l.slots, &l.device, shape, l.usage) {
                log::count(
                    &NO_DEVICE,
                    format_args!("pacing: no texture for the ring; frames are shown as they come"),
                );
                l.failed = Some(shape);
                own_drawable(l, now, 0.0);
                return None;
            }
            l.failed = None;
            l.pacer.set_ring(l.ring.len());
            thread::start();
        }
    }
    let asked = now;
    loop {
        let now = clock::now();
        // Batches and markers are handed over on other threads.
        state.drain();
        let l = state.layer(key)?;
        let free = l.pacer.free_at(now);
        if free <= now
            && let Some(used) = l.ring.take()
        {
            l.pacer.held(asked, now);
            if let Some(drawable) = slot_drawable(l, layer, used, shape) {
                events::held(now, now - asked);
                return Some(drawable);
            }
            // A slot without its texture: give it back, nothing having
            // been made for it (the state lock is held since the take),
            // and show the frame as it comes.
            l.ring.give_back(used);
            log::say(format_args!(
                "pacing: ring slot {} has no texture; Core Animation's drawable handed out instead",
                used.slot
            ));
            own_drawable(l, now, now - asked);
            return None;
        }
        let deadline = l.pacer.slot_deadline(asked, now);
        if now >= deadline {
            log::count(
                &OUT_OF_RING,
                format_args!(
                    "pacing: no slot after {:.1} ms; Core Animation's drawable handed out instead",
                    (now - asked) * 1e3
                ),
            );
            l.pacer.held(asked, now);
            own_drawable(l, now, now - asked);
            return None;
        }
        let until = if free > now {
            free.min(deadline)
        } else {
            deadline
        };
        match presenter::wake(now, until, RING_WAKE_EARLY, Some(SHORT_SLEEP)) {
            Wake::Now => {}
            Wake::Sleep(seconds) => shared.freed.wait_for(&mut state.guard, seconds),
            Wake::Exact(seconds) => {
                drop(state);
                clock::wait_until(now + seconds);
                state = shared.state();
            }
        }
    }
}

/// Whether the frames of `l` are paced by another refresh than `before`,
/// from `t` on, which the events are told.
fn paced_anew(l: &Layer, before: f64, t: f64) -> bool {
    let refresh = l.pacer.meter().refresh();
    let anew = refresh.to_bits() != before.to_bits();
    if anew {
        events::paced_by(t, refresh);
    }
    anew
}

/// Sets what pacing needs of `layer`, before each frame, as D3DMetal or
/// Wine may remake or reset the layer (a resize, a change to or from full
/// screen): copyable (`framebufferOnly` NO), and in paced mode its vsync
/// on. With vsync off, as D3DMetal leaves it, a window in front of all
/// others flips each copy-out as soon as it is done, mid-scan-out: 290 of
/// 743 frames were shown off the refresh in a traced run at 144 Hz, torn
/// and out of their slots. Uncapped keeps D3DMetal's vsync.
fn keep(layer: &CAMetalLayer, mode: Mode) {
    if layer.framebufferOnly() {
        layer.setFramebufferOnly(false);
        log::count(
            &COPYABLE,
            format_args!("pacing: a layer made copyable again: something reset it"),
        );
    }
    if mode == Mode::Paced && !layer.displaySyncEnabled() {
        layer.setDisplaySyncEnabled(true);
        log::count(
            &SYNCED,
            format_args!("pacing: the layer's vsync turned on, so each frame flips on its refresh"),
        );
    }
}

/// How often [`keep`] changed a layer, told now and then: vsync turned on
/// more than once a layer, or copyable again, means something resets it.
static COPYABLE: Tally = Tally::new();
static SYNCED: Tally = Tally::new();

/// A layer seen for the first time: its device, a queue of Cuvee's, the
/// usage a real drawable's texture has, and the layer made copyable. Only
/// `framebufferOnly` changes: the layer's format, colour space and EDR
/// settings stay the game's.
fn add(layer: &CAMetalLayer, key: usize, mode: Mode) -> Option<Layer> {
    let Some(device) = layer.device() else {
        log::count(
            &NO_DEVICE,
            format_args!("pacing: a layer without a device; frames are shown as they come"),
        );
        return None;
    };
    let queue = device.newCommandQueue()?;
    let usage = objc2::rc::autoreleasepool(|_| {
        hook::real_drawable(layer).map_or(copy::FALLBACK_USAGE, |real| real.texture().usage())
    });
    if layer.framebufferOnly() {
        layer.setFramebufferOnly(false);
    }
    log::say(format_args!(
        "pacing: a layer made copyable, its textures of usage {:#x}",
        usage.0
    ));
    let mut pacer = Pacer::default();
    pacer.set_mode(mode);
    pacer.set_drain_spacing(if SPACED.load(Ordering::Relaxed) {
        Spacing::Spaced
    } else {
        Spacing::InARow
    });
    pacer.set_drain_depth(if FULL.load(Ordering::Relaxed) {
        Depth::Full
    } else {
        Depth::Spare
    });
    Some(Layer {
        key,
        object: Weak::new(layer),
        device,
        queue,
        usage,
        ring: Ring::default(),
        slots: Vec::new(),
        sequence: Arc::new(copy::Sequence::new()),
        pacer,
        worst_real: 0.0,
        drain_said: 0.0,
        failed: None,
        said: None,
        told_ahead: None,
    })
}

fn say_refused(refused: Refused) {
    if !refused.news {
        return;
    }
    let why = match refused.why {
        Why::TooMany { slots } => format!("{slots} slots, more than a ring holds"),
        Why::TooLarge { slots, bytes } => format!(
            "{slots} slots of {} MiB in all, more than a ring may take",
            bytes >> 20
        ),
    };
    log::count(
        &REFUSED,
        format_args!("pacing: the layer would need {why}; frames are shown as they come"),
    );
}

fn slot_drawable(
    l: &Layer,
    layer: &CAMetalLayer,
    used: Use,
    shape: cuvee_d3dmetal::pacing::ring::Shape,
) -> Option<Retained<Drawable>> {
    let slot = l.slots.get(used.slot)?;
    Some(Drawable::new(Frame::new(
        l.key,
        layer.retain(),
        slot,
        l.queue.clone(),
        used,
        shape,
        l.sequence.clone(),
    )))
}

/// Who presents a frame of the ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum By {
    /// D3DMetal: a frame of the game's.
    D3DMetal,
    /// Cuvee: a refilled batch's extra frame.
    Cuvee,
}

/// Batches a game left generated frames out of, and frames handed over
/// that no present here took, told now and then.
static LEFT_OUT: Tally = Tally::new();
static PASSED: Tally = Tally::new();

/// D3DMetal presented `frame` at `now`, with the game's present `interval`
/// (0 without vsync): its fate and the pacer's decision, or None when the
/// ring no longer holds it (a second present, or a ring rebuilt since).
/// The fate is followed by a refilled batch's extra frame, when this was
/// the batch's last frame of D3DMetal's. One that is not there will not
/// come: the pacer is told, so the batch does not wait for it.
fn presented(
    frame: &Frame,
    now: f64,
    interval: u32,
    by: By,
) -> Option<(Fate, Decision, Option<Retained<Drawable>>)> {
    let mut state = shared().state();
    state.drain();
    let drawn = state.drawn.is(frame.key);
    let l = state.layer(frame.key)?;
    if !l.ring.presented(frame.used) {
        return None;
    }
    l.pacer.set_interval(interval);
    // What the frame generation handed over for this present: only
    // D3DMetal's own presents on the layer it generates for have one.
    let (lost, passed) = if drawn && by == By::D3DMetal {
        let (shows, passed) = handover::take();
        if let Some(shows) = shows {
            events::told(now, shows);
        }
        (l.pacer.handed(shows), passed)
    } else {
        (Lost::default(), 0)
    };
    let (fate, decision) = l.pacer.present(now);
    if let (Fate::CopyAt { slot, .. }, Some((placed, content))) = (fate, l.pacer.placed_last())
        && placed.to_bits() == slot.to_bits()
    {
        events::placed(now, slot, content);
    }
    let extra_next =
        l.pacer.meter().refilled() && !decision.real && decision.index + 1 == decision.generated;
    // Taken under the state lock, so no present of this layer's comes
    // between the batch's last generated frame and what became of its
    // extra frame.
    let extra = extra_next
        .then(|| take_extra(l.pacer.meter().number()))
        .flatten();
    let absent = extra_next && extra.is_none();
    if absent {
        l.pacer.extra_lost();
    }
    let mut unshown = None;
    if drawn {
        unshown = left_extra(l.pacer.meter());
        ask(l.pacer.drain_signal());
    }
    if decision.real
        && let Some(content) = l.pacer.meter().current()
    {
        frame.content.store(content.to_bits(), Ordering::Relaxed);
    }
    drop(state);
    if decision.real && decision.frame != 0 {
        commits::presented(decision.frame);
    }
    if lost.generated > 0 {
        log::count(
            &LEFT_OUT,
            format_args!(
                "pacing: the game left {} generated frame(s) of a batch out; the batch is shown without",
                lost.generated
            ),
        );
    }
    if passed > 0 {
        log::count(
            &PASSED,
            format_args!("pacing: {passed} frame(s) handed over had no present of their own"),
        );
    }
    // Dropped outside the lock: an unpresented frame frees its slot.
    drop(unshown);
    if absent {
        log::say(format_args!(
            "pacing: a refill's extra frame was not there to present; its batch is shown without it, and the next is asked"
        ));
    }
    Some((fate, decision, extra))
}

/// A copy of a frame reached the display, or never will.
fn shown(frame: Shown) {
    let shared = shared();
    {
        let mut late = shared.late.lock();
        late.push(frame);
        shared.late_any.store(true, Ordering::Release);
    }
    settle(shared);
}

impl State {
    /// Tells `frame`'s layer's pacer it was shown; what there is to say of
    /// it comes back.
    fn shown(&mut self, frame: Shown) -> Option<Noted> {
        let Shown {
            key,
            at,
            slot,
            content,
            ready,
        } = frame;
        let drawn = self.drawn.is(key);
        let l = self.layer(key)?;
        let before = l.pacer.meter().refresh();
        l.pacer
            .shown(at, slot.is_some(), (ready > 0.0).then_some(ready));
        let paced_by = paced_anew(l, before, at)
            .then(|| l.pacer.meter().refresh() / before)
            .filter(|longer| (longer - 1.0).abs() > PACED_TOLD)
            .map(|_| l.pacer.screen().to_string());
        if let Some(slot) = slot {
            l.pacer.reached(slot, at);
        }
        if at - l.drain_said >= DRAIN_SAID_EVERY {
            l.drain_said = at;
            events::drain(at, l.pacer.drain());
        }
        // Only the layer drawn on asks anything of the next batch.
        if drawn {
            ask(l.pacer.drain_signal());
        }
        let refresh = l.pacer.meter().refresh();
        let off = slot
            .map(|slot| at - slot)
            .filter(|off| at > 0.0 && off.abs() > OFF_SLOT * refresh);
        let worst = content
            .map(|content| at - content)
            .filter(|delay| at > 0.0 && *delay > l.worst_real + WORSE_BY);
        if let Some(worst) = worst {
            l.worst_real = worst;
        }
        (off.is_some() || worst.is_some() || paced_by.is_some()).then_some(Noted {
            off,
            worst,
            paced_by,
        })
    }
}

/// A change of the refresh frames are paced by worth saying, as a part of
/// it: a held screen's rate moves by less as it is measured closer, and by a
/// tenth at least when the screen starts or stops being held.
const PACED_TOLD: f64 = 0.01;

/// A scheduled copy-out for the refresh at `slot` took `took` seconds and
/// ended at `end`: its lead learns from it, and one that ended past its
/// slot missed that vblank, said.
fn copied(key: usize, took: f64, end: f64, slot: f64) {
    let mut state = shared().state();
    let Some(l) = state.layer(key) else {
        return;
    };
    l.pacer.copied(took);
    let refresh = l.pacer.meter().refresh();
    let ahead = l.pacer.ahead();
    let slowest = l.pacer.lead().slowest();
    let short = l.pacer.lead().short(refresh);
    let told = l
        .told_ahead
        .is_none_or(|told| (told - ahead).abs() > LEAD_TOLD);
    if slowest.is_some() && told {
        l.told_ahead = Some(ahead);
    }
    drop(state);
    if end > slot {
        log::count(
            &MISSED,
            format_args!(
                "pacing: a copy-out ended {:.2} ms past its refresh (it took {:.2} ms)",
                (end - slot) * 1e3,
                took * 1e3
            ),
        );
    }
    if let Some(slowest) = slowest.filter(|_| told) {
        log::say(format_args!(
            "pacing: copy-outs start {:.2} ms before their refresh, the slowest taking {:.2} ms{}",
            ahead * 1e3,
            slowest * 1e3,
            if short {
                "; more than a refresh allows, so frames flip a refresh late"
            } else {
                ""
            }
        ));
    }
}

/// A change in the copy-outs' lead, in seconds, worth saying again.
const LEAD_TOLD: f64 = 0.000_25;
static MISSED: Tally = Tally::new();

/// How far from its slot, in refreshes, a scheduled frame may be shown
/// before it is told: further is another refresh or between two, a frame
/// out of its place on screen.
const OFF_SLOT: f64 = 0.25;
static OFF: Tally = Tally::new();

/// `frame`'s copy-out or discard is committed: its slot is free.
fn release(frame: &Frame) {
    frame.done.store(true, Ordering::Release);
    let shared = shared();
    let mut state = shared.state();
    if let Some(l) = state.layer(frame.key) {
        l.ring.free(frame.used);
    }
    drop(state);
    shared.freed.notify_all();
}

#[cfg(test)]
#[allow(
    dead_code,
    reason = "for tests/pacing.rs, which builds pacing on its own; the library's tests do not call it"
)]
pub(crate) mod testing {
    use cuvee_d3dmetal::pacing::gpu::FrameGpu;

    /// Holds the thread for `seconds`, as Reflex's `Sleep` does the game's;
    /// how long after that it went on.
    pub(crate) fn hold_for(seconds: f64) -> f64 {
        let until = super::clock::now() + seconds;
        super::clock::sleep_until(until);
        super::clock::now() - until
    }

    /// Real frame `frame` was presented, as `presented` tells the commits.
    pub(crate) fn presented(frame: u64) {
        super::commits::presented(frame);
    }

    /// Frame `frame`'s GPU times, and whether it still waits for them.
    pub(crate) fn gpu(frame: u64) -> (Option<FrameGpu>, bool) {
        super::commits::with_gpu(|gpu| (gpu.gpu(frame), gpu.waiting(frame)))
    }

    /// How many Metal devices the commits' wrapping has made.
    pub(crate) fn devices_made() -> usize {
        super::commits::devices_made()
    }

    /// The frame D3DMetal's next present would be told, and how many
    /// hand-overs before it had no present.
    pub(crate) fn handed() -> (Option<cuvee_d3dmetal::pacing::handed::Handed>, usize) {
        super::handover::take()
    }

    /// Hands frame `index`, None for the real one, of the batch `older`
    /// before the newest over for the next present.
    pub(crate) fn hand(older: u64, index: Option<u32>) {
        super::handover::hand(older, index);
    }

    /// Whether a buffer the generator encoded into awaits its commit.
    pub(crate) fn watching() -> bool {
        super::commits::watching()
    }

    /// The game set Reflex's low latency mode.
    pub(crate) fn low_latency(on: bool) {
        super::commits::low_latency(on);
    }

    /// Runs `commit` as pacing's own work.
    pub(crate) fn own(commit: impl FnOnce()) {
        super::commits::own(commit);
    }

    /// Keeps a slot for a refill's extra frame on the layer drawn on,
    /// which off screen pacing does not hold to a display.
    pub(crate) fn keep_extra() -> bool {
        super::keep_extra_of(|_| true)
    }

    /// Tells the pacer the batch just reported is refilled, as
    /// [`super::asked`] does once the extra frame's slot is kept.
    pub(crate) fn refilled() -> bool {
        super::BATCHES.push(super::Batch::Refilled)
    }

    /// Sets what is asked of the next batch, as a layer's pacer does.
    pub(crate) fn ask(ask: super::Ask) {
        super::ask(Some(ask));
    }

    /// The layer the kept extra frame is of, by its key.
    pub(crate) fn extra_layer() -> Option<usize> {
        use objc2::DefinedClass;
        let extra = super::EXTRA.lock().ok()?;
        let drawable = extra.as_ref()?.drawable.as_ref()?;
        Some(drawable.ivars().key)
    }

    /// Holds the state while `held` runs, as a thread in `nextDrawable`
    /// does while it sets its layer up.
    pub(crate) fn hold<R>(held: impl FnOnce() -> R) -> R {
        let state = super::shared().state();
        let result = held();
        drop(state);
        result
    }

    /// Whether no thread holds the state, found by trying for it as
    /// [`settle`](super::settle) does.
    pub(crate) fn state_is_free() -> bool {
        super::shared().locked.try_lock().is_some()
    }

    /// Core Animation showed a frame of the layer keyed `key` at `at`,
    /// scheduled for the refresh at `slot`, its copy-out ended at `ready` (0:
    /// not told yet), as its presented handler tells.
    pub(crate) fn shown(key: usize, at: f64, slot: f64, ready: f64) {
        super::shown(super::Shown {
            key,
            at,
            slot: Some(slot),
            content: None,
            ready,
        });
    }

    /// Takes `refresh`, in seconds, as the window's screen's.
    pub(crate) fn screen(refresh: f64) {
        super::screen::set(refresh);
    }

    /// How many layers pacing keeps.
    pub(crate) fn layers() -> usize {
        super::shared().state().layers.len()
    }

    /// Lets the kept extra frame go, unshown.
    pub(crate) fn drop_extra() {
        super::drop_extra();
    }

    /// The ring slot the kept extra frame holds.
    pub(crate) fn extra_slot() -> Option<usize> {
        use objc2::DefinedClass;
        let extra = super::EXTRA.lock().ok()?;
        let drawable = extra.as_ref()?.drawable.as_ref()?;
        Some(drawable.ivars().used.slot)
    }
}

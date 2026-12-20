//! Frame pacing in front of Core Animation, with frame generation on.
//!
//! D3DMetal gets a slot of Cuvee's own ring from the layer's
//! `nextDrawable` ([`hook`], [`drawable`]); what becomes of each frame it
//! presents is `cuvee_d3dmetal::pacing`'s decision, carried out here: a
//! copy into a real drawable at once, or by the presenter thread shortly
//! before the frame's slot ([`copy`], [`thread`]). The game is held in
//! Reflex's `Sleep` before each frame ([`reflex`]), and in `nextDrawable`
//! while the pacer says so: a game that never calls `Sleep` is held there
//! alone.
//!
//! The NGX layer tells pacing of each batch frame generation starts, from
//! the game's thread inside NGX's evaluate and release, so those calls
//! never wait: a push into [`Handoff`], which D3DMetal's thread takes from.

mod clock;
mod commits;
mod copy;
mod drawable;
mod events;
mod hook;
mod lock;
mod reflex;
mod screen;
mod thread;

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use cuvee_d3dmetal::pacing::decide::{Mode, PACING_ENV};
use cuvee_d3dmetal::pacing::handoff::{Batch, Handoff};
use cuvee_d3dmetal::pacing::meter::Decision;
use cuvee_d3dmetal::pacing::presenter::{self, RING_WAKE_EARLY, SHORT_SLEEP, Wake};
use cuvee_d3dmetal::pacing::reflex::batch_start;
use cuvee_d3dmetal::pacing::ring::{Need, Refused, Ring, Use, Why};
use cuvee_d3dmetal::pacing::{Fate, Pacer};
use cuvee_d3dmetal::tally::Tally;
use objc2::Message;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLCommandQueue, MTLDevice, MTLTexture, MTLTextureUsage};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};

use crate::log;
use drawable::{Drawable, Frame};
use lock::{Condvar, Lock};

/// The batches between the game's thread and the presenter's.
static BATCHES: Handoff = Handoff::new();

/// Whether pacing runs: the frame generator is on and `nextDrawable` is
/// replaced.
static ON: AtomicBool = AtomicBool::new(false);

/// How much later than the worst so far a real frame's delay must be to be
/// said again, in seconds: a new worst by a millisecond is news, a few
/// microseconds is not.
const WORSE_BY: f64 = 0.001;

/// One layer's ring and pacing.
struct Layer {
    /// The layer, by address.
    key: usize,
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    /// Cuvee's own queue for the layer's copy-outs.
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    /// A real drawable's texture usage, so D3DMetal gets the same contract.
    usage: MTLTextureUsage,
    ring: Ring,
    slots: Vec<copy::Slot>,
    pacer: Pacer,
    /// The longest a real frame took from its content time to the display.
    worst_real: f64,
    /// A shape no ring could be made for (Metal gave no texture): its
    /// frames are shown as they come until the layer changes.
    failed: Option<cuvee_d3dmetal::pacing::ring::Shape>,
    /// What the trace last said of this layer's pacing, so a change is
    /// said once.
    said: Option<Said>,
    /// The copy-outs' lead last said, so a change is said once.
    told_ahead: Option<f64>,
}

/// Whether pacing holds a layer's game, and why not.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Said {
    Holds { generated: u32, sleeps: bool },
    NoBatch,
    Uncapped,
    NoRefresh,
    Hidden,
    Settling,
}

impl Said {
    fn of(pacer: &Pacer, screen: Option<f64>) -> Self {
        let generated = pacer.meter().generated();
        if pacer.holds() {
            Self::Holds {
                generated,
                sleeps: pacer.sleeps(),
            }
        } else if generated == 0 {
            Self::NoBatch
        } else if pacer.mode() == Mode::Uncapped {
            Self::Uncapped
        } else if screen.is_none() {
            Self::NoRefresh
        } else if pacer.hidden() {
            Self::Hidden
        } else {
            Self::Settling
        }
    }

    fn say(self) {
        let why = match self {
            Self::Holds { generated, sleeps } => {
                let at = if sleeps {
                    "held in Reflex's sleep"
                } else {
                    "no Reflex sleep: holding at present"
                };
                log::say(format_args!(
                    "pacing holds the game: {generated} generated frames per real frame, each on a refresh of its own; {at}"
                ));
                return;
            }
            Self::NoBatch => "no frame generation batch yet",
            Self::Uncapped => "uncapped",
            Self::NoRefresh => "the screen has no fixed refresh known",
            Self::Hidden => "the window shows nothing",
            Self::Settling => "the batches are not steady yet",
        };
        log::say(format_args!("pacing passes frames through: {why}"));
    }
}

/// Core Animation's own drawable is handed out at `now`, after `waited`,
/// in place of a ring slot: its frame takes its place in the batch, and,
/// shown as soon as it is presented, its place in the order frames reach
/// the display.
fn own_drawable(l: &mut Layer, now: f64, waited: f64) {
    events::own_drawable(now, waited);
    drawable::ORDER.bypassed();
    l.pacer.skip();
}

struct State {
    layers: Vec<Layer>,
    mode: Mode,
    /// The game's frame cap through Reflex, for layers made later too.
    target: Option<f64>,
}

/// The state, held by one thread at a time.
struct Shared {
    state: Lock<State>,
    /// Notified when a slot is freed, for a `nextDrawable` waiting for one.
    freed: Condvar,
}

// SAFETY: Metal's devices, queues and textures and Core Animation's layers
// may be used from any thread; the state is reached only under its lock.
unsafe impl Send for State {}

fn shared() -> &'static Shared {
    static SHARED: OnceLock<Shared> = OnceLock::new();
    SHARED.get_or_init(|| Shared {
        state: Lock::new(State {
            layers: Vec::new(),
            mode: Mode::default(),
            target: None,
        }),
        freed: Condvar::new(),
    })
}

impl State {
    fn layer(&mut self, key: usize) -> Option<&mut Layer> {
        self.layers.iter_mut().find(|l| l.key == key)
    }

    /// Takes the batches the game's thread handed over into every layer's
    /// pacer. A gap (refused pushes) makes the batch unknown until the
    /// next one.
    fn drain(&mut self) {
        if BATCHES.refused() > 0 {
            for layer in &mut self.layers {
                layer.pacer.batch(0, None);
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
        while let Some(batch) = BATCHES.take() {
            for layer in &mut self.layers {
                match batch {
                    Batch::Begins { start, generated } => layer.pacer.batch(start, Some(generated)),
                    Batch::Encoded => layer.pacer.encoded(),
                    Batch::Ended => layer.pacer.batch(0, None),
                }
            }
        }
    }
}

/// The start that named the last batch: 0 for none. Read and written by
/// [`batch`] alone, on D3DMetal's encode thread.
static NAMED: AtomicU64 = AtomicU64::new(0);

/// A batch begins, with `generated` frames before its real frame; its
/// evaluation saw `PRESENT_START` number `seen` (None before any). Called
/// at its first interpolator encode, on D3DMetal's thread, ahead of this
/// batch's presents (the batch before's real frame may still come). The
/// pacer names its frame when the start that names it comes, which can be
/// after this encode; the batch's first present waits a little for it.
pub(crate) fn batch(seen: Option<u64>, generated: u32) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    let start = batch_start(seen, NAMED.load(Ordering::Relaxed)).unwrap_or(0);
    if start != 0 {
        NAMED.store(start, Ordering::Relaxed);
    }
    let frame = reflex::frame_of(start).unwrap_or(0);
    events::batch(clock::now(), frame, generated, start, seen.unwrap_or(0));
    BATCHES.push(Batch::Begins { start, generated });
}

/// The number of the game's last `PRESENT_START`, once it has made one and
/// while pacing reads its markers.
pub(crate) fn started() -> Option<u64> {
    reflex::started()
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
}

/// Pacing's own function for NVAPI's `id` when pacing runs and reads that
/// call (one that passes it on to D3DMetal's), else None.
pub(crate) fn function(id: u32) -> Option<*mut std::ffi::c_void> {
    if !ON.load(Ordering::Acquire) {
        return None;
    }
    reflex::function(id)
}

/// Turns pacing on with the frame generator, in the mode the environment
/// names. Called once, as the library loads, after the generator's start.
pub(crate) fn start() {
    if !crate::interpolator::on() {
        return;
    }
    let setting = std::env::var_os(PACING_ENV);
    let text = setting.as_ref().map(|s| s.to_string_lossy());
    let mode = Mode::from_setting(text.as_deref()).unwrap_or_else(|| {
        log::say(format_args!(
            "pacing: {PACING_ENV}={} names no mode (paced or uncapped); paced",
            text.as_deref().unwrap_or_default()
        ));
        Mode::Paced
    });
    shared().state.lock().mode = mode;
    events::start();
    log::say(format_args!("pacing: {}", commits::install()));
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
/// held until each pacing layer lets that frame begin.
fn sleep(now: f64) {
    let wake = shared()
        .state
        .lock()
        .layers
        .iter_mut()
        .map(|l| l.pacer.wake_at(now))
        .fold(now, f64::max);
    if wake <= now {
        return;
    }
    events::slept(now, wake - now);
    // An interrupted wait returns early.
    while clock::now() < wake {
        clock::wait_until(wake);
    }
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
    let mut state = shared.state.lock();
    state.drain();
    let mode = state.mode;
    if state.layer(key).is_none() {
        let mut added = add(layer, key, mode)?;
        added.pacer.set_target(state.target);
        state.layers.push(added);
    }
    let now = clock::now();
    let screen = screen::refresh();
    let l = state.layer(key)?;
    l.pacer.display(screen);
    keep(layer, mode);
    let said = Said::of(&l.pacer, screen);
    if l.said != Some(said) {
        l.said = Some(said);
        said.say();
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
            if let Some(drawable) = slot_drawable(l, layer, used, shape, now - asked) {
                events::held(now, now - asked);
                return Some(drawable);
            }
            // A slot without its texture: let it go, and show the frame
            // as it comes.
            l.ring.free(used);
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
            Wake::Sleep(seconds) => shared.freed.wait_for(&mut state, seconds),
            Wake::Exact(seconds) => {
                drop(state);
                clock::wait_until(now + seconds);
                state = shared.state.lock();
            }
        }
    }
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
    Some(Layer {
        key,
        device,
        queue,
        usage,
        ring: Ring::default(),
        slots: Vec::new(),
        pacer,
        worst_real: 0.0,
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
    held: f64,
) -> Option<Retained<Drawable>> {
    let slot = l.slots.get(used.slot)?;
    Some(Drawable::new(Frame::new(
        l.key,
        layer.retain(),
        slot,
        l.queue.clone(),
        used,
        shape,
        held,
    )))
}

/// D3DMetal presented `frame` at `now`, with the game's present `interval`
/// (0 without vsync): its fate and the pacer's decision, or None when the
/// ring no longer holds it (a second present, or a ring rebuilt since).
fn presented(frame: &Frame, now: f64, interval: u32) -> Option<(Fate, Decision)> {
    let mut state = shared().state.lock();
    state.drain();
    let l = state.layer(frame.key)?;
    if !l.ring.presented(frame.used) {
        return None;
    }
    l.pacer.set_interval(interval);
    l.pacer.held(frame.held);
    let (fate, decision) = l.pacer.present(now);
    if decision.real
        && let Some(content) = l.pacer.meter().current()
    {
        frame.content.store(content.to_bits(), Ordering::Relaxed);
    }
    drop(state);
    if decision.real && decision.frame != 0 {
        commits::presented(decision.frame);
    }
    Some((fate, decision))
}

/// A copy of a frame reached the display at `at` (0: never shown); `slot`
/// the refresh the presenter placed it at, `content` the real frame's
/// content time when it was one.
fn shown(key: usize, at: f64, slot: Option<f64>, content: Option<f64>) {
    let mut state = shared().state.lock();
    let Some(l) = state.layer(key) else {
        return;
    };
    l.pacer.shown(at, slot.is_some());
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
    drop(state);
    if let Some(off) = off {
        log::count(
            &OFF,
            format_args!(
                "pacing: a frame was shown {:+.2} ms from its refresh",
                off * 1e3
            ),
        );
    }
    if let Some(worst) = worst {
        let (late, backlogged) = thread::lateness();
        log::say(format_args!(
            "pacing: worst real frame delay so far {:.1} ms, content to display \
             (copy-outs at most {:.2} ms late, {backlogged} behind another)",
            worst * 1e3,
            late * 1e3
        ));
    }
}

/// A scheduled copy-out for the refresh at `slot` took `took` seconds and
/// ended at `end`: its lead learns from it, and one that ended past its
/// slot missed that vblank, said.
fn copied(key: usize, took: f64, end: f64, slot: f64) {
    let mut state = shared().state.lock();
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
    let mut state = shared.state.lock();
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

    /// Real frame `frame` was presented, as `presented` tells the commits.
    pub(crate) fn presented(frame: u64) {
        super::commits::presented(frame);
    }

    /// Frame `frame`'s GPU times, and whether it still waits for them.
    pub(crate) fn gpu(frame: u64) -> (Option<FrameGpu>, bool) {
        super::commits::with_gpu(|gpu| (gpu.gpu(frame), gpu.waiting(frame)))
    }

    /// The game set Reflex's low latency mode.
    pub(crate) fn low_latency(on: bool) {
        super::commits::low_latency(on);
    }

    /// Runs `commit` as pacing's own work.
    pub(crate) fn own(commit: impl FnOnce()) {
        super::commits::own(commit);
    }
}

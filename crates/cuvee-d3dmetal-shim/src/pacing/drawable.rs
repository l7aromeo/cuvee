//! The drawable D3DMetal gets from the layer while pacing runs: a slot of
//! Cuvee's ring in place of one of Core Animation's three drawables.
//!
//! D3DMetal renders into its texture, guarded by the slot's shared event
//! on its own queue, and presents it by any of a drawable's present
//! methods. The frame is then copied into a real drawable once, at once
//! or by the presenter thread shortly before its slot.

use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use cuvee_d3dmetal::pacing::Fate;
use cuvee_d3dmetal::pacing::order::{Order, waits_for};
use cuvee_d3dmetal::pacing::ring::{Shape, Use};
use cuvee_d3dmetal::tally::Tally;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{AllocAnyThread, DefinedClass, Message, define_class, msg_send, sel};
use objc2_foundation::NSObject;
use objc2_metal::{MTLCommandQueue, MTLSharedEvent, MTLTexture};
use objc2_quartz_core::CAMetalLayer;

use super::{clock, copy, events, thread};
use crate::log;

/// What a ring drawable stands for: one use of one slot.
pub(super) struct Frame {
    /// The layer, by address: pacing's key for it.
    pub(super) key: usize,
    pub(super) layer: Retained<CAMetalLayer>,
    /// The slot's texture and event, held: a rebuilt ring replaces its
    /// slots while this frame may still be copied out.
    pub(super) texture: Retained<ProtocolObject<dyn MTLTexture>>,
    pub(super) event: Retained<ProtocolObject<dyn MTLSharedEvent>>,
    /// Cuvee's queue for this layer's copy-outs.
    pub(super) queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    pub(super) used: Use,
    /// The layer's size and format when the slot was handed out.
    pub(super) shape: Shape,
    /// Whether D3DMetal's queue signals the frame rendered.
    pub(super) signaled: AtomicBool,
    pub(super) presented: AtomicBool,
    /// Its number in D3DMetal's presents ([`ORDER`]), 0 until presented.
    pub(super) order: AtomicU64,
    /// The content time of the batch's real frame when this frame is that
    /// real frame, as `f64` bits ([`NO_CONTENT`]: not real, or unknown):
    /// its delay to the display is measured from there.
    pub(super) content: AtomicU64,
    /// How long the game was held for this slot, in seconds.
    pub(super) held: f64,
    /// Whether its copy-out or discard is committed, so dropping it does
    /// nothing more. D3DMetal's thread, the presenter and Core Animation's
    /// all touch a frame, so these are atomic.
    pub(super) done: AtomicBool,
    /// The frame this one must follow on screen ([`Follow`]), when it does.
    after: Mutex<Option<Follow>>,
}

/// The frame a frame follows on screen: a refilled batch's extra frame is
/// copied out at the same time as the frame before it, and two copy-outs
/// committed in order can still finish out of order on the GPU, which Core
/// Animation then shows. Its copy-out waits for `copied` on `event`, which
/// that frame's copy-out or discard always signals.
struct Follow {
    event: Retained<ProtocolObject<dyn MTLSharedEvent>>,
    copied: u64,
    /// When the presenter runs that frame's copy-out; None when it is
    /// committed already.
    copy_at: Option<f64>,
}

/// [`Frame::content`] when there is none: a NaN's bits.
pub(super) const NO_CONTENT: u64 = f64::NAN.to_bits();

impl Frame {
    pub(super) fn new(
        key: usize,
        layer: Retained<CAMetalLayer>,
        slot: &copy::Slot,
        queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
        used: Use,
        shape: Shape,
        held: f64,
    ) -> Self {
        let (texture, event) = (slot.texture.clone(), slot.event.clone());
        Self {
            key,
            layer,
            texture,
            event,
            queue,
            used,
            shape,
            signaled: AtomicBool::new(false),
            presented: AtomicBool::new(false),
            order: AtomicU64::new(0),
            content: AtomicU64::new(NO_CONTENT),
            held,
            done: AtomicBool::new(false),
            after: Mutex::new(None),
        }
    }

    /// This frame is shown after `frame`, whose copy-out the presenter runs
    /// at `copy_at` (None: committed already, or discarded).
    pub(super) fn follow(&self, frame: &Frame, copy_at: Option<f64>) {
        self.follow_event(frame.event.clone(), frame.used.copied(), copy_at);
    }

    /// This frame's copy-out waits for `copied` on `event`, which a
    /// copy-out the presenter runs at `copy_at` signals.
    pub(super) fn follow_event(
        &self,
        event: Retained<ProtocolObject<dyn MTLSharedEvent>>,
        copied: u64,
        copy_at: Option<f64>,
    ) {
        if let Ok(mut after) = self.after.lock() {
            *after = Some(Follow {
                event,
                copied,
                copy_at,
            });
        }
    }

    /// Keeps the wait on the frame followed only where this frame's
    /// copy-out, by `fate`, may wait for it ([`waits_for`]).
    fn keep_follow(&self, fate: Fate) {
        let Ok(mut after) = self.after.lock() else {
            return;
        };
        if after.as_ref().is_some_and(|a| !waits_for(a.copy_at, fate)) {
            *after = None;
        }
    }

    /// The event and value this frame's copy-out waits for before its own,
    /// when it follows another frame.
    pub(super) fn after(&self) -> Option<(Retained<ProtocolObject<dyn MTLSharedEvent>>, u64)> {
        let after = self.after.lock().ok()?;
        after.as_ref().map(|a| (a.event.clone(), a.copied))
    }

    /// The real frame's content time, when this is one.
    pub(super) fn real_content(&self) -> Option<f64> {
        let t = f64::from_bits(self.content.load(Ordering::Relaxed));
        (!t.is_nan()).then_some(t)
    }
}

impl Drop for Frame {
    /// A frame D3DMetal never presented frees its slot, its frame unshown.
    fn drop(&mut self) {
        if !self.done.load(Ordering::Acquire) {
            copy::discard(self);
        }
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; the ivars' Drop is
    // their own, run once as the object deallocates.
    #[unsafe(super(NSObject))]
    #[name = "CuveePacedDrawable"]
    #[ivars = Frame]
    pub(super) struct Drawable;

    impl Drawable {
        #[unsafe(method_id(texture))]
        fn texture(&self) -> Retained<ProtocolObject<dyn MTLTexture>> {
            self.ivars().texture.clone()
        }

        #[unsafe(method_id(layer))]
        fn layer(&self) -> Retained<CAMetalLayer> {
            self.ivars().layer.clone()
        }

        /// Never shown itself: its copy is.
        #[unsafe(method(presentedTime))]
        fn presented_time(&self) -> f64 {
            0.0
        }

        #[unsafe(method(drawableID))]
        fn drawable_id(&self) -> usize {
            let used = self.ivars().used;
            (used.number as usize).wrapping_mul(MOST_SLOTS_ID).wrapping_add(used.slot)
        }

        /// The copy is what is shown; its handler is pacing's.
        #[unsafe(method(addPresentedHandler:))]
        fn add_presented_handler(&self, _handler: *mut AnyObject) {}

        /// MTL4CommandQueue's waitForDrawable: comes here: render only once
        /// the slot's last copy-out is done.
        #[unsafe(method(waitOnCommandQueue:))]
        fn wait_on_command_queue(&self, queue: &AnyObject) {
            let frame = self.ivars();
            if takes(queue, sel!(waitForEvent:value:)) {
                let value = frame.used.render_after();
                // SAFETY: the queue answers waitForEvent:value:, which
                // takes an MTLEvent and a value.
                let () = unsafe { msg_send![queue, waitForEvent: &*frame.event, value: value] };
            }
        }

        /// MTL4CommandQueue's signalDrawable: comes here: the frame is
        /// rendered once the queue reaches this point.
        #[unsafe(method(signalOnCommandQueue:))]
        fn signal_on_command_queue(&self, queue: &AnyObject) {
            let frame = self.ivars();
            if takes(queue, sel!(signalEvent:value:)) {
                let value = frame.used.rendered();
                // SAFETY: the queue answers signalEvent:value:, which takes
                // an MTLEvent and a value.
                let () = unsafe { msg_send![queue, signalEvent: &*frame.event, value: value] };
                frame.signaled.store(true, Ordering::Release);
                super::signal_extra(queue);
            }
        }

        #[unsafe(method(present))]
        fn present(&self) {
            log::count(&PRESENT, format_args!("pacing: D3DMetal presents with present"));
            self.present_now(0);
        }

        #[unsafe(method(presentAtTime:))]
        fn present_at_time(&self, at: f64) {
            log::count(
                &PRESENT_AT,
                format_args!(
                    "pacing: D3DMetal presents with presentAtTime: {:.2} ms ahead",
                    (at - clock::now()) * 1e3
                ),
            );
            self.present_now(0);
        }

        #[unsafe(method(presentAfterMinimumDuration:))]
        fn present_after_minimum_duration(&self, duration: f64) {
            log::count(
                &PRESENT_AFTER,
                format_args!(
                    "pacing: D3DMetal presents with presentAfterMinimumDuration: {:.2} ms",
                    duration * 1e3
                ),
            );
            // A game's vsync: D3DMetal presents this way for an interval
            // of 1, where without pacing Core Animation keeps each frame
            // on screen for a refresh at least.
            self.present_now(1);
        }

        #[unsafe(method(presentWithOptions:))]
        fn present_with_options(&self, _options: *mut AnyObject) {
            log::count(&PRESENT_WITH, format_args!("pacing: D3DMetal presents with presentWithOptions:"));
            self.present_now(0);
        }

        /// A selector it does not answer is told once, then fails as an
        /// unanswered message does.
        #[unsafe(method(forwardingTargetForSelector:))]
        fn forwarding_target_for_selector(&self, wanted: Sel) -> *mut AnyObject {
            static TOLD: Mutex<Option<HashSet<Sel>>> = Mutex::new(None);
            let news = TOLD
                .lock()
                .map(|mut told| told.get_or_insert_with(HashSet::new).insert(wanted))
                .unwrap_or(false);
            if news {
                log::say(format_args!("paced drawable: {} is not answered", wanted.name().to_string_lossy()));
            }
            std::ptr::null_mut()
        }
    }
);

/// D3DMetal's presents in their order, against the order copy-outs go in.
pub(super) static ORDER: Order = Order::new();

/// How D3DMetal presents, told now and then. The method says the game's
/// vsync: `presentAfterMinimumDuration:` for an interval of 1 (seen on
/// every present of a game with vsync on, `present` without).
static PRESENT: Tally = Tally::new();
static PRESENT_AT: Tally = Tally::new();
static PRESENT_AFTER: Tally = Tally::new();
static PRESENT_WITH: Tally = Tally::new();

/// Spacing of drawable ids: one per slot of the largest ring, so each use
/// of each slot has its own id.
const MOST_SLOTS_ID: usize = cuvee_d3dmetal::pacing::ring::MOST_SLOTS;

impl Drawable {
    pub(super) fn new(frame: Frame) -> Retained<Self> {
        let this = Self::alloc().set_ivars(frame);
        // SAFETY: NSObject's init, on a newly allocated object.
        unsafe { msg_send![super(this), init] }
    }

    /// The present, by whichever method D3DMetal used, with the game's
    /// present `interval` that method says: once only.
    fn present_now(&self, interval: u32) {
        let frame = self.ivars();
        if frame.presented.swap(true, Ordering::AcqRel) {
            return;
        }
        frame.order.store(ORDER.presented(), Ordering::Relaxed);
        let (now, ring) = (clock::now(), self.ring());
        events::present(now, ring);
        let Some((fate, decision, extra)) = super::presented(frame, now, interval) else {
            copy::discard(frame);
            return;
        };
        events::decided(ring, now, fate, decision);
        frame.keep_follow(fate);
        match fate {
            Fate::CopyNow => copy::copy_out(frame, None, ring),
            Fate::CopyAt { copy_at, slot } => thread::schedule(self.retain(), copy_at, slot),
            Fate::Drop => copy::discard(frame),
        }
        // A refilled batch's extra frame follows, as if D3DMetal presented
        // it, with this frame's interval.
        if let Some(extra) = extra {
            let copy_at = match fate {
                Fate::CopyAt { copy_at, .. } => Some(copy_at),
                Fate::CopyNow | Fate::Drop => None,
            };
            extra.ivars().follow(frame, copy_at);
            extra.present_now(interval);
        }
    }

    /// This drawable's address, as the events name it.
    pub(super) fn ring(&self) -> *const std::ffi::c_void {
        std::ptr::from_ref(self).cast()
    }
}

/// Whether D3DMetal's `queue` takes Metal 4's event wait or signal, told
/// once a selector when it does not: the slot then has no GPU guard.
fn takes(queue: &AnyObject, wanted: Sel) -> bool {
    if queue.class().responds_to(wanted) {
        return true;
    }
    static TOLD: Mutex<Option<HashSet<Sel>>> = Mutex::new(None);
    let news = TOLD
        .lock()
        .map(|mut told| told.get_or_insert_with(HashSet::new).insert(wanted))
        .unwrap_or(false);
    if news {
        log::say(format_args!(
            "pacing: D3DMetal's queue {} has no {}; the slot is not guarded on the GPU",
            queue.class().name().to_string_lossy(),
            wanted.name().to_string_lossy()
        ));
    }
    false
}

//! The ring's textures and events, and the copy-out: a frame copied from
//! its slot into a real drawable and presented at once.
//!
//! The copy-out is presented with plain `presentDrawable:`, never for a
//! time: Core Animation shows a drawable presented for a time one refresh
//! after the refresh asked for, whatever the time, while one presented at
//! once reaches the display at the next refresh. So a scheduled frame is
//! copied out shortly before the refresh it is for, by the lead its layer's
//! copy-outs have been measured to need ([`lead`]): each is timed from its
//! drawable in hand to the GPU's end.
//!
//! Each copy-out waits on the GPU for the one before it on its layer, when
//! that has not ended: Core Animation showed copies that ended together in
//! either order ([`Before`]).

#[cfg(test)]
mod tests;

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use block2::RcBlock;
use cuvee_d3dmetal::pacing::lead;
use cuvee_d3dmetal::pacing::order::{Before, Order, unended};
use cuvee_d3dmetal::pacing::ring::{Change, Shape, stale};
use cuvee_d3dmetal::tally::Tally;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSError;
use objc2_metal::{
    MTLBlitCommandEncoder, MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder,
    MTLCommandQueue, MTLDevice, MTLDrawable, MTLPixelFormat, MTLSharedEvent, MTLStorageMode,
    MTLTexture, MTLTextureDescriptor, MTLTextureUsage,
};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};

use super::drawable::Frame;
use super::lock::Lock;
use super::{Shown, clock, events};
use crate::log;

/// A drawable texture's usage when no real drawable could be had to read
/// it from: what a layer with `framebufferOnly` NO gives.
pub(super) const FALLBACK_USAGE: MTLTextureUsage =
    MTLTextureUsage(MTLTextureUsage::RenderTarget.0 | MTLTextureUsage::ShaderRead.0);

/// One slot's texture and the event that orders its uses.
pub(super) struct Slot {
    pub(super) texture: Retained<ProtocolObject<dyn MTLTexture>>,
    pub(super) event: Retained<ProtocolObject<dyn MTLSharedEvent>>,
}

/// A slot's event, kept for the copy-out after its own.
struct Sent(Retained<ProtocolObject<dyn MTLSharedEvent>>);

// SAFETY: Metal's shared events may be used from any thread, and retain
// and release are thread-safe; it is reached only under the lock.
unsafe impl Send for Sent {}

/// One layer's frames in the order they are presented, held by each of them.
pub(super) struct Sequence {
    /// D3DMetal's presents on the layer, against the order copy-outs go in.
    pub(super) order: Order,
    /// The copy-out before the next one. D3DMetal's thread and the presenter
    /// both copy out.
    before: Lock<Before<Sent>>,
}

impl Sequence {
    pub(super) fn new() -> Self {
        Self {
            order: Order::new(),
            before: Lock::new(Before::new()),
        }
    }
}

/// Counts of what the copy-out did, for the trace.
pub(super) static COPIES: AtomicU64 = AtomicU64::new(0);
static STALE: Tally = Tally::new();
static NO_DRAWABLE: Tally = Tally::new();
static UNSIGNALED: Tally = Tally::new();
static SLOW: Tally = Tally::new();
/// Frames copied out after one D3DMetal presented later: never expected.
static OVERTAKEN: Tally = Tally::new();
static FAILED: Tally = Tally::new();

/// Says when `buffer`, pacing's own copy-out or discard of `frame`, fails on
/// the GPU, and frees the slot in its place: its frame is not shown, but
/// Metal signals nothing from a command buffer that failed, and the slot's
/// next frame and the copy-out after this one would wait for that until
/// Metal fails them too, and so on for every frame after them.
fn watch(buffer: &ProtocolObject<dyn MTLCommandBuffer>, frame: &Frame) {
    let (event, copied) = (frame.event.clone(), frame.used.copied());
    let failed = RcBlock::new(move |done: NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
        // SAFETY: Metal passes the command buffer that completed.
        let done = unsafe { done.as_ref() };
        if let Some(line) = failure(done.status(), done.error()) {
            log::count(&FAILED, format_args!("{line}"));
            free(&event, copied);
        }
    });
    // SAFETY: the handler takes the completed command buffer, as Metal
    // calls it, on a thread of its own, where the event it holds may be
    // used and released; the block is copied by the method.
    unsafe { buffer.addCompletedHandler(RcBlock::as_ptr(&failed)) };
}

/// Frees a slot from the CPU, where the GPU does not: its `event` brought to
/// `copied`. Its frame may still be rendering, so the slot's next render
/// could overlap it, but the slot is not lost.
fn free(event: &ProtocolObject<dyn MTLSharedEvent>, copied: u64) {
    event.setSignaledValue(copied);
}

/// What to say of a completed copy-out, with its `error`, when its
/// `status` says it failed.
fn failure(status: MTLCommandBufferStatus, error: Option<Retained<NSError>>) -> Option<String> {
    if status != MTLCommandBufferStatus::Error {
        return None;
    }
    let why = error.map_or_else(
        || "no error given".to_owned(),
        |e| format!("{} {} ({})", e.domain(), e.code(), e.localizedDescription()),
    );
    Some(format!("pacing: a copy-out failed on the GPU: {why}"))
}

/// The longest a copy-out's drawable may take to come before it is told:
/// a copy-out starts its lead before the vblank it is to make (about 1.7 ms
/// in traced runs), and a millisecond is a real part of that.
const SLOW_DRAWABLE: f64 = 0.001;

/// The layer's drawable size and format.
pub(super) fn shape_of(layer: &CAMetalLayer) -> Shape {
    let size = layer.drawableSize();
    Shape {
        width: size.width.max(0.0) as u32,
        height: size.height.max(0.0) as u32,
        format: layer.pixelFormat().0 as u64,
    }
}

/// Makes one slot of `shape` with `usage`: private storage, as D3DMetal
/// only renders into it and the copy-out only reads it.
fn slot(
    device: &ProtocolObject<dyn MTLDevice>,
    shape: Shape,
    usage: MTLTextureUsage,
) -> Option<Slot> {
    // SAFETY: a 2D descriptor of a drawable format and a size the layer
    // has, no mipmaps.
    let descriptor = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            MTLPixelFormat(shape.format as usize),
            shape.width as usize,
            shape.height as usize,
            false,
        )
    };
    descriptor.setStorageMode(MTLStorageMode::Private);
    descriptor.setUsage(usage);
    let texture = device.newTextureWithDescriptor(&descriptor)?;
    let event = device.newSharedEvent()?;
    Some(Slot { texture, event })
}

/// Makes or releases slots as a fit changed the ring; false when a texture
/// could not be made, and the slots are then left empty.
pub(super) fn apply(
    change: Change,
    slots: &mut Vec<Slot>,
    device: &ProtocolObject<dyn MTLDevice>,
    shape: Shape,
    usage: MTLTextureUsage,
) -> bool {
    let (keep, to) = match change {
        Change::Same => return true,
        Change::Rebuilt { slots: to } => (0, to),
        Change::Grown { from, to } => (from, to),
        Change::Shrunk { to, .. } => {
            slots.truncate(to);
            return true;
        }
    };
    slots.truncate(keep);
    for _ in keep..to {
        match slot(device, shape, usage) {
            Some(made) => slots.push(made),
            None => {
                slots.clear();
                return false;
            }
        }
    }
    true
}

/// Copies `frame` into a real drawable and presents it at once, to be shown
/// at `slot` when the presenter scheduled it. `ring` is the ring drawable's
/// address, for the events.
pub(super) fn copy_out(frame: &Frame, slot: Option<f64>, ring: *const c_void) {
    let layer = &*frame.layer;
    let now = shape_of(layer);
    if stale(frame.shape, now) {
        log::count(
            &STALE,
            format_args!(
                "pacing: a frame of {}x{} was not shown, the layer being {}x{} now",
                frame.shape.width, frame.shape.height, now.width, now.height
            ),
        );
        discard(frame);
        return;
    }
    let started = clock::now();
    let real = super::hook::real_drawable(layer);
    let waited = clock::now() - started;
    events::drawable(started + waited, waited);
    if waited > SLOW_DRAWABLE {
        log::count(
            &SLOW,
            format_args!(
                "pacing: a drawable took {:.2} ms to come; Core Animation had none free",
                waited * 1e3
            ),
        );
    }
    let Some(real) = real else {
        log::count(
            &NO_DRAWABLE,
            format_args!("pacing: no drawable for a frame; it was not shown"),
        );
        discard(frame);
        return;
    };
    let Some(buffer) = frame.queue.commandBuffer() else {
        discard(frame);
        return;
    };
    // Written before the real drawable's present, which a tracer of
    // presents logs after it.
    events::copied(
        clock::now(),
        ring,
        Retained::as_ptr(&real).cast(),
        frame.used.slot,
    );
    let (key, content) = (frame.key, frame.real_content());
    // Carried as an address: the drawable is only named, never reached.
    let named = ring as usize;
    // When the GPU was done, as `f64` bits; 0 until that is told, which is
    // before a frame that waits for another is shown.
    let ended = Arc::new(AtomicU64::new(0));
    let ready = Arc::clone(&ended);
    let handler = RcBlock::new(move |shown: NonNull<ProtocolObject<dyn MTLDrawable>>| {
        // SAFETY: Core Animation passes the drawable that was shown, whose
        // presentedTime is a CFTimeInterval.
        let at: f64 = unsafe { objc2::msg_send![shown.as_ref(), presentedTime] };
        let ready = f64::from_bits(ready.load(Ordering::Acquire));
        events::shown(named as *const c_void, at, ready);
        super::shown(Shown {
            key,
            at,
            slot,
            content,
            ready,
        });
    });
    // SAFETY: the handler takes the shown drawable, as Core Animation
    // calls it; the block is copied by the method.
    unsafe { real.addPresentedHandler(RcBlock::as_ptr(&handler)) };
    let event = ProtocolObject::from_ref(&*frame.event);
    if frame.signaled.load(Ordering::Acquire) {
        buffer.encodeWaitForEvent_value(event, frame.used.rendered());
    } else {
        log::count(
            &UNSIGNALED,
            format_args!(
                "pacing: a frame came without signalDrawable:; copied without waiting for it"
            ),
        );
    }
    let copied = frame.used.copied();
    let last = frame
        .sequence
        .before
        .lock()
        .copy(Sent(frame.event.clone()), copied);
    if let Some((Sent(last), value)) = last
        && unended(last.signaledValue(), value)
    {
        buffer.encodeWaitForEvent_value(ProtocolObject::from_ref(&*last), value);
    }
    if let Some(blit) = buffer.blitCommandEncoder() {
        // SAFETY: both textures have the layer's size and format, checked
        // above; the slot's is private, the drawable's a render target.
        unsafe { blit.copyFromTexture_toTexture(&frame.texture, &real.texture()) };
        blit.endEncoding();
    }
    buffer.encodeSignalEvent_value(event, copied);
    let number = frame.order.load(Ordering::Relaxed);
    if !frame.sequence.order.copied(number) {
        log::count(
            &OVERTAKEN,
            format_args!(
                "pacing: a frame was shown after one presented later; the picture stepped back"
            ),
        );
    }
    buffer.presentDrawable(ProtocolObject::from_ref(&*real));
    let completed = RcBlock::new(move |done: NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
        // SAFETY: Metal passes the command buffer that completed, whose
        // GPUEndTime is a CFTimeInterval.
        let end: f64 = unsafe { objc2::msg_send![done.as_ref(), GPUEndTime] };
        // 0: no GPU time was given; now is later than the end.
        let end = if end > 0.0 { end } else { clock::now() };
        ended.store(end.to_bits(), Ordering::Release);
        if let Some(slot) = slot {
            super::copied(key, lead::copy_time(started, waited, end), end, slot);
        }
    });
    // SAFETY: the handler takes the completed command buffer, as Metal calls
    // it; the block is copied by the method.
    unsafe { buffer.addCompletedHandler(RcBlock::as_ptr(&completed)) };
    if events::tracing() {
        trace_buffer(&buffer, ring);
    }
    watch(&buffer, frame);
    super::commits::own(|| buffer.commit());
    COPIES.fetch_add(1, Ordering::Relaxed);
    super::release(frame);
}

/// Tells the events when `buffer`, `ring`'s copy-out, is scheduled and
/// when it completes.
fn trace_buffer(buffer: &ProtocolObject<dyn MTLCommandBuffer>, ring: *const c_void) {
    // Carried as an address: the drawable is only named, never reached.
    let ring = ring as usize;
    let scheduled = RcBlock::new(move |_: NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
        events::scheduled(ring as *const c_void, clock::now());
    });
    let completed = RcBlock::new(move |done: NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
        // SAFETY: Metal passes the command buffer that completed, whose
        // GPUStartTime and GPUEndTime are CFTimeIntervals.
        let (start, end): (f64, f64) = unsafe {
            (
                objc2::msg_send![done.as_ref(), GPUStartTime],
                objc2::msg_send![done.as_ref(), GPUEndTime],
            )
        };
        events::completed(ring as *const c_void, start, end, clock::now());
    });
    // SAFETY: each handler takes the command buffer, as Metal calls it;
    // the blocks are copied by the methods.
    unsafe {
        buffer.addScheduledHandler(RcBlock::as_ptr(&scheduled));
        buffer.addCompletedHandler(RcBlock::as_ptr(&completed));
    }
}

/// Lets the slot go without showing its frame: a command buffer that waits
/// for the frame and signals the slot free.
pub(super) fn discard(frame: &Frame) {
    if let Some(buffer) = frame.queue.commandBuffer() {
        let event = ProtocolObject::from_ref(&*frame.event);
        if frame.signaled.load(Ordering::Acquire) {
            buffer.encodeWaitForEvent_value(event, frame.used.rendered());
        }
        buffer.encodeSignalEvent_value(event, frame.used.copied());
        watch(&buffer, frame);
        super::commits::own(|| buffer.commit());
    } else {
        free(&frame.event, frame.used.copied());
    }
    super::release(frame);
}

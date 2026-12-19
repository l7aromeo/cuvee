//! The ring's textures and events, and the copy-out: a frame copied from
//! its slot into a real drawable and presented at once.
//!
//! The copy-out is presented with plain `presentDrawable:`, never for a
//! time: Core Animation shows a drawable presented for a time one refresh
//! after the refresh asked for, whatever the time, while one presented at
//! once reaches the display at the next refresh. So a scheduled frame is
//! copied out shortly before its slot, by the lead its layer's copy-outs
//! have been measured to need ([`lead`](cuvee_d3dmetal::pacing::lead)):
//! each is timed from its drawable in hand to the GPU's end.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU64, Ordering};

use block2::RcBlock;
use cuvee_d3dmetal::pacing::lead;
use cuvee_d3dmetal::pacing::ring::{Change, Shape, stale};
use cuvee_d3dmetal::tally::Tally;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLBlitCommandEncoder, MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue, MTLDevice,
    MTLDrawable, MTLPixelFormat, MTLSharedEvent, MTLStorageMode, MTLTexture, MTLTextureDescriptor,
    MTLTextureUsage,
};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};

use super::drawable::Frame;
use super::{clock, events};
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

/// Counts of what the copy-out did, for the trace.
pub(super) static COPIES: AtomicU64 = AtomicU64::new(0);
static STALE: Tally = Tally::new();
static NO_DRAWABLE: Tally = Tally::new();
static UNSIGNALED: Tally = Tally::new();
static SLOW: Tally = Tally::new();
static DRAINED: Tally = Tally::new();
/// Frames presented to Core Animation and not yet shown or dropped: its
/// queue, for the events.
static QUEUED: AtomicU64 = AtomicU64::new(0);

/// The longest a copy-out's drawable may take to come before it is told:
/// a copy-out has half a refresh to reach its vblank (3.5 ms at 144 Hz,
/// 2.1 at 240), and a millisecond is a real part of that.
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

/// Copies `frame` into a real drawable and presents it at once, for the
/// refresh at `slot` when the presenter scheduled it. `ring` is the ring
/// drawable's address, for the events.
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
    if slot.is_some() {
        super::thread::waited(frame.key, started, waited);
    }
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
    let queued = QUEUED.fetch_add(1, Ordering::Relaxed);
    events::copied(
        clock::now(),
        ring,
        Retained::as_ptr(&real).cast(),
        frame.used.slot,
        queued,
    );
    let (key, content) = (frame.key, frame.real_content());
    let handler = RcBlock::new(move |shown: NonNull<ProtocolObject<dyn MTLDrawable>>| {
        // SAFETY: Core Animation passes the drawable that was shown, whose
        // presentedTime is a CFTimeInterval.
        let at: f64 = unsafe { objc2::msg_send![shown.as_ref(), presentedTime] };
        let _ = QUEUED.try_update(Ordering::Relaxed, Ordering::Relaxed, |q| {
            Some(q.saturating_sub(1))
        });
        super::shown(key, at, slot, content);
        if let Some(slot) = slot.filter(|_| at > 0.0) {
            super::thread::shown(key, started, at - slot);
        }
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
    if let Some(blit) = buffer.blitCommandEncoder() {
        // SAFETY: both textures have the layer's size and format, checked
        // above; the slot's is private, the drawable's a render target.
        unsafe { blit.copyFromTexture_toTexture(&frame.texture, &real.texture()) };
        blit.endEncoding();
    }
    buffer.encodeSignalEvent_value(event, frame.used.copied());
    buffer.presentDrawable(ProtocolObject::from_ref(&*real));
    if let Some(slot) = slot {
        let ended = RcBlock::new(move |done: NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
            // SAFETY: Metal passes the command buffer that completed, whose
            // GPUEndTime is a CFTimeInterval.
            let end: f64 = unsafe { objc2::msg_send![done.as_ref(), GPUEndTime] };
            // 0: no GPU time was given; now is later than the end.
            let end = if end > 0.0 { end } else { clock::now() };
            super::copied(key, lead::copy_time(started, waited, end), end, slot);
        });
        // SAFETY: the handler takes the completed command buffer, as Metal
        // calls it; the block is copied by the method.
        unsafe { buffer.addCompletedHandler(RcBlock::as_ptr(&ended)) };
    }
    if events::tracing() {
        trace_buffer(&buffer, ring);
    }
    buffer.commit();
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

/// Lets a scheduled frame go unshown, for the refresh at `slot`, so Core
/// Animation's backed-up queue drains by a refresh.
pub(super) fn drain(frame: &Frame, slot: f64) {
    log::count(
        &DRAINED,
        format_args!(
            "pacing: a frame was let go: Core Animation's queue was backed up, its frames shown a refresh late"
        ),
    );
    let key = frame.key;
    discard(frame);
    super::shown(key, 0.0, Some(slot), None);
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
        buffer.commit();
    } else {
        // Without a command buffer the event is set from the CPU; the
        // frame may still be rendering, so the next render of the slot
        // could overlap it, but the slot is not lost.
        frame.event.setSignaledValue(frame.used.copied());
    }
    super::release(frame);
}

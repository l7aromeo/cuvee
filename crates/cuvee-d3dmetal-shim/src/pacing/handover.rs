//! Which frame each of D3DMetal's presents shows
//! ([`cuvee_d3dmetal::pacing::handed`]), from what happens on D3DMetal's
//! Metal 4 queue: the interpolator's encodes ([`made`]), the copies out of
//! its outputs ([`watch`], which wraps the compute encoder's copy methods)
//! and the commits of the buffers that hold them ([`committed`]).
//!
//! The copy methods are called for every texture copy D3DMetal encodes, on
//! any of its threads. A copy out of a texture that is no interpolator
//! output is passed straight on, after a look at a few atomics; only a
//! copy out of an output, an encode or a commit with something waiting
//! takes the lock, for a few list operations.

use std::mem::transmute;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Once, OnceLock};

use cuvee_d3dmetal::pacing::handed::{Handed, Handovers, OUTPUTS};
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{msg_send, sel};
use objc2_metal::{MTLOrigin, MTLSize};

use super::lock::Lock;
use crate::log;

fn handovers() -> &'static Lock<Handovers> {
    static HANDOVERS: OnceLock<Lock<Handovers>> = OnceLock::new();
    HANDOVERS.get_or_init(|| Lock::new(Handovers::new()))
}

/// The interpolator's outputs, as [`Handovers`] remembers them (0: none),
/// for the copy methods to look at without the lock. A copy that reads a
/// place as it changes is of the texture that leaves or the one that
/// comes; [`Handovers::copied`] decides under the lock.
static KNOWN: [AtomicUsize; OUTPUTS] = [const { AtomicUsize::new(0) }; OUTPUTS];
/// Whether a buffer's encodes or copies wait for its commit: a commit
/// takes the lock only then.
static STAGED: AtomicBool = AtomicBool::new(false);
/// Batches begun, counted on D3DMetal's encode thread: the newest's number.
static BATCH: AtomicU64 = AtomicU64::new(0);

/// A batch begins, at its first interpolator encode: its number, which its
/// frames are told by.
pub(super) fn begun() -> u64 {
    BATCH.fetch_add(1, Ordering::Relaxed) + 1
}

/// The number of the newest batch begun, 0 before the first.
pub(super) fn newest() -> u64 {
    BATCH.load(Ordering::Relaxed)
}

/// The newest batch's generated frame `index` was encoded into `buffer`,
/// to be made into the texture `output`.
pub(super) fn made(buffer: *const AnyObject, output: *const AnyObject, index: u32) {
    let mut handovers = handovers().lock();
    handovers.encoded(buffer as usize, output as usize, newest(), index);
    let mut outputs = handovers.outputs();
    for known in &KNOWN {
        known.store(outputs.next().unwrap_or(0), Ordering::Relaxed);
    }
    STAGED.store(true, Ordering::Release);
}

/// A copy from `source` to `destination` is encoded by `encoder`.
fn copied(encoder: *mut AnyObject, source: *mut AnyObject, destination: *mut AnyObject) {
    let from = source as usize;
    if from == 0
        || !KNOWN
            .iter()
            .any(|known| known.load(Ordering::Relaxed) == from)
    {
        return;
    }
    // SAFETY: a Metal 4 command encoder, which the wrapped methods are
    // called on, answers the command buffer it encodes into.
    let Some(encoder) = (unsafe { encoder.as_ref() }) else {
        return;
    };
    // SAFETY: as above; the buffer is only named, never reached.
    let buffer: *mut AnyObject = unsafe { msg_send![encoder, commandBuffer] };
    if handovers()
        .lock()
        .copied(buffer as usize, from, destination as usize)
    {
        STAGED.store(true, Ordering::Release);
    }
}

/// D3DMetal committed `buffers`, in this order.
pub(super) fn committed(buffers: &[*const AnyObject]) {
    if !STAGED.load(Ordering::Acquire) {
        return;
    }
    let mut handovers = handovers().lock();
    handovers.committed(buffers.iter().map(|buffer| *buffer as usize));
    STAGED.store(handovers.staged(), Ordering::Release);
}

/// At one of D3DMetal's presents: the frame it shows, if it was handed
/// over, and how many hand-overs before it no present here took.
pub(super) fn take() -> (Option<Handed>, usize) {
    handovers().lock().take()
}

/// Hands frame `index`, None for the real one, of the batch `older` before
/// the newest over, as its encode, the copy out of its output and their
/// commit do. Buffers and textures are only named, so none need be there.
#[cfg(test)]
#[allow(
    dead_code,
    reason = "for tests/pacing.rs, which builds pacing on its own; the library's tests do not call it"
)]
pub(super) fn hand(older: u64, index: Option<u32>) {
    const BUFFER: usize = 1;
    const OUTPUT: usize = 2;
    const SCREEN: usize = 3;
    let mut handovers = handovers().lock();
    if let Some(index) = index {
        handovers.encoded(BUFFER, OUTPUT, newest() - older, index);
    }
    handovers.copied(BUFFER, OUTPUT, SCREEN);
    handovers.committed([BUFFER]);
}

/// Frame generation stopped.
pub(super) fn ended() {
    let mut handovers = handovers().lock();
    handovers.ended();
    STAGED.store(false, Ordering::Release);
}

type Region = unsafe extern "C-unwind" fn(
    *mut AnyObject,
    Sel,
    *mut AnyObject,
    usize,
    usize,
    MTLOrigin,
    MTLSize,
    *mut AnyObject,
    usize,
    usize,
    MTLOrigin,
);
type Slices = unsafe extern "C-unwind" fn(
    *mut AnyObject,
    Sel,
    *mut AnyObject,
    usize,
    usize,
    *mut AnyObject,
    usize,
    usize,
    usize,
    usize,
);
type Whole = unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject);

/// The original implementations of the three copy methods.
static REGION: OnceLock<Imp> = OnceLock::new();
static SLICES: OnceLock<Imp> = OnceLock::new();
static WHOLE: OnceLock<Imp> = OnceLock::new();

/// The wrapped `copyFromTexture:sourceSlice:sourceLevel:sourceOrigin:
/// sourceSize:toTexture:destinationSlice:destinationLevel:
/// destinationOrigin:`.
unsafe extern "C-unwind" fn region(
    encoder: *mut AnyObject,
    selector: Sel,
    source: *mut AnyObject,
    slice: usize,
    level: usize,
    origin: MTLOrigin,
    size: MTLSize,
    destination: *mut AnyObject,
    to_slice: usize,
    to_level: usize,
    to_origin: MTLOrigin,
) {
    copied(encoder, source, destination);
    if let Some(original) = REGION.get() {
        // SAFETY: the method's original implementation, of this type (see
        // `wrap`), given the caller's arguments.
        unsafe {
            transmute::<Imp, Region>(*original)(
                encoder,
                selector,
                source,
                slice,
                level,
                origin,
                size,
                destination,
                to_slice,
                to_level,
                to_origin,
            );
        }
    }
}

/// The wrapped `copyFromTexture:sourceSlice:sourceLevel:toTexture:
/// destinationSlice:destinationLevel:sliceCount:levelCount:`.
unsafe extern "C-unwind" fn slices(
    encoder: *mut AnyObject,
    selector: Sel,
    source: *mut AnyObject,
    slice: usize,
    level: usize,
    destination: *mut AnyObject,
    to_slice: usize,
    to_level: usize,
    slice_count: usize,
    level_count: usize,
) {
    copied(encoder, source, destination);
    if let Some(original) = SLICES.get() {
        // SAFETY: as in `region`.
        unsafe {
            transmute::<Imp, Slices>(*original)(
                encoder,
                selector,
                source,
                slice,
                level,
                destination,
                to_slice,
                to_level,
                slice_count,
                level_count,
            );
        }
    }
}

/// The wrapped `copyFromTexture:toTexture:`.
unsafe extern "C-unwind" fn whole(
    encoder: *mut AnyObject,
    selector: Sel,
    source: *mut AnyObject,
    destination: *mut AnyObject,
) {
    copied(encoder, source, destination);
    if let Some(original) = WHOLE.get() {
        // SAFETY: as in `region`.
        unsafe { transmute::<Imp, Whole>(*original)(encoder, selector, source, destination) };
    }
}

/// Wraps the texture copy methods of `class`, the class of D3DMetal's
/// Metal 4 compute encoders, once; says what was wrapped. `class` comes
/// from an encoder of a command buffer of D3DMetal's.
pub(super) fn watch(class: &AnyClass) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: each wrapper takes what its method takes (Metal's
        // MTL4ComputeCommandEncoder) and calls the original with the same
        // arguments.
        let wrappers: [(Sel, &OnceLock<Imp>, Imp); 3] = unsafe {
            [
                (
                    sel!(copyFromTexture:sourceSlice:sourceLevel:sourceOrigin:sourceSize:toTexture:destinationSlice:destinationLevel:destinationOrigin:),
                    &REGION,
                    transmute::<Region, Imp>(region),
                ),
                (
                    sel!(copyFromTexture:sourceSlice:sourceLevel:toTexture:destinationSlice:destinationLevel:sliceCount:levelCount:),
                    &SLICES,
                    transmute::<Slices, Imp>(slices),
                ),
                (
                    sel!(copyFromTexture:toTexture:),
                    &WHOLE,
                    transmute::<Whole, Imp>(whole),
                ),
            ]
        };
        let mut wrapped = 0;
        for (selector, original, wrapper) in wrappers {
            let Some(method) = class.instance_method(selector) else {
                continue;
            };
            // The original is kept before the wrapper can be called.
            let _ = original.set(method.implementation());
            // SAFETY: as above.
            unsafe { method.set_implementation(wrapper) };
            wrapped += 1;
        }
        log::say(format_args!(
            "pacing: the frames D3DMetal presents are told from {wrapped} copy methods of {}",
            class.name().to_string_lossy()
        ));
    });
}

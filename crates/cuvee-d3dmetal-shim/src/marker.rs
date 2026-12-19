//! The frame generator's marker: a number the GPU writes into shared
//! memory once the work encoded before it is done, so that the CPU can tell
//! when a generator's resources are no longer in use. Metal 4 command
//! buffers neither keep what they use alive nor report their completion to
//! anyone but the queue's owner, D3DMetal.
//!
//! Each value is copied on the GPU from a slot of a small ring the CPU
//! fills, after a barrier on everything encoded before it.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTL4CommandEncoder, MTL4ComputeCommandEncoder, MTL4VisibilityOptions, MTLBuffer, MTLDevice,
    MTLResidencySet, MTLResidencySetDescriptor, MTLResourceOptions, MTLStages,
};

use crate::generator::{Failure, Object};

/// Values that may be on their way to the marker at once. A slot is filled
/// again `SLOTS` values later; the layer writes a few values per real frame
/// and D3DMetal keeps at most three frames in flight, so the GPU has copied
/// a slot long before it is filled again.
const SLOTS: usize = 64;
/// Bytes of one value.
const VALUE: usize = size_of::<u64>();
/// How often [`Marker::wait`] looks again.
const POLL: Duration = Duration::from_millis(1);

pub(crate) struct Marker {
    /// The ring of values the GPU copies from.
    values: Object<dyn MTLBuffer>,
    /// The value the GPU copied last.
    marker: Object<dyn MTLBuffer>,
    residency: Object<dyn MTLResidencySet>,
}

impl Marker {
    pub(crate) fn new(device: &ProtocolObject<dyn MTLDevice>) -> Result<Self, Failure> {
        let shared = |length: usize, what: &str| {
            device
                .newBufferWithLength_options(length, MTLResourceOptions::StorageModeShared)
                .ok_or_else(|| Failure::Metal(format!("no {what}")))
        };
        let values = shared(SLOTS * VALUE, "marker values")?;
        let marker = shared(VALUE, "marker")?;
        let residency = device
            .newResidencySetWithDescriptor_error(&MTLResidencySetDescriptor::new())
            .map_err(|e| Failure::Metal(format!("the marker's residency set: {e}")))?;
        residency.addAllocation(ProtocolObject::from_ref(&*values));
        residency.addAllocation(ProtocolObject::from_ref(&*marker));
        residency.commit();
        residency.requestResidency();
        Ok(Self {
            values,
            marker,
            residency,
        })
    }

    /// What every command buffer it writes in must use.
    pub(crate) fn residency(&self) -> &ProtocolObject<dyn MTLResidencySet> {
        &self.residency
    }

    /// Encodes the write of `value` once everything encoded before it in
    /// `encoder` is done.
    pub(crate) fn write(
        &self,
        encoder: &ProtocolObject<dyn MTL4ComputeCommandEncoder>,
        value: u64,
    ) {
        let offset = (value as usize % SLOTS) * VALUE;
        let contents: NonNull<c_void> = self.values.contents();
        // SAFETY: the buffer is shared and SLOTS values long; `offset` is a
        // slot's start, aligned to a value. The GPU last read this slot
        // SLOTS values ago, long done (see SLOTS).
        unsafe {
            contents
                .as_ptr()
                .cast::<u8>()
                .add(offset)
                .cast::<u64>()
                .write_volatile(value);
        }
        encoder.barrierAfterEncoderStages_beforeEncoderStages_visibilityOptions(
            MTLStages::Dispatch | MTLStages::Blit,
            MTLStages::Blit,
            MTL4VisibilityOptions::Device,
        );
        // SAFETY: both buffers live in `self`, and the ranges are within
        // them: one value at a slot of the ring, into the marker's only one.
        unsafe {
            encoder.copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size(
                &self.values,
                offset,
                &self.marker,
                0,
                VALUE,
            );
        }
    }

    /// The value the GPU wrote last; 0 before the first.
    pub(crate) fn read(&self) -> u64 {
        let contents: NonNull<c_void> = self.marker.contents();
        // SAFETY: the buffer is shared and one aligned value long; the GPU
        // writes it whole.
        unsafe { contents.as_ptr().cast::<u64>().read_volatile() }
    }

    /// Waits until the marker reaches `value` or `timeout` passes.
    pub(crate) fn wait(&self, value: u64, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if self.read() >= value {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(POLL);
        }
    }
}

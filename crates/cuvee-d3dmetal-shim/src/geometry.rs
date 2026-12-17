//! The two calls that carry geometry: passed on to D3DMetal without
//! micromaps.

use std::collections::TryReserveError;
use std::ffi::c_void;
use std::slice;

use cuvee_d3dmetal::geometry::{GEOMETRY_LEN, Geometry, KIND_LEN, Listing, Plain, read_len};
use cuvee_d3dmetal::nvapi::{
    BuildDesc, BuildInputs, BuildParams, Call, PrebuildParams, Refusal, Status, check_version,
};
use cuvee_d3dmetal::tally::Tallies;

use crate::{apple, log};

/// What is answered when there is no memory for the copy.
const NO_MEMORY: Refusal = Refusal::new(Status::ERROR, "no memory");

/// What is answered without D3DMetal's calls, which no game gets to see: it
/// is given these functions only where they were found.
const NO_CALLS: Refusal = Refusal::new(Status::ERROR, "D3DMetal has no such call");

windows! {
    /// Builds an acceleration structure.
    ///
    /// # Safety
    ///
    /// As for NVAPI's `D3D12_BuildRaytracingAccelerationStructureEx`.
    pub(crate) fn build(list: *mut c_void, params: *const BuildParams) -> Status {
        let Some(calls) = apple::calls() else {
            return log::refuse(Call::Build, NO_CALLS);
        };
        // SAFETY: the game's own arguments, as NVAPI defines them. What the
        // changed ones point at lives until the call returns, and D3DMetal
        // reads it during the call alone.
        unsafe {
            let Some(known) = known(Call::Build, params) else {
                return (calls.build)(list, params);
            };
            let Some(desc) = known.desc.as_ref() else {
                return (calls.build)(list, params);
            };
            match plain(Call::Build, &desc.inputs) {
                Ok(None) => (calls.build)(list, params),
                Ok(Some(plain)) => {
                    let desc = BuildDesc { inputs: *plain.inputs(), ..*desc };
                    let changed = BuildParams { desc: &desc, ..*known };
                    (calls.build)(list, &changed)
                }
                Err(_) => log::refuse(Call::Build, NO_MEMORY),
            }
        }
    }
}

windows! {
    /// Says how large an acceleration structure gets.
    ///
    /// # Safety
    ///
    /// As for NVAPI's
    /// `D3D12_GetRaytracingAccelerationStructurePrebuildInfoEx`.
    pub(crate) fn prebuild(device: *mut c_void, params: *mut PrebuildParams) -> Status {
        let Some(calls) = apple::calls() else {
            return log::refuse(Call::Prebuild, NO_CALLS);
        };
        // SAFETY: as for `build`. The answer goes where the game's own
        // parameters say, which the changed ones keep.
        unsafe {
            let Some(known) = known(Call::Prebuild, params) else {
                return (calls.prebuild)(device, params);
            };
            let Some(inputs) = known.inputs.as_ref() else {
                return (calls.prebuild)(device, params);
            };
            match plain(Call::Prebuild, inputs) {
                Ok(None) => (calls.prebuild)(device, params),
                Ok(Some(plain)) => {
                    let mut changed = PrebuildParams { inputs: plain.inputs(), ..*known };
                    (calls.prebuild)(device, &mut changed)
                }
                Err(_) => log::refuse(Call::Prebuild, NO_MEMORY),
            }
        }
    }
}

/// The parameters of `call`, when they are of the version the library knows;
/// D3DMetal answers for any other.
///
/// # Safety
///
/// `params` is null or points at parameters that start with their version,
/// which stay as they are for `'a`.
unsafe fn known<'a, T>(call: Call, params: *const T) -> Option<&'a T> {
    if params.is_null() {
        return None;
    }
    // SAFETY: not null, so the contract holds: a version is there.
    let version = unsafe { params.cast::<u32>().read() };
    if check_version::<T>(version).is_err() {
        static UNKNOWN: Tallies = Tallies::new();
        log::count(
            UNKNOWN.of(call),
            format_args!("{}: version {version:#x} passed on unread", call.name()),
        );
        return None;
    }
    // SAFETY: the version says that the whole of T is there.
    Some(unsafe { &*params })
}

/// The inputs of `call` without micromaps; `None` when they have none.
///
/// # Safety
///
/// `inputs` describes geometries as NVAPI defines it.
unsafe fn plain(call: Call, inputs: &BuildInputs) -> Result<Option<Plain>, TryReserveError> {
    let Some(listing) = Listing::of(inputs) else {
        return Ok(None);
    };
    let made = match listing {
        Listing::Array { step } => {
            let first = inputs.geometries.cast::<u8>();
            let geometries = (0..inputs.count as usize).map(|index| {
                // SAFETY: the game lists `count` geometries of `step` bytes,
                // one after another.
                let (at, bytes) = unsafe {
                    let at = first.add(index * step);
                    (at, slice::from_raw_parts(at, step.min(GEOMETRY_LEN)))
                };
                Geometry {
                    at: at.cast(),
                    bytes,
                }
            });
            Plain::new(inputs, listing, geometries)?
        }
        Listing::Pointers => {
            let pointers = inputs.geometries.cast::<*const c_void>();
            let geometries = (0..inputs.count as usize).map(|index| {
                // SAFETY: the game lists `count` pointers, each null or to a
                // geometry. Its type comes first and says how much there is.
                unsafe {
                    let at = pointers.add(index).read();
                    let bytes = if at.is_null() {
                        &[][..]
                    } else {
                        let mut kind = [0; KIND_LEN];
                        at.cast::<u8>()
                            .copy_to_nonoverlapping(kind.as_mut_ptr(), KIND_LEN);
                        slice::from_raw_parts(at.cast(), read_len(u32::from_le_bytes(kind)))
                    };
                    Geometry { at, bytes }
                }
            });
            Plain::new(inputs, listing, geometries)?
        }
    };
    if let Some(plain) = &made {
        tell(call, inputs.count, plain);
    }
    Ok(made)
}

/// Says what was changed, now and then.
fn tell(call: Call, count: u32, plain: &Plain) {
    static CHANGED: Tallies = Tallies::new();
    static OPAQUE: Tallies = Tallies::new();
    let found = plain.found();
    log::count(
        CHANGED.of(call),
        format_args!(
            "{}: {} of {count} geometries went on as plain triangles, {} had a micromap",
            call.name(),
            found.changed,
            found.with_micromap
        ),
    );
    if found.opaque > 0 {
        log::count(
            OPAQUE.of(call),
            format_args!(
                "{}: {} opaque geometries had a micromap: what it made see-through turns solid",
                call.name(),
                found.opaque
            ),
        );
    }
}

//! Passing geometry that has micromaps on as plain triangles.
//!
//! The game lists the geometries of an acceleration structure either one
//! after another, at a step it chooses, or as a list of pointers. Geometry
//! with a micromap starts with the same fields as plain triangles, so a copy
//! of those fields with the other type says the same without the micromap,
//! unless the geometry is opaque (see [`Found::opaque`]).
//!
//! The build's flags go on as the game gave them. NVAPI adds three for
//! micromaps, 0x40, 0x80 and 0x100, and D3DMetal ignores them: sizes, rays
//! and later updates are the same with and without.

#[cfg(test)]
mod tests;

use std::collections::TryReserveError;
use std::ffi::c_void;

use crate::nvapi::BuildInputs;

/// `D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL`: the one that
/// holds geometry; the other holds instances of such structures.
const BOTTOM_LEVEL: u32 = 1;

/// `D3D12_ELEMENTS_LAYOUT`: the geometries one after another, or pointers to
/// them.
const LAYOUT_ARRAY: u32 = 0;
const LAYOUT_POINTERS: u32 = 1;

/// `NVAPI_D3D12_RAYTRACING_GEOMETRY_TYPE_EX`: plain triangles, and triangles
/// with a micromap.
const TRIANGLES: u32 = 0;
const OMM_TRIANGLES: u32 = 2;

/// `D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE`.
const OPAQUE: u32 = 1;

/// The bytes of `NVAPI_D3D12_RAYTRACING_GEOMETRY_DESC_EX`: the step D3DMetal
/// takes from one geometry to the next, whatever step the game gives.
pub const GEOMETRY_LEN: usize = 0xa8;

/// The bytes of a geometry that has a micromap.
pub const OMM_LEN: usize = 0x68;

/// The bytes of a geometry's type, which comes first.
pub const KIND_LEN: usize = 4;

/// Where a geometry has its flags and, after its triangles, the micromap's
/// index buffer and array: the fields read besides the type.
const FLAGS_AT: usize = 4;
const TRIANGLES_END: usize = 0x38;
const OMM_INDICES_AT: usize = 0x38;
const OMM_ARRAY_AT: usize = 0x50;

/// How the game lists its geometries, where they may have micromaps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listing {
    /// One after another, this many bytes apart.
    Array { step: usize },
    /// Pointers to them.
    Pointers,
}

impl Listing {
    /// The listing of `inputs`; `None` when no geometry in it can have a
    /// micromap, or when it is not a layout this library knows.
    #[must_use]
    pub fn of(inputs: &BuildInputs) -> Option<Self> {
        if inputs.kind != BOTTOM_LEVEL || inputs.count == 0 || inputs.geometries.is_null() {
            return None;
        }
        match inputs.layout {
            // A shorter step leaves no room for a micromap.
            LAYOUT_ARRAY if inputs.stride as usize >= OMM_LEN => Some(Self::Array {
                step: inputs.stride as usize,
            }),
            LAYOUT_POINTERS => Some(Self::Pointers),
            _ => None,
        }
    }
}

/// How many bytes of a geometry of type `kind`, found through a pointer, are
/// read: all of one with a micromap, and the type alone of any other, which
/// may be shorter and goes on as it is.
#[must_use]
pub fn read_len(kind: u32) -> usize {
    if kind == OMM_TRIANGLES {
        OMM_LEN
    } else {
        KIND_LEN
    }
}

/// A geometry of the game's: where it is, and its first bytes. A null
/// pointer in a list has none.
#[derive(Clone, Copy, Debug)]
pub struct Geometry<'a> {
    pub at: *const c_void,
    pub bytes: &'a [u8],
}

impl Geometry<'_> {
    /// The bytes, when the geometry has a micromap's type.
    fn with_micromap(&self) -> Option<&[u8; OMM_LEN]> {
        let bytes = self.bytes.first_chunk()?;
        (number(bytes, 0) == OMM_TRIANGLES).then_some(bytes)
    }
}

/// The 32 bits at `at`.
fn number(bytes: &[u8; OMM_LEN], at: usize) -> u32 {
    let mut value = [0; 4];
    value.copy_from_slice(&bytes[at..at + 4]);
    u32::from_le_bytes(value)
}

/// What was found in one structure, for the log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// Geometries of the micromap type.
    pub changed: usize,
    /// Those that bring a micromap along.
    pub with_micromap: usize,
    /// Those of them that are opaque besides: what their micromap makes
    /// see-through turns solid without it.
    pub opaque: usize,
}

/// A geometry as D3DMetal reads it.
#[derive(Clone, Copy, Debug)]
#[repr(C, align(8))]
struct Copied([u8; GEOMETRY_LEN]);

/// The game's inputs without micromaps, with the memory they refer to.
#[derive(Debug)]
pub struct Plain {
    inputs: BuildInputs,
    /// What `inputs` points at, in one or in both of these.
    _copies: Vec<Copied>,
    _pointers: Vec<*const c_void>,
    found: Found,
}

impl Plain {
    /// `inputs`, whose geometries are `geometries` listed as `listing`,
    /// without micromaps. `None` when there are none, so that the game's
    /// own inputs stand.
    ///
    /// # Errors
    ///
    /// When there is no memory for the copy.
    pub fn new<'a>(
        inputs: &BuildInputs,
        listing: Listing,
        geometries: impl Iterator<Item = Geometry<'a>> + Clone,
    ) -> Result<Option<Self>, TryReserveError> {
        let mut found = Found::default();
        for geometry in geometries.clone() {
            let Some(bytes) = geometry.with_micromap() else {
                continue;
            };
            let brings = [OMM_INDICES_AT, OMM_ARRAY_AT]
                .into_iter()
                .any(|at| bytes[at..at + 8] != [0; 8]);
            found.changed += 1;
            found.with_micromap += usize::from(brings);
            found.opaque += usize::from(brings && number(bytes, FLAGS_AT) & OPAQUE != 0);
        }
        if found.changed == 0 {
            return Ok(None);
        }
        let mut copies = Vec::new();
        let mut pointers = Vec::new();
        let mut inputs = *inputs;
        match listing {
            Listing::Array { .. } => {
                copies.try_reserve_exact(inputs.count as usize)?;
                copies.extend(geometries.map(|geometry| match geometry.with_micromap() {
                    Some(bytes) => plain(bytes),
                    None => copy(geometry.bytes),
                }));
                inputs.stride = GEOMETRY_LEN as u32;
                inputs.geometries = copies.as_ptr().cast();
            }
            Listing::Pointers => {
                copies.try_reserve_exact(found.changed)?;
                copies.extend(
                    geometries
                        .clone()
                        .filter_map(|geometry| geometry.with_micromap().map(plain)),
                );
                pointers.try_reserve_exact(inputs.count as usize)?;
                let mut copied = copies.iter();
                pointers.extend(geometries.map(|geometry| {
                    match geometry.with_micromap().and_then(|_| copied.next()) {
                        Some(copy) => std::ptr::from_ref(copy).cast(),
                        None => geometry.at,
                    }
                }));
                inputs.geometries = pointers.as_ptr().cast();
            }
        }
        Ok(Some(Self {
            inputs,
            _copies: copies,
            _pointers: pointers,
            found,
        }))
    }

    /// The inputs to pass on, good for as long as this is kept. D3DMetal
    /// reads them during the call alone.
    #[must_use]
    pub fn inputs(&self) -> &BuildInputs {
        &self.inputs
    }

    #[must_use]
    pub fn found(&self) -> Found {
        self.found
    }
}

/// The geometry as plain triangles: the same flags and triangles, and no
/// micromap.
fn plain(bytes: &[u8; OMM_LEN]) -> Copied {
    let mut copied = copy(&bytes[..TRIANGLES_END]);
    copied.0[..KIND_LEN].copy_from_slice(&TRIANGLES.to_le_bytes());
    copied
}

/// The geometry as it is, with zeros after what the game gives.
fn copy(bytes: &[u8]) -> Copied {
    let mut copied = Copied([0; GEOMETRY_LEN]);
    let len = bytes.len().min(GEOMETRY_LEN);
    copied.0[..len].copy_from_slice(&bytes[..len]);
    copied
}

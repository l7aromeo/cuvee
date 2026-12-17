//! Accepting the arrays that hold micromaps without building them.
//!
//! A game asks how large an array gets, has it built, and then asks for its
//! finished size, perhaps to copy it into a smaller place. Nothing ever
//! reads an array, as the geometry goes on without micromaps. The size asked
//! for first is the real one, so a game that checks it sees what it expects;
//! the finished size is the smallest there is, so a copy made by it stays
//! inside both places.

#[cfg(test)]
mod tests;

use crate::nvapi::{
    ArrayPrebuildInfo, GpuAddress, Refusal, Report, Status, UsageCount, WriteImmediate,
};

/// `NVAPI_D3D12_RAYTRACING_OPACITY_MICROMAP_ARRAY_BYTE_ALIGNMENT`.
const ARRAY_ALIGNMENT: u64 = 256;

/// The smallest array: what a build is said to need as scratch memory, and
/// what a finished array is said to take. The size query never answers less.
pub const SMALLEST_ARRAY: u64 = ARRAY_ALIGNMENT;

/// The bytes of `NVAPI_D3D12_RAYTRACING_OPACITY_MICROMAP_DESC`, one for each
/// micromap.
const DESC_LEN: u64 = 8;

/// `NVAPI_D3D12_RAYTRACING_OPACITY_MICROMAP_FORMAT`: one bit for each small
/// triangle, or two. The value is the number of bits.
const FORMATS: std::ops::RangeInclusive<u32> = 1..=2;

/// `NVAPI_D3D12_RAYTRACING_OPACITY_MICROMAP_OC1_MAX_SUBDIVISION_LEVEL`. Each
/// level splits a triangle into four.
const MOST_SUBDIVISION: u32 = 12;

/// `NVAPI_D3D12_RAYTRACING_OPACITY_MICROMAP_ARRAY_POSTBUILD_INFO_CURRENT_SIZE`:
/// the one report there is.
const CURRENT_SIZE: u32 = 0;

/// The place of `WriteBufferImmediate` among the methods of
/// `ID3D12GraphicsCommandList2`.
pub const WRITE_BUFFER_IMMEDIATE: usize = 66;

/// What the size query answers for an array of `groups`.
///
/// # Errors
///
/// When a group has a format or subdivision NVAPI does not define, or the
/// array is larger than 64 bits count.
pub fn array_size(groups: &[UsageCount]) -> Result<ArrayPrebuildInfo, Refusal> {
    const UNKNOWN: Refusal = Refusal::new(
        Status::INVALID_ARGUMENT,
        "unknown format or subdivision, or too large",
    );
    let bytes = groups
        .iter()
        .try_fold(0_u64, |sum, group| sum.checked_add(group_size(group)?))
        .and_then(|bytes| bytes.checked_next_multiple_of(ARRAY_ALIGNMENT))
        .ok_or(UNKNOWN)?;
    Ok(ArrayPrebuildInfo {
        result_size: bytes.max(SMALLEST_ARRAY),
        scratch_size: SMALLEST_ARRAY,
    })
}

/// The bytes of a group's micromaps with their descriptions.
fn group_size(group: &UsageCount) -> Option<u64> {
    if !FORMATS.contains(&group.format) || group.subdivision > MOST_SUBDIVISION {
        return None;
    }
    let triangles = 1_u64 << (2 * group.subdivision);
    let micromap = (triangles * u64::from(group.format)).div_ceil(u64::from(u8::BITS));
    u64::from(group.count).checked_mul(micromap + DESC_LEN)
}

/// Checks that each of `reports` asks for the size, which is all the library
/// can tell.
///
/// # Errors
///
/// When one asks for anything else.
pub fn check_reports(reports: &[Report]) -> Result<(), Refusal> {
    const UNKNOWN: Refusal = Refusal::new(Status::INVALID_ARGUMENT, "unknown kind of size report");
    reports
        .iter()
        .all(|report| report.kind == CURRENT_SIZE)
        .then_some(())
        .ok_or(UNKNOWN)
}

/// What the GPU writes to say at `dest` how large a finished array is: 64
/// bits, as two writes of 32. The game reads it from a buffer in the order
/// of its command list, so the GPU has to write it there.
#[must_use]
pub fn finished_size(dest: GpuAddress) -> [WriteImmediate; 2] {
    const HALF: usize = size_of::<u32>();
    let bytes = SMALLEST_ARRAY.to_le_bytes();
    let halves = bytes.as_chunks::<HALF>().0;
    std::array::from_fn(|index| WriteImmediate {
        dest: dest.wrapping_add((index * HALF) as GpuAddress),
        value: u32::from_le_bytes(halves[index]),
        pad: 0,
    })
}

/// Where the size of array number `index` goes when the first one's goes to
/// `dest`.
#[must_use]
pub fn size_at(dest: GpuAddress, index: u32) -> GpuAddress {
    dest.wrapping_add(u64::from(index) * u64::from(u64::BITS / u8::BITS))
}

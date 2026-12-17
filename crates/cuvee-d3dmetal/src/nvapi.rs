//! The NVAPI calls the library answers and the structures they take, laid
//! out as NVIDIA's `nvapi.h` has them for 64-bit programs.

#[cfg(test)]
mod tests;

use std::ffi::c_void;

/// An address on the GPU.
pub type GpuAddress = u64;

/// What an NVAPI call answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct Status(pub i32);

impl Status {
    pub const OK: Self = Self(0);
    pub const ERROR: Self = Self(-1);
    pub const INVALID_ARGUMENT: Self = Self(-5);
    pub const INCOMPATIBLE_STRUCT_VERSION: Self = Self(-9);
    pub const INVALID_POINTER: Self = Self(-14);
    pub const INVALID_COMBINATION: Self = Self(-103);
}

/// A call the library refuses: what it answers, and why, for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub status: Status,
    pub why: &'static str,
}

impl Refusal {
    #[must_use]
    pub const fn new(status: Status, why: &'static str) -> Self {
        Self { status, why }
    }

    /// For a pointer the call needs and did not get.
    #[must_use]
    pub const fn missing(why: &'static str) -> Self {
        Self::new(Status::INVALID_POINTER, why)
    }
}

/// The calls the library answers, by the id a game looks them up with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    /// `D3D12_BuildRaytracingAccelerationStructureEx`.
    Build,
    /// `D3D12_GetRaytracingAccelerationStructurePrebuildInfoEx`.
    Prebuild,
    /// `D3D12_GetRaytracingOpacityMicromapArrayPrebuildInfo`.
    ArrayPrebuild,
    /// `D3D12_BuildRaytracingOpacityMicromapArray`.
    ArrayBuild,
    /// `D3D12_RelocateRaytracingOpacityMicromapArray`.
    ArrayRelocate,
    /// `D3D12_EmitRaytracingOpacityMicromapArrayPostbuildInfo`.
    ArrayPostbuild,
}

impl Call {
    pub const ALL: [Self; 6] = [
        Self::Build,
        Self::Prebuild,
        Self::ArrayPrebuild,
        Self::ArrayBuild,
        Self::ArrayRelocate,
        Self::ArrayPostbuild,
    ];

    /// The id `nvapi_QueryInterface` finds the call by.
    #[must_use]
    pub const fn id(self) -> u32 {
        match self {
            Self::Build => 0xe24e_ad45,
            Self::Prebuild => 0x8d02_5b77,
            Self::ArrayPrebuild => 0x4726_d180,
            Self::ArrayBuild => 0x814f_8d11,
            Self::ArrayRelocate => 0x0425_c538,
            Self::ArrayPostbuild => 0x1d9a_39b6,
        }
    }

    /// The call a game looks up with `id`; `None` for one that is Apple's.
    #[must_use]
    pub fn with_id(id: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|call| call.id() == id)
    }

    /// The call in a few words, for the log.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Build => "acceleration structure build",
            Self::Prebuild => "acceleration structure size query",
            Self::ArrayPrebuild => "micromap array size query",
            Self::ArrayBuild => "micromap array build",
            Self::ArrayRelocate => "micromap array relocation",
            Self::ArrayPostbuild => "micromap array size report",
        }
    }

    /// Whether a D3DMetal without micromaps answers the call itself.
    const fn is_apples(self) -> bool {
        matches!(self, Self::Build | Self::Prebuild)
    }
}

/// Whether D3DMetal needs the library: it answers the two calls that carry
/// geometry and none of those for micromap arrays. One that answers those
/// too knows micromaps itself, and any other answer is a D3DMetal this
/// library does not know; both are left alone. `answers` says whether
/// D3DMetal has a function for a call.
#[must_use]
pub fn needed(answers: impl Fn(Call) -> bool) -> bool {
    Call::ALL
        .into_iter()
        .all(|call| answers(call) == call.is_apples())
}

/// The version NVAPI gives the first revision of structure `T`: its size in
/// the low half and the revision in the high half.
#[must_use]
pub const fn version<T>() -> u32 {
    size_of::<T>() as u32 + (1 << 16)
}

/// Checks that `version`, which every call's parameters start with, is the
/// one of `T`. Nothing else in them may be read before.
///
/// # Errors
///
/// When it is another.
pub fn check_version<T>(version: u32) -> Result<(), Refusal> {
    if version == self::version::<T>() {
        Ok(())
    } else {
        Err(Refusal::new(
            Status::INCOMPATIBLE_STRUCT_VERSION,
            "unknown version",
        ))
    }
}

/// `NVAPI_D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_EX`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct BuildInputs {
    pub kind: u32,
    pub flags: u32,
    pub count: u32,
    pub layout: u32,
    pub stride: u32,
    pub pad: u32,
    pub geometries: *const c_void,
}

/// `NVAPI_D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC_EX`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct BuildDesc {
    pub dest: GpuAddress,
    pub inputs: BuildInputs,
    pub source: GpuAddress,
    pub scratch: GpuAddress,
}

/// `NVAPI_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_EX_PARAMS`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct BuildParams {
    pub version: u32,
    pub pad: u32,
    pub desc: *const BuildDesc,
    pub reports: u32,
    pub reports_pad: u32,
    pub report: *const c_void,
}

/// `NVAPI_GET_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO_EX_PARAMS`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct PrebuildParams {
    pub version: u32,
    pub pad: u32,
    pub inputs: *const BuildInputs,
    pub info: *mut c_void,
}

/// `NVAPI_D3D12_RAYTRACING_OPACITY_MICROMAP_USAGE_COUNT`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct UsageCount {
    pub count: u32,
    pub subdivision: u32,
    pub format: u32,
}

/// `NVAPI_D3D12_BUILD_RAYTRACING_OPACITY_MICROMAP_ARRAY_INPUTS`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct ArrayInputs {
    pub flags: u32,
    pub groups: u32,
    pub usage: *const UsageCount,
    pub input: GpuAddress,
    pub descs: GpuAddress,
    pub desc_stride: u64,
}

impl ArrayInputs {
    /// Checks that the groups it counts are there.
    ///
    /// # Errors
    ///
    /// When their pointer is missing.
    pub fn check(&self) -> Result<(), Refusal> {
        if self.groups > 0 && self.usage.is_null() {
            return Err(Refusal::missing("groups without their description"));
        }
        Ok(())
    }
}

/// `NVAPI_D3D12_RAYTRACING_OPACITY_MICROMAP_ARRAY_PREBUILD_INFO`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct ArrayPrebuildInfo {
    pub result_size: u64,
    pub scratch_size: u64,
}

/// `NVAPI_GET_RAYTRACING_OPACITY_MICROMAP_ARRAY_PREBUILD_INFO_PARAMS`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct ArrayPrebuildParams {
    pub version: u32,
    pub pad: u32,
    pub inputs: *const ArrayInputs,
    pub info: *mut ArrayPrebuildInfo,
}

impl ArrayPrebuildParams {
    /// Checks that what the call reads and writes is there.
    ///
    /// # Errors
    ///
    /// When a pointer is missing.
    pub fn check(&self) -> Result<(), Refusal> {
        if self.inputs.is_null() || self.info.is_null() {
            return Err(Refusal::missing("no description or no place for the size"));
        }
        Ok(())
    }
}

/// `NVAPI_D3D12_BUILD_RAYTRACING_OPACITY_MICROMAP_ARRAY_DESC`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct ArrayBuildDesc {
    pub dest: GpuAddress,
    pub inputs: ArrayInputs,
    pub scratch: GpuAddress,
}

/// `NVAPI_D3D12_RAYTRACING_OPACITY_MICROMAP_ARRAY_POSTBUILD_INFO_DESC`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Report {
    pub dest: GpuAddress,
    pub kind: u32,
    pub pad: u32,
}

/// `NVAPI_BUILD_RAYTRACING_OPACITY_MICROMAP_ARRAY_PARAMS`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct ArrayBuildParams {
    pub version: u32,
    pub pad: u32,
    pub desc: *const ArrayBuildDesc,
    pub reports: u32,
    pub reports_pad: u32,
    pub report: *const Report,
}

impl ArrayBuildParams {
    /// Checks that what the call reads is there.
    ///
    /// # Errors
    ///
    /// When the description is missing, or reports are asked for that are
    /// not described.
    pub fn check(&self) -> Result<(), Refusal> {
        if self.desc.is_null() {
            return Err(Refusal::missing("no description"));
        }
        if self.reports > 0 && self.report.is_null() {
            return Err(Refusal::new(
                Status::INVALID_COMBINATION,
                "size reports without a place for them",
            ));
        }
        Ok(())
    }
}

/// `NVAPI_RELOCATE_RAYTRACING_OPACITY_MICROMAP_ARRAY_PARAMS`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct ArrayRelocateParams {
    pub version: u32,
    pub pad: u32,
    pub array: GpuAddress,
}

/// `NVAPI_EMIT_RAYTRACING_OPACITY_MICROMAP_ARRAY_POSTBUILD_INFO_PARAMS`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct ArrayPostbuildParams {
    pub version: u32,
    pub pad: u32,
    pub desc: *const Report,
    pub arrays: u32,
    pub arrays_pad: u32,
    pub array: *const GpuAddress,
}

impl ArrayPostbuildParams {
    /// Checks that what the call reads is there.
    ///
    /// # Errors
    ///
    /// When a pointer is missing.
    pub fn check(&self) -> Result<(), Refusal> {
        if self.desc.is_null() || (self.arrays > 0 && self.array.is_null()) {
            return Err(Refusal::missing("no description or no arrays"));
        }
        Ok(())
    }
}

/// `D3D12_WRITEBUFFERIMMEDIATE_PARAMETER`: 32 bits for the GPU to write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct WriteImmediate {
    pub dest: GpuAddress,
    pub value: u32,
    pub pad: u32,
}

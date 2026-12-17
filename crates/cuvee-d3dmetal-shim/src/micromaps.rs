//! The four calls for arrays of micromaps: accepted, and nothing is built.

use std::ffi::c_void;
use std::{ptr, slice};

use cuvee_d3dmetal::micromaps::{
    WRITE_BUFFER_IMMEDIATE, array_size, check_reports, finished_size, size_at,
};
use cuvee_d3dmetal::nvapi::{
    ArrayBuildParams, ArrayPostbuildParams, ArrayPrebuildParams, ArrayRelocateParams, Call,
    GpuAddress, Refusal, Status, WriteImmediate, check_version,
};
use cuvee_d3dmetal::tally::Tallies;

use crate::log;

windows! {
    /// Says how large an array gets.
    ///
    /// # Safety
    ///
    /// As for NVAPI's `D3D12_GetRaytracingOpacityMicromapArrayPrebuildInfo`.
    pub(crate) fn size_query(_device: *mut c_void, params: *const ArrayPrebuildParams) -> Status {
        // SAFETY: the game's own arguments, as NVAPI defines them; each
        // pointer is checked before it is used.
        answer(Call::ArrayPrebuild, || unsafe {
            let params = known(params)?;
            params.check()?;
            let inputs = &*params.inputs;
            inputs.check()?;
            let size = array_size(counted(inputs.usage, inputs.groups))?;
            params.info.write(size);
            Ok(())
        })
    }
}

windows! {
    /// Accepts an array to build, and reports its finished size if asked to.
    ///
    /// # Safety
    ///
    /// As for NVAPI's `D3D12_BuildRaytracingOpacityMicromapArray`.
    pub(crate) fn build(list: *mut c_void, params: *const ArrayBuildParams) -> Status {
        // SAFETY: as for `size_query`; `list` is the game's command list.
        answer(Call::ArrayBuild, || unsafe {
            let params = known(params)?;
            params.check()?;
            let reports = counted(params.report, params.reports);
            check_reports(reports)?;
            for report in reports {
                write_size(list, report.dest)?;
            }
            Ok(())
        })
    }
}

windows! {
    /// Accepts that an array has moved.
    ///
    /// # Safety
    ///
    /// As for NVAPI's `D3D12_RelocateRaytracingOpacityMicromapArray`.
    pub(crate) fn relocate(_list: *mut c_void, params: *const ArrayRelocateParams) -> Status {
        // SAFETY: as for `size_query`.
        answer(Call::ArrayRelocate, || unsafe { known(params).map(drop) })
    }
}

windows! {
    /// Reports the finished size of arrays.
    ///
    /// # Safety
    ///
    /// As for NVAPI's
    /// `D3D12_EmitRaytracingOpacityMicromapArrayPostbuildInfo`.
    pub(crate) fn size_report(list: *mut c_void, params: *const ArrayPostbuildParams) -> Status {
        // SAFETY: as for `build`.
        answer(Call::ArrayPostbuild, || unsafe {
            let params = known(params)?;
            params.check()?;
            let report = &*params.desc;
            check_reports(slice::from_ref(report))?;
            for index in 0..params.arrays {
                write_size(list, size_at(report.dest, index))?;
            }
            Ok(())
        })
    }
}

/// Runs `call` and gives the game its answer.
fn answer(call: Call, run: impl FnOnce() -> Result<(), Refusal>) -> Status {
    static ACCEPTED: Tallies = Tallies::new();
    match run() {
        Ok(()) => {
            log::count(ACCEPTED.of(call), format_args!("{}: accepted", call.name()));
            Status::OK
        }
        Err(refusal) => log::refuse(call, refusal),
    }
}

/// The parameters of a call, when they are of the version the library knows.
///
/// # Safety
///
/// `params` is null or points at parameters that start with their version,
/// which stay as they are for `'a`.
unsafe fn known<'a, T>(params: *const T) -> Result<&'a T, Refusal> {
    if params.is_null() {
        return Err(Refusal::missing("no parameters"));
    }
    // SAFETY: not null, so the contract holds: a version is there, and when
    // it is T's, the whole of T.
    unsafe {
        check_version::<T>(params.cast::<u32>().read())?;
        Ok(&*params)
    }
}

/// The `count` values at `first`, which may be null when there are none.
///
/// # Safety
///
/// `count` values lie at `first` and stay as they are for `'a`.
unsafe fn counted<'a, T>(first: *const T, count: u32) -> &'a [T] {
    if count == 0 {
        return &[];
    }
    // SAFETY: the contract.
    unsafe { slice::from_raw_parts(first, count as usize) }
}

windows! {
    /// `ID3D12GraphicsCommandList2::WriteBufferImmediate`: the list, how
    /// many writes, the writes, and how each is ordered, or null for plainly.
    type WriteBufferImmediate = fn(*mut c_void, u32, *const WriteImmediate, *const u32);
}

/// Has the GPU write an array's finished size to `dest`, in the order of the
/// command list, as NVIDIA's own call does.
///
/// # Safety
///
/// `list` is null or a command list being recorded, and `dest` a place the
/// game chose for a size.
unsafe fn write_size(list: *mut c_void, dest: GpuAddress) -> Result<(), Refusal> {
    if list.is_null() {
        return Err(Refusal::missing("no command list"));
    }
    let writes = finished_size(dest);
    // SAFETY: a command list starts with the pointer to its methods, and
    // D3DMetal's have this one, of this type, at its place. The game could
    // make the same call. `writes` lives until it returns.
    unsafe {
        let methods = list.cast::<*const WriteBufferImmediate>().read();
        let write = methods.add(WRITE_BUFFER_IMMEDIATE).read();
        write(list, writes.len() as u32, writes.as_ptr(), ptr::null());
    }
    Ok(())
}

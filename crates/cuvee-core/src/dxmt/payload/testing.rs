//! Made-up DXMT builds: byte-built DLLs with Wine's mark and a stand-in
//! winemetal.so. No file of DXMT's is used.

use std::fs;
use std::path::Path;

use super::*;
use crate::authenticode::testing::{FILE_ALIGNMENT, PE_HEADER, pe};

/// Where the made-up DLLs put their PE header, leaving room for Wine's
/// mark after the DOS header, as Wine's builtin DLLs do.
pub(crate) const MARKED_HEADER: usize = 0x80;

/// A DLL for `machine` carrying Wine's builtin mark.
pub(crate) fn builtin_dll(machine: u16) -> Vec<u8> {
    let mut data = pe(machine, 2, 0);
    // The headers fit in the first file-aligned block either way.
    data.copy_within(
        PE_HEADER..PE_HEADER + (FILE_ALIGNMENT - MARKED_HEADER),
        MARKED_HEADER,
    );
    data[PE_HEADER..MARKED_HEADER].fill(0);
    data[PE_POINTER_AT..PE_POINTER_AT + 4].copy_from_slice(&(MARKED_HEADER as u32).to_le_bytes());
    data[BUILTIN_MARK_AT..BUILTIN_MARK_AT + BUILTIN_MARK.len()].copy_from_slice(BUILTIN_MARK);
    data
}

/// A stand-in for winemetal.so: a 64-bit Intel Mach-O header and filler.
pub(crate) fn unix_lib() -> Vec<u8> {
    unix_lib_for(CPU_TYPE_X86_64)
}

/// A stand-in for the arm64 winemetal.so.
pub(crate) fn arm64_unix_lib() -> Vec<u8> {
    unix_lib_for(CPU_TYPE_ARM64)
}

fn unix_lib_for(cpu: u32) -> Vec<u8> {
    let mut data = vec![0; 64];
    data[..4].copy_from_slice(&MH_MAGIC_64.to_le_bytes());
    data[4..8].copy_from_slice(&cpu.to_le_bytes());
    data.extend(b"winemetal");
    data
}

/// `data` at `path`, making its folders.
pub(crate) fn write(path: &Path, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

/// The 64-bit half of a build under `dir`: DLLs and winemetal.so.
pub(crate) fn write_64(dir: &Path, d3d12: bool) {
    for name in DLLS_64 {
        write(&dir.join(X86_64_WINDOWS).join(name), &builtin_dll(AMD64));
    }
    if d3d12 {
        write(&dir.join(X86_64_WINDOWS).join(D3D12), &builtin_dll(AMD64));
    }
    write(&dir.join(X86_64_UNIX).join(UNIX_LIB), &unix_lib());
}

/// The 32-bit half of a build under `dir`.
pub(crate) fn write_32(dir: &Path) {
    for name in DLLS_32 {
        write(&dir.join(I386_WINDOWS).join(name), &builtin_dll(I386));
    }
}

/// The arm64 half of a build under `dir`, as DXMT v0.81's release has
/// it: ARM64 DLLs, an arm64 winemetal.so and the import libraries beside.
pub(crate) fn write_arm64(dir: &Path) {
    for name in DLLS_64 {
        write(&dir.join(AARCH64_WINDOWS).join(name), &builtin_dll(ARM64));
    }
    write(
        &dir.join(AARCH64_WINDOWS).join("d3d11.dll.a"),
        b"import library",
    );
    write(&dir.join(AARCH64_UNIX).join(UNIX_LIB), &arm64_unix_lib());
}

/// A release as its archive unpacks: everything under `v0.80/`, with
/// files Cuvee does not install beside it.
pub(crate) fn write_release(dir: &Path) {
    let top = dir.join("v0.80");
    write_64(&top, false);
    write_32(&top);
    write(
        &top.join(X86_64_WINDOWS).join("d3d11.dll.a"),
        b"import library",
    );
    write(&top.join("README.md"), b"not installed");
}

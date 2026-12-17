//! Made-up files with the names of Apple's, for tests and the sample disk.

#[cfg(test)]
use std::path::Path;

#[cfg(test)]
use super::{D3DMETAL, SHARED};
use super::{GETENV, OPENED, OVERLAP};
use crate::macho::testing::{calling, universal};
use crate::macho::{CPU_TYPE_ARM64, CPU_TYPE_X86_64};

#[cfg(test)]
/// A file for both processors that knows `variable` and asks getenv through
/// one pointer.
pub(crate) fn asking(variable: &str) -> Vec<u8> {
    both(&[variable], &["_free", GETENV])
}

/// A file for both processors with these strings and pointers.
pub(crate) fn both(strings: &[&str], pointers: &[&str]) -> Vec<u8> {
    universal(&[CPU_TYPE_X86_64, CPU_TYPE_ARM64].map(|cpu| calling(cpu, strings, pointers)))
}

/// The string and the pointer that have a made-up D3DMetal known as one
/// the library can stand in front of.
pub(crate) const D3DMETAL_ASKS: (&str, &str) = (OVERLAP, GETENV);

/// The `libd3dshared.dylib` Apple ships beside `d3dmetal`: one that opens
/// another library where that is GPTK 4's. `variant` tells builds apart.
pub(crate) fn shared_beside(d3dmetal: &[u8], variant: u8) -> Vec<u8> {
    let build = format!("build {variant}");
    let overlap = OVERLAP.as_bytes();
    if d3dmetal.windows(overlap.len()).any(|w| w == overlap) {
        both(&[OPENED, &build], &["_free", GETENV])
    } else {
        both(&[&build], &["_free"])
    }
}

#[cfg(test)]
/// Writes `shared` and `d3dmetal` into the GPTK folder `dir`.
pub(crate) fn write(dir: &Path, shared: &[u8], d3dmetal: &[u8]) {
    for (file, data) in [(SHARED, shared), (D3DMETAL, d3dmetal)] {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, data).unwrap();
    }
}

/// A D3DMetal the library can stand in front of.
#[cfg(test)]
pub(crate) fn opening(dir: &Path) {
    write(dir, &asking(OPENED), &asking(OVERLAP));
}

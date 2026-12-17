//! Whether Cuvee's library can be put in front of a CrossOver's D3DMetal,
//! read from Apple's two files on disk.
//!
//! In the game, Cuvee's library looks for the one pointer through which each
//! file asks `getenv`, and changes nothing unless there is exactly one
//! (`cuvee-cpu`'s `only_pointer`). The same is asked of the files here, so
//! that the switch is never on where it would do nothing.

use std::path::Path;

use crate::fsx::fs;
use crate::macho::{self, cpu_name};
use crate::ntdll::cpu_type;
use crate::runner::Arch;

/// Apple's file that opens D3DMetal, and D3DMetal, in a GPTK folder.
const SHARED: &str = "external/libd3dshared.dylib";
const D3DMETAL: &str = "external/D3DMetal.framework/Versions/A/D3DMetal";

/// The variable through which `libd3dshared.dylib` takes the file to open,
/// and the one through which D3DMetal keeps GPU work from overlapping.
const OPENED: &str = "D3DMETAL_FRAMEWORK_PATH";
const OVERLAP: &str = "MPL_ALLOW_ENCODERS_OVERLAP";

/// The function both ask for them, as a symbol table spells it.
const GETENV: &str = "_getenv";

/// What a runner's D3DMetal allows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum D3dMetal {
    /// Cuvee's library can stand in front of it.
    Opens,
    /// The runner has none.
    Missing,
    /// It is one that opens no other library.
    CannotOpen,
    /// `file` is not built as Cuvee knows it; the reason is a clause.
    Unknown { file: String, reason: String },
}

/// What the D3DMetal in the GPTK folder `dir` allows in `arch`'s bottles.
/// Intel and Arm bottles share its files, which hold code for each.
pub(crate) fn look(dir: &Path, arch: Arch) -> D3dMetal {
    let (shared, d3dmetal) = (dir.join(SHARED), dir.join(D3DMETAL));
    if !shared.exists() || !d3dmetal.exists() {
        return D3dMetal::Missing;
    }
    match asks(&shared, OPENED, arch) {
        Ok(true) => {}
        Ok(false) => return D3dMetal::CannotOpen,
        Err(reason) => return unknown(&shared, reason),
    }
    match asks(&d3dmetal, OVERLAP, arch) {
        Ok(true) => D3dMetal::Opens,
        Ok(false) => unknown(&d3dmetal, format!("it does not know {OVERLAP}")),
        Err(reason) => unknown(&d3dmetal, reason),
    }
}

fn unknown(file: &Path, reason: String) -> D3dMetal {
    D3dMetal::Unknown {
        file: file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        reason,
    }
}

/// Whether the file at `path` knows `variable`, for any processor, and then
/// asks `getenv` through one pointer on `arch`'s. An error, a clause, when
/// it does not, or cannot be read.
fn asks(path: &Path, variable: &str, arch: Arch) -> Result<bool, String> {
    let data = fs::read(path).map_err(|e| format!("it could not be read: {e}"))?;
    let slices = macho::slices(&data)?;
    let mut known = false;
    for slice in &slices {
        known |= knows(&data[slice.range.clone()], variable)?;
    }
    if !known {
        return Ok(false);
    }
    let cpu = cpu_type(arch);
    let name = cpu_name(cpu);
    let Some(slice) = slices.iter().find(|s| s.cpu == cpu) else {
        return Err(format!("it has no {name} code"));
    };
    let part = &data[slice.range.clone()];
    if !knows(part, variable)? {
        return Err(format!("its {name} code does not know {variable}"));
    }
    match macho::pointers_to(part, GETENV)? {
        1 => Ok(true),
        count => Err(format!(
            "its {name} code has {count} pointers to getenv, not one"
        )),
    }
}

/// Whether thin `data` holds the C string `text`.
fn knows(data: &[u8], text: &str) -> Result<bool, String> {
    Ok(macho::Image::parse(data)?
        .section("__TEXT", "__cstring")
        .is_some_and(|strings| {
            data[strings.file_range()]
                .split(|&byte| byte == 0)
                .any(|string| string == text.as_bytes())
        }))
}

#[cfg(any(test, feature = "test-support"))]
#[allow(
    clippy::unwrap_used,
    reason = "test support: a panic is the test's failure"
)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;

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
pub(crate) const D3DMETAL: &str = "external/D3DMetal.framework/Versions/A/D3DMetal";

/// The variable through which `libd3dshared.dylib` takes the file to open,
/// and the one through which D3DMetal keeps GPU work from overlapping. GPTK
/// 4.0 beta 4 is the first whose two files know both: beta 3's D3DMetal
/// lacks the second, and GPTK 3 both.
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
    /// It is older than what the fix needs.
    TooOld,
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
    let files = [(shared, OPENED), (d3dmetal, OVERLAP)];
    // Its age comes first: an older one may lack a processor too.
    for (file, variable) in &files {
        match known(file, variable) {
            Ok(true) => {}
            Ok(false) => return D3dMetal::TooOld,
            Err(reason) => return unknown(file, reason),
        }
    }
    for (file, variable) in &files {
        if let Err(reason) = asks(file, variable, arch) {
            return unknown(file, reason);
        }
    }
    D3dMetal::Opens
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

/// Whether the file at `path` knows `variable` in any processor's code. An
/// error, a clause, when it cannot be read.
fn known(path: &Path, variable: &str) -> Result<bool, String> {
    let data = read(path)?;
    for slice in macho::slices(&data)? {
        if knows(&data[slice.range], variable)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether the file at `path` asks for `variable` through one pointer to
/// `getenv` in `arch`'s code. An error, a clause, says why not.
fn asks(path: &Path, variable: &str, arch: Arch) -> Result<(), String> {
    let data = read(path)?;
    let cpu = cpu_type(arch);
    let name = cpu_name(cpu);
    let Some(slice) = macho::slices(&data)?.into_iter().find(|s| s.cpu == cpu) else {
        return Err(format!("it has no {name} code"));
    };
    let part = &data[slice.range];
    if !knows(part, variable)? {
        return Err(format!("its {name} code does not know {variable}"));
    }
    match macho::pointers_to(part, GETENV)? {
        1 => Ok(()),
        count => Err(format!(
            "its {name} code has {count} pointers to getenv, not one"
        )),
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("it could not be read: {e}"))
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

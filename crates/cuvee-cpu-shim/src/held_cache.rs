//! Puts back Metal's cache folder that `bin/wine` set aside for a launcher
//! app, once the shader part is in place. Whether and how is `cuvee-cpu`'s
//! to say.

use std::ffi::{CString, c_uint};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use cuvee_cpu::held_cache::{self, Left, Step};

use crate::start;

/// The folder `bin/wine` set aside for this process, by its own path.
pub(crate) fn held() -> Option<PathBuf> {
    std::env::var_os(held_cache::VARIABLE).map(PathBuf::from)
}

/// Puts the folder kept for `place` back, and says under `CUVEE_TRACE` what
/// was done. The variable stays: a process this one starts finds the folder
/// in place and leaves it.
pub(crate) fn put_back(place: &Path) {
    let done = match held_cache::kept_beside(place) {
        None => Err(Left::NotMetal.to_string()),
        Some(kept) => held_cache::step(held_cache::kind(place), held_cache::kind(&kept))
            .map_err(|left| left.to_string())
            .and_then(|step| apply(step, &kept, place).map_err(|error| error.to_string())),
    };
    if start::tracing() {
        match done {
            Ok(()) => eprintln!("cuvee: Metal's cache folder put back"),
            Err(reason) => eprintln!("cuvee: Metal's cache folder left: {reason}"),
        }
    }
}

/// Moves `kept` to `place` as `step` says: changing places with the stand-in
/// in one step, so Metal never finds the place empty, then removing it; or
/// taking a place nothing holds, and failing if something came meanwhile.
fn apply(step: Step, kept: &Path, place: &Path) -> std::io::Result<()> {
    match step {
        Step::Swap => {
            rename(kept, place, libc::RENAME_SWAP)?;
            // The stand-in now lies at `kept`. An unlink fails on a folder,
            // so nothing kept can go here.
            std::fs::remove_file(kept)
        }
        Step::Rename => rename(kept, place, libc::RENAME_EXCL),
    }
}

/// `renamex_np(2)` with `flags`.
fn rename(from: &Path, to: &Path, flags: c_uint) -> std::io::Result<()> {
    let c = |path: &Path| CString::new(path.as_os_str().as_bytes()).map_err(std::io::Error::other);
    let (from, to) = (c(from)?, c(to)?);
    // SAFETY: both are NUL-terminated strings that live across the call,
    // which only reads them.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), flags) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

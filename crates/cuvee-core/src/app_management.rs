//! macOS's App Management: an app needs the user's permission (Privacy &
//! Security › App Management) to change files inside another app's bundle.
//! Without it, writes there fail with EPERM, though the files are the
//! user's own and their modes allow writing.
//!
//! macOS answers `access(2)` as if the permission were granted until it has
//! refused a real write, so only a write shows it reliably: [`probe_with`]
//! tries one, and a job runs it just before it would change a bundle.

use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use crate::error::Blocker;

/// The extension of an app bundle.
const APP_EXTENSION: &str = "app";

/// Name of the empty file [`try_write`] creates and removes. It starts with a
/// dot so the Finder never shows it, and names Cuvee so a leftover can be
/// told apart from the vendor's files.
const PROBE_NAME: &str = ".cuvee-write-check";

/// The app bundle `path` lies in: the outermost folder above it, or `path`
/// itself, whose name ends in `.app`. App Management guards a bundle as a
/// whole, nested apps included.
pub(crate) fn bundle_of(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .filter(|p| p.extension().is_some_and(|e| e == APP_EXTENSION))
        .last()
        .map(Path::to_path_buf)
}

/// True when the file flags of `path` forbid changing it (`chflags uchg` or
/// `schg`), which also fails with EPERM but is not App Management.
fn immutable(path: &Path) -> bool {
    rustix::fs::stat(path).is_ok_and(|stat| locked_by(stat.st_flags))
}

/// True when file flags `flags` hold either immutable flag.
fn locked_by(flags: u32) -> bool {
    libc_flags::IMMUTABLE.iter().any(|flag| flags & flag != 0)
}

/// File flags from `<sys/stat.h>`, which rustix reads but does not name.
mod libc_flags {
    /// The owner's immutable flag (`chflags uchg`).
    pub(super) const UF_IMMUTABLE: u32 = 0x0000_0002;
    /// The system's immutable flag (`chflags schg`).
    pub(super) const SF_IMMUTABLE: u32 = 0x0002_0000;
    /// The flags that each lock a file, checked one by one.
    pub(super) const IMMUTABLE: [u32; 2] = [UF_IMMUTABLE, SF_IMMUTABLE];
}

/// The bundle whose App Management refused `path`, when `refused_with_eperm`
/// and `path` lies in an app bundle and is not locked by its file flags.
pub(crate) fn refusing_bundle(path: &Path, refused_with_eperm: bool) -> Option<PathBuf> {
    if !refused_with_eperm || immutable(path) {
        return None;
    }
    bundle_of(path)
}

/// Tries `write` once in each app bundle that a folder of `dirs` lies in,
/// and returns a blocker for every bundle that refuses it with EPERM. Other
/// failures are left to the `access(2)` check, which names them.
pub(crate) fn probe_with(
    dirs: &[PathBuf],
    write: &dyn Fn(&Path) -> io::Result<()>,
) -> Vec<Blocker> {
    let mut checked: Vec<PathBuf> = Vec::new();
    let mut blockers = Vec::new();
    for dir in dirs {
        let Some(app) = bundle_of(dir) else {
            continue;
        };
        // App Management grants or refuses a bundle as a whole, so one
        // write answers for every folder in it. A folder a job creates is
        // tried in the nearest one above it that exists.
        let Some(dir) = dir.ancestors().find(|d| d.starts_with(&app) && d.is_dir()) else {
            continue;
        };
        if checked.contains(&app) {
            continue;
        }
        checked.push(app.clone());
        let refused = write(&dir.join(PROBE_NAME))
            .is_err_and(|e| e.raw_os_error() == Some(rustix::io::Errno::PERM.raw_os_error()));
        if refused && !immutable(dir) {
            blockers.push(Blocker::NeedsAppManagement { app });
        }
    }
    blockers
}

/// Creates `file` empty and removes it again: the write a job tries.
pub(crate) fn try_write(file: &Path) -> io::Result<()> {
    OpenOptions::new().write(true).create_new(true).open(file)?;
    fs::remove_file(file)
}

#[cfg(test)]
mod tests;

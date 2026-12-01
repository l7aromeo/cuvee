//! Unpacking a DXMT release archive with the tar macOS ships, then
//! checking that nothing in it can reach outside the folder it went into.
//!
//! The rules, each tested in `unpack::tests`:
//!
//! 1. The archive goes into a folder that did not exist before, made
//!    private to this user.
//! 2. Afterwards every entry under it is a plain folder or a plain file
//!    with one name. A link of either kind, or anything else, refuses the
//!    whole build and removes the folder.
//! 3. A tool that fails leaves no folder behind.

use std::fs::{self, DirBuilder};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::Path;
use std::process::Command;

use super::error::{DxmtError, io_at};

/// The bsdtar macOS ships, which refuses `..` and absolute names unless
/// told otherwise.
const TAR: &str = "/usr/bin/tar";
/// The unpacked folder is this user's alone.
const PRIVATE: u32 = 0o700;

/// Unpacks the gzipped tar `archive` into `into`, which must not exist
/// yet, and checks what came out. On any failure `into` is removed.
pub(crate) fn unpack(archive: &Path, into: &Path) -> Result<(), DxmtError> {
    DirBuilder::new()
        .mode(PRIVATE)
        .create(into)
        .map_err(io_at(into))?;
    let result = run(archive, into).and_then(|()| check(into, into));
    if result.is_err() {
        // The error reported is the one that matters; a folder that cannot
        // be removed is left for the next run's fresh name.
        let _ = fs::remove_dir_all(into);
    }
    result
}

fn run(archive: &Path, into: &Path) -> Result<(), DxmtError> {
    let mut command = Command::new(TAR);
    command
        .arg("-x")
        .arg("-z")
        .arg("-f")
        .arg(archive)
        .arg("-C")
        .arg(into);
    let failed = |why: String| DxmtError::Unpack {
        archive: archive.display().to_string(),
        why,
    };
    let output = command
        .output()
        .map_err(|error| failed(format!("the tool could not be started: {error}")))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(failed(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ))
    }
}

/// Every entry under `dir` is a plain folder or a file with one name.
fn check(root: &Path, dir: &Path) -> Result<(), DxmtError> {
    for entry in fs::read_dir(dir).map_err(io_at(dir))? {
        let path = entry.map_err(io_at(dir))?.path();
        let meta = fs::symlink_metadata(&path).map_err(io_at(&path))?;
        let kind = meta.file_type();
        if kind.is_dir() {
            check(root, &path)?;
        } else if !(kind.is_file() && meta.nlink() == 1) {
            return Err(DxmtError::UnsafeEntry {
                path: path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .display()
                    .to_string(),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;

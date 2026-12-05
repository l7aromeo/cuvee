//! Unpacking a DXMT archive with the tools macOS ships, then checking that
//! nothing in it can reach outside the folder it went into.
//!
//! The rules, each tested in `unpack::tests`:
//!
//! 1. The archive goes into a folder that did not exist before, made
//!    private to this user.
//! 2. A zip's listing is read before it is unpacked: a name that is
//!    absolute or climbs out with `..`, or an entry that is a link or
//!    anything but a file or folder, refuses the build. bsdtar refuses such
//!    names itself; ditto would write them inside the folder instead.
//! 3. Afterwards every entry under the folder is a plain folder or a plain
//!    file with one name. A link of either kind, or anything else, refuses
//!    the whole build and removes the folder.
//! 4. A tool that fails leaves no folder behind.

use crate::fsx::fs;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::Path;

use super::error::{DxmtError, io_at};

mod zip;

/// The archive tools macOS ships: bsdtar, which refuses `..` and absolute
/// names unless told otherwise, and ditto for zip files.
const TAR: &str = "/usr/bin/tar";
const DITTO: &str = "/usr/bin/ditto";
/// The unpacked folder is this user's alone.
const PRIVATE: u32 = 0o700;

/// How an archive is packed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Archive {
    /// A release: `dxmt-<tag>-builtin.tar.gz`.
    TarGz,
    /// A CI artifact, as GitHub serves it and the mirror keeps it.
    Zip,
}

/// Unpacks `archive` into `into`, which must not exist yet, and checks
/// what came out. On any failure `into` is removed.
pub(crate) fn unpack(archive: &Path, kind: Archive, into: &Path) -> Result<(), DxmtError> {
    fs::create_dir_with(into, |b| b.mode(PRIVATE)).map_err(io_at(into))?;
    let result = run(archive, kind, into).and_then(|()| check(into, into));
    if result.is_err() {
        // The error reported is the one that matters; a folder that cannot
        // be removed is left for the next run's fresh name.
        let _ = fs::remove_dir_all(into);
    }
    result
}

fn run(archive: &Path, kind: Archive, into: &Path) -> Result<(), DxmtError> {
    let mut command = match kind {
        Archive::TarGz => {
            let mut command = crate::fsx::command(TAR, into).map_err(io_at(into))?;
            command
                .arg("-x")
                .arg("-z")
                .arg("-f")
                .arg(archive)
                .arg("-C")
                .arg(into);
            command
        }
        Archive::Zip => {
            let mut command = crate::fsx::command(DITTO, into).map_err(io_at(into))?;
            command.arg("-x").arg("-k").arg(archive).arg(into);
            command
        }
    };
    let failed = |why: String| DxmtError::Unpack {
        archive: archive.display().to_string(),
        why,
    };
    if kind == Archive::Zip {
        let data = fs::read(archive).map_err(io_at(archive))?;
        let entries = zip::entries(&data)
            .map_err(|why| failed(format!("it is not a zip Cuvee reads: {why}")))?;
        if let Some(entry) = entries.iter().find(|entry| !entry.is_safe()) {
            return Err(DxmtError::UnsafeEntry {
                path: entry.shown(),
            });
        }
    }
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

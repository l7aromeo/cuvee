//! Metal's shader cache folder of a CrossOver launcher app, which
//! `bin/wine` sets aside before it opens the app again and the library puts
//! back.
//!
//! Metal opens a program's shader cache at its first compile, once per
//! process, with its own limit unless the shader part is in place by then.
//! A launcher app whose HUD or frame capture is on compiles as it starts,
//! before Wine loads the library. So `bin/wine` renames the folder to
//! [`KEPT`] and leaves an empty file in its place, [`FOLDER`]: Metal cannot
//! make the folder then and compiles without a cache. It names the folder
//! in [`VARIABLE`] for the app. The library, once the shader part is in
//! place, puts the folder back, and Metal's next compile opens it with the
//! larger limit. The engine puts back any that were left when a switch is
//! turned off.

#[cfg(test)]
mod tests;

use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// The variable `bin/wine` names the set-aside folder in, by its own path.
pub const VARIABLE: &str = "CUVEE_METAL_HELD";

/// The name of Metal's cache folder, in the program's own cache folder.
pub const FOLDER: &str = "com.apple.metal";

/// The name the folder is kept under while it is set aside, beside it.
pub const KEPT: &str = "com.apple.metal.cuvee";

/// What a path holds, read without following a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Missing,
    Folder,
    /// An empty file, as the stand-in is.
    EmptyFile,
    /// Anything else, a link included.
    Other,
}

/// How the kept folder goes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// It changes places with the stand-in, which is then removed.
    Swap,
    /// It takes its own name again, where nothing is.
    Rename,
}

/// Why the folder is left as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Left {
    #[error("the path is not Metal's cache folder")]
    NotMetal,
    #[error("no folder was kept beside it")]
    NothingKept,
    #[error("something other than the stand-in is in its place")]
    InPlace,
}

/// Where the folder at `place` is kept while set aside; `None` unless
/// `place` is an absolute path to a folder named [`FOLDER`].
#[must_use]
pub fn kept_beside(place: &Path) -> Option<PathBuf> {
    let parent = place
        .as_os_str()
        .as_bytes()
        .strip_suffix(FOLDER.as_bytes())?;
    if !place.is_absolute() || !parent.ends_with(b"/") {
        return None;
    }
    Some(place.with_file_name(KEPT))
}

/// What `path` holds. One that cannot be read counts as missing: its
/// folder cannot be read either, so a rename there fails.
#[must_use]
pub fn kind(path: &Path) -> Kind {
    match std::fs::symlink_metadata(path) {
        Err(_) => Kind::Missing,
        Ok(meta) if meta.is_dir() => Kind::Folder,
        Ok(meta) if meta.is_file() && meta.len() == 0 => Kind::EmptyFile,
        _ => Kind::Other,
    }
}

/// What puts the kept folder back, given what its place and the kept path
/// hold. Only the stand-in or nothing is replaced.
pub fn step(place: Kind, kept: Kind) -> Result<Step, Left> {
    match (place, kept) {
        (_, Kind::Missing | Kind::EmptyFile | Kind::Other) => Err(Left::NothingKept),
        (Kind::EmptyFile, Kind::Folder) => Ok(Step::Swap),
        (Kind::Missing, Kind::Folder) => Ok(Step::Rename),
        (Kind::Folder | Kind::Other, Kind::Folder) => Err(Left::InPlace),
    }
}

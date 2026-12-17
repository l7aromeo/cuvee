//! Errors a person can act on: each message says what went wrong and where.

use std::fmt;
use std::path::{Path, PathBuf};

/// A reason patching must not start. The app shows these before it offers
/// to patch; apply and restore refuse on the same conditions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Blocker {
    /// The bundle, or a bottle of it, is running: swapping libraries under
    /// it would leave old and new code mapped side by side.
    Running { app: PathBuf },
    /// Whether the bundle is running could not be found out, so it is
    /// treated as running.
    CannotCheckRunning { app: PathBuf, why: String },
    /// A Windows process of a Wine has files open under `app`, a runner or
    /// a bottle, so it belongs to it and is running. A leftover whose
    /// wineserver is gone shows only this way, and may ignore a plain quit.
    InUse {
        app: PathBuf,
        pid: u32,
        name: String,
    },
    /// The bundle was downloaded and never opened. Gatekeeper checks every
    /// file against the signature on that first open, so a patched file
    /// makes macOS call the app damaged.
    AwaitingFirstLaunch { app: PathBuf },
    /// A file or folder that patching replaces is not writable.
    NotWritable { path: PathBuf },
    /// macOS refused a write inside the bundle `app` because Cuvee does not
    /// have App Management (Privacy & Security), which every change to
    /// another app's bundle needs.
    NeedsAppManagement { app: PathBuf },
    /// The volume holding `path` has `available` bytes free, fewer than the
    /// `needed` an install writes there.
    NotEnoughSpace {
        path: PathBuf,
        needed: u64,
        available: u64,
    },
}

/// Bytes in a megabyte as the Finder counts them, so sizes read as there.
const BYTES_PER_MB: u64 = 1_000_000;

impl fmt::Display for Blocker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Blocker::Running { app } => write!(
                f,
                "{} is running. Quit it, including any running bottles, and try again.",
                bundle_name(app)
            ),
            Blocker::CannotCheckRunning { app, why } => write!(
                f,
                "Whether {} is running could not be checked ({why}). Make sure it is quit, then try again.",
                bundle_name(app)
            ),
            Blocker::InUse { app, pid, name } => write!(
                f,
                "{} is in use: {name} (pid {pid}) is still running from it. Force Quit it in Activity Monitor, or restart the Mac, and try again.",
                bundle_name(app)
            ),
            Blocker::AwaitingFirstLaunch { app } => write!(
                f,
                "{} has never been opened. Open it once and quit it, then try again.",
                bundle_name(app)
            ),
            Blocker::NotWritable { path } => write!(
                f,
                "{} is not writable. Check its permissions, then try again.",
                path.display()
            ),
            Blocker::NeedsAppManagement { app } => write!(
                f,
                "Cuvee needs App Management to change {}. Turn Cuvee on in System Settings › Privacy & Security › App Management, then check again.",
                bundle_name(app)
            ),
            Blocker::NotEnoughSpace {
                path,
                needed,
                available,
            } => write!(
                f,
                "{} has {} MB free, but installing GPTK needs about {} MB there. Free some space, then try again.",
                path.display(),
                available / BYTES_PER_MB,
                needed.div_ceil(BYTES_PER_MB)
            ),
        }
    }
}

fn bundle_name(app: &Path) -> String {
    app.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| app.display().to_string())
}

/// Every failure of the engine.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("could not read or write {}: {source}", .path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{} is not a CrossOver app: {why}", .path.display())]
    NotCrossOver { path: PathBuf, why: String },
    #[error("{} is not a runner Cuvee knows: {why}", .path.display())]
    NotRunner { path: PathBuf, why: String },
    #[error("{} cannot be patched yet: {why}", .path.display())]
    NotSupported { path: PathBuf, why: String },
    #[error("{} is not a CrossOver bottle: {why}", .path.display())]
    NotBottle { path: PathBuf, why: String },
    /// A job named a bottle for a runner that has none.
    #[error(
        "{} cannot be part of a job on {}, which runs its games in its own prefix",
        .path.display(),
        .runner.display()
    )]
    NoBottles { path: PathBuf, runner: PathBuf },
    #[error("{mib} MiB is no size Cuvee keeps compiled shaders up to")]
    NotShaderCacheSize { mib: u32 },
    #[error("{} cannot be edited: {why}", .path.display())]
    BottleConfig { path: PathBuf, why: String },
    #[error("the GPU identity cannot be written into a binary: {why}")]
    Identity { why: String },
    #[error("the home folder is unknown because HOME is not set")]
    NoHome,
    #[error("{} is not a sample disk: {why}", .path.display())]
    NotSampleDisk { path: PathBuf, why: String },
    #[error(
        "{} is not on the sample disk, and sample mode uses only what is on it.",
        .path.display()
    )]
    OffSampleDisk { path: PathBuf },
    #[error("{}", join_blockers(.reasons))]
    Blocked { reasons: Vec<Blocker> },
    #[error(transparent)]
    Apple(#[from] crate::apple::AppleError),
    #[error(transparent)]
    Dmg(#[from] crate::dmg::DmgError),
    #[error(transparent)]
    Udif(#[from] crate::udif::UdifError),
    #[error(transparent)]
    Payload(#[from] crate::gptk::PayloadError),
    #[error(transparent)]
    Signing(#[from] crate::signing::SigningError),
    #[error(transparent)]
    Dxmt(#[from] crate::dxmt::DxmtError),
    /// The GPTK image carries a licence the user has not agreed to, so
    /// nothing of it was installed.
    #[error(
        "GPTK {version} was not installed: Apple's licence for it was not agreed to. Apply shows it again."
    )]
    LicenceNotAgreed { version: String },
    /// The job was cancelled before it changed anything.
    #[error("Cancelled. Nothing was changed.")]
    Cancelled,
    /// A job was given nothing to work on.
    #[error("Nothing was named to work on. Pick a CrossOver and try again.")]
    NothingNamed,
}

fn join_blockers(reasons: &[Blocker]) -> String {
    reasons
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(" ")
}

pub type Result<T> = std::result::Result<T, Error>;

/// Wraps an I/O error with the path it happened on.
pub(crate) fn io_at(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blockers_read_as_the_window_shows_them() {
        let app = PathBuf::from("/Applications/CrossOver Preview.app");
        let cases = [
            (
                Blocker::Running { app: app.clone() },
                "CrossOver Preview is running. Quit it, including any running bottles, and try again.",
            ),
            (
                Blocker::CannotCheckRunning {
                    app: app.clone(),
                    why: "ps failed".into(),
                },
                "Whether CrossOver Preview is running could not be checked (ps failed). Make sure it is quit, then try again.",
            ),
            (
                Blocker::NeedsAppManagement { app: app.clone() },
                "Cuvee needs App Management to change CrossOver Preview. Turn Cuvee on in System Settings › Privacy & Security › App Management, then check again.",
            ),
            (
                Blocker::AwaitingFirstLaunch { app },
                "CrossOver Preview has never been opened. Open it once and quit it, then try again.",
            ),
            (
                Blocker::NotWritable {
                    path: "/x/winemac.so".into(),
                },
                "/x/winemac.so is not writable. Check its permissions, then try again.",
            ),
            (
                Blocker::NotEnoughSpace {
                    path: "/Applications".into(),
                    needed: 200_000_001,
                    available: 150_999_999,
                },
                "/Applications has 150 MB free, but installing GPTK needs about 201 MB there. Free some space, then try again.",
            ),
        ];
        for (blocker, sentence) in cases {
            assert_eq!(blocker.to_string(), sentence);
        }
    }

    #[test]
    fn a_path_without_a_name_is_shown_whole() {
        let blocker = Blocker::AwaitingFirstLaunch { app: "/".into() };
        assert_eq!(
            blocker.to_string(),
            "/ has never been opened. Open it once and quit it, then try again."
        );
    }

    #[test]
    fn several_blockers_read_as_one_message() {
        let error = Error::Blocked {
            reasons: vec![
                Blocker::Running {
                    app: "/A/CrossOver.app".into(),
                },
                Blocker::NotWritable { path: "/x".into() },
            ],
        };
        assert_eq!(
            error.to_string(),
            "CrossOver is running. Quit it, including any running bottles, and try again. \
             /x is not writable. Check its permissions, then try again."
        );
    }
}

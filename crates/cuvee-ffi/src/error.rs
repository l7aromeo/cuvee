//! The engine's failures as Swift sees them.

use cuvee_core as core;

use crate::types::{Blocker, text};

/// Why a call failed. `message` is always the engine's own sentence; the
/// cases exist so the app can react differently, not to reword it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum EngineError {
    /// The path is not a runner the engine knows.
    #[error("{message}")]
    NotRunner { path: String, message: String },
    /// The runner is known, but this cannot be done to it yet.
    #[error("{message}")]
    NotSupported { path: String, message: String },
    /// The path is not a bottle.
    #[error("{message}")]
    NotBottle { path: String, message: String },
    /// A job named a bottle for a runner that has none, such as Yaagl, whose
    /// prefix is part of the runner.
    #[error("{message}")]
    NoBottles {
        /// The bottle that was named.
        path: String,
        runner: String,
        message: String,
    },
    /// Patching must not start now; nothing was touched.
    #[error("{message}")]
    Blocked {
        blockers: Vec<Blocker>,
        message: String,
    },
    /// Apple's session has lapsed. The app signs in again and retries once.
    #[error("{message}")]
    AppleSignInNeeded { message: String },
    /// Apple lists GPTK, but this Apple ID may not download it.
    #[error("{message}")]
    GptkNotEntitled { message: String },
    /// Apple lists no GPTK to download.
    #[error("{message}")]
    NoGptkListed { message: String },
    /// A job was given nothing to work on, such as an install naming no
    /// CrossOver.
    #[error("{message}")]
    NothingNamed { message: String },
    /// The job was cancelled before anything changed.
    #[error("{message}")]
    Cancelled { message: String },
    /// The GPTK image carries a licence the user has not agreed to, so
    /// nothing of it was installed. The app asks, then runs again.
    #[error("{message}")]
    GptkLicenceNotAgreed { version: String, message: String },
    /// The GPTK image carries a licence that could not be read, so Cuvee
    /// cannot ask the user to agree to it and installs nothing of it.
    #[error("{message}")]
    GptkLicenceUnreadable { message: String },
    /// Anything else: a file that could not be read or written, a bottle's
    /// settings that could not be edited, a download, disk image or signing
    /// step that failed.
    #[error("{message}")]
    Failed { message: String },
}

impl From<core::Error> for EngineError {
    fn from(error: core::Error) -> Self {
        let message = error.to_string();
        match error {
            core::Error::NotRunner { path, .. } | core::Error::NotCrossOver { path, .. } => {
                EngineError::NotRunner {
                    path: text(&path),
                    message,
                }
            }
            core::Error::NotSupported { path, .. } => EngineError::NotSupported {
                path: text(&path),
                message,
            },
            core::Error::NotBottle { path, .. } => EngineError::NotBottle {
                path: text(&path),
                message,
            },
            core::Error::NoBottles { path, runner } => EngineError::NoBottles {
                path: text(&path),
                runner: text(&runner),
                message,
            },
            core::Error::Blocked { reasons } => EngineError::Blocked {
                blockers: reasons.into_iter().map(Into::into).collect(),
                message,
            },
            core::Error::Apple(core::AppleError::SignInNeeded(_)) => {
                EngineError::AppleSignInNeeded { message }
            }
            core::Error::Apple(core::AppleError::NotEntitled) => {
                EngineError::GptkNotEntitled { message }
            }
            core::Error::Apple(core::AppleError::NoGptkListed) => {
                EngineError::NoGptkListed { message }
            }
            core::Error::Cancelled => EngineError::Cancelled { message },
            core::Error::LicenceNotAgreed { version } => {
                EngineError::GptkLicenceNotAgreed { version, message }
            }
            core::Error::Udif(core::UdifError::Licence { .. }) => {
                EngineError::GptkLicenceUnreadable { message }
            }
            core::Error::NothingNamed => EngineError::NothingNamed { message },
            core::Error::Io { .. }
            | core::Error::BottleConfig { .. }
            | core::Error::Identity { .. }
            | core::Error::NoHome
            | core::Error::NotShaderCacheSize { .. }
            | core::Error::NotSampleDisk { .. }
            | core::Error::OffSampleDisk { .. }
            | core::Error::Apple(_)
            | core::Error::Dmg(_)
            // An image that is no disk image is a failed download, not a
            // licence to ask about.
            | core::Error::Udif(core::UdifError::Io { .. } | core::UdifError::NotImage { .. })
            | core::Error::Payload(_)
            | core::Error::Signing(_)
            | core::Error::Dxmt(_) => EngineError::Failed { message },
        }
    }
}

/// Apple's answers take the same cases as when a job meets them.
impl From<core::AppleError> for EngineError {
    fn from(error: core::AppleError) -> Self {
        core::Error::Apple(error).into()
    }
}

/// GitHub's answers reach the app as failures with their sentence; none
/// asks the window for anything but trying again.
impl From<core::GithubError> for EngineError {
    fn from(error: core::GithubError) -> Self {
        EngineError::Failed {
            message: error.to_string(),
        }
    }
}

/// Why the app's key store could not load or save the signing key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum KeyStoreError {
    #[error("{message}")]
    Failed { message: String },
}

/// A Swift error the key store did not declare still reaches the engine,
/// as its sentence.
impl From<uniffi::UnexpectedUniFFICallbackError> for KeyStoreError {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        KeyStoreError::Failed {
            message: error.reason,
        }
    }
}

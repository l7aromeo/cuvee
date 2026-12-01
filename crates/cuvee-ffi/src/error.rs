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
    /// Patching must not start now; nothing was touched.
    #[error("{message}")]
    Blocked {
        blockers: Vec<Blocker>,
        message: String,
    },
    /// Anything else: a file that could not be read or written, a bottle's
    /// settings that could not be edited.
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
            core::Error::Blocked { reasons } => EngineError::Blocked {
                blockers: reasons.into_iter().map(Into::into).collect(),
                message,
            },
            core::Error::Io { .. }
            | core::Error::BottleConfig { .. }
            | core::Error::Identity { .. }
            | core::Error::NoHome => EngineError::Failed { message },
        }
    }
}

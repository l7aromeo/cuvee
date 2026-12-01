//! The Swift-facing surface of `cuvee-core`.
//!
//! Thin on purpose: each export calls one engine function and copies what it
//! returned into a shape Swift can hold. Every decision (which files a job
//! touches, in what order, what a target's outcome is) is the engine's.
//!
//! Every call blocks until the engine is done, and a job calls its listener
//! on the calling thread before it returns.
//!
//! UniFFI's generated scaffolding needs unsafe code, which is why the
//! workspace's `unsafe_code` lint is not inherited here.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod error;
mod types;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cuvee_core as core;

pub use error::EngineError;
pub use types::{
    Backend, Blocker, BlockerKind, Bottle, BottleChange, BottleIdentity, BottleResult,
    DllSignature, FileOutcome, FileReport, FileState, GptkFolder, GptkKind, GptkResult, GptkSource,
    JobReport, PatchReport, PatchSummary, Runner, RunnerKind, RunnerResult, SignatureState,
    TargetOutcome,
};

uniffi::setup_scaffolding!();

/// Version of the patching engine the app was built with.
#[uniffi::export]
pub fn core_version() -> String {
    core::version().to_owned()
}

/// Hears what a running job does. Implemented in Swift; called on the
/// thread that started the job, and never after the job has returned.
#[uniffi::export(with_foreign)]
pub trait JobListener: Send + Sync {
    /// The job started a step, such as "Patching Wine".
    fn step(&self, text: String);
    /// A line for the log.
    fn log(&self, line: String);
    /// One target of the job is done. Each target is reported exactly once:
    /// the runner first, then each bottle in the order given.
    fn target_finished(&self, path: String, outcome: TargetOutcome);
}

/// Hands the engine's progress to a [`JobListener`].
struct Listening(Arc<dyn JobListener>);

impl core::JobSink for Listening {
    fn step(&self, text: &str) {
        self.0.step(text.to_owned());
    }

    fn log(&self, line: &str) {
        self.0.log(line.to_owned());
    }

    fn target_finished(&self, path: &Path, outcome: &core::TargetOutcome) {
        self.0
            .target_finished(types::text(path), outcome.clone().into());
    }
}

/// The patching engine for one user's folders.
#[derive(uniffi::Object)]
pub struct CuveeEngine {
    engine: core::Engine,
}

#[uniffi::export]
impl CuveeEngine {
    /// The engine for the user running the app: their applications, their
    /// CrossOver bottle folder, Yaagl's folders, and Cuvee's own folder for
    /// kept originals.
    #[uniffi::constructor]
    pub fn for_current_user() -> Result<Arc<Self>, EngineError> {
        let paths = core::Paths::for_current_user()?;
        Ok(Arc::new(CuveeEngine {
            engine: core::Engine::new(paths),
        }))
    }

    /// An engine that takes `home` as the home folder and looks for apps
    /// only in `applications`. For tests, which must never see what is
    /// installed on the machine they run on.
    #[uniffi::constructor]
    pub fn in_folders(home: String, applications: Vec<String>) -> Arc<Self> {
        let mut paths = core::Paths::under_home(Path::new(&home));
        paths.applications = applications.into_iter().map(PathBuf::from).collect();
        Arc::new(CuveeEngine {
            engine: core::Engine::new(paths),
        })
    }

    /// Every runner found in its usual place.
    pub fn runners(&self) -> Vec<Runner> {
        self.engine.runners().into_iter().map(Into::into).collect()
    }

    /// The runner at a path the user picked.
    pub fn inspect_runner(&self, path: String) -> Result<Runner, EngineError> {
        Ok(self.engine.inspect_runner(Path::new(&path))?.into())
    }

    /// Every bottle in the bottle folder.
    pub fn bottles(&self) -> Result<Vec<Bottle>, EngineError> {
        Ok(self.engine.bottles()?.into_iter().map(Into::into).collect())
    }

    /// The bottle at a path the user picked, judged as [`Self::bottles`]
    /// judges the ones it finds.
    pub fn inspect_bottle(&self, path: String) -> Result<Bottle, EngineError> {
        Ok(self.engine.bottle_at(Path::new(&path))?.into())
    }

    /// Makes a runner report its family's NVIDIA card and gives the listed
    /// bottles the matching settings. A runner without bottles, such as
    /// Yaagl, takes an empty list: its settings are part of the runner.
    pub fn apply_identity(
        &self,
        runner: String,
        bottles: Vec<String>,
        listener: Arc<dyn JobListener>,
    ) -> Result<JobReport, EngineError> {
        let bottles: Vec<PathBuf> = bottles.into_iter().map(PathBuf::from).collect();
        let report =
            self.engine
                .apply_identity(Path::new(&runner), &bottles, &Listening(listener))?;
        Ok(report.into())
    }

    /// Puts a runner's original files back and takes the identity out of the
    /// listed bottles, where no other install still needs it there.
    pub fn restore_identity(
        &self,
        runner: String,
        bottles: Vec<String>,
        listener: Arc<dyn JobListener>,
    ) -> Result<JobReport, EngineError> {
        let bottles: Vec<PathBuf> = bottles.into_iter().map(PathBuf::from).collect();
        let report =
            self.engine
                .restore_identity(Path::new(&runner), &bottles, &Listening(listener))?;
        Ok(report.into())
    }
}

#[cfg(test)]
mod tests;

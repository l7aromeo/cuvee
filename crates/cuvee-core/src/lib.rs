//! Finds Wine-based game runners on a Mac (CrossOver, Yaagl) and patches them:
//! the GPU identity Wine reports, Apple's Game Porting Toolkit, and DXMT.
//!
//! Everything here is plain Rust with no knowledge of the app; `cuvee-ffi`
//! exposes it to Swift.

mod app_management;
mod apple;
mod authenticode;
mod bottle;
mod certstore;
mod crossover;
mod digest;
mod dmg;
mod downloads;
mod dxmt;
mod engine;
mod error;
mod fsx;
mod games_see;
mod github;
mod gptk;
mod identity;
mod jobs;
mod macho;
mod macos;
mod net;
mod patch;
mod paths;
mod pattern;
#[cfg(test)]
mod real;
mod report;
mod runner;
mod signing;
mod sites;
#[cfg(any(test, feature = "test-support"))]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test support: a panic is the test's failure"
)]
pub mod testing;
mod winereg;
mod yaagl;

pub use crate::authenticode::{AuthenticodeError, SignatureState, pe_signature, sign_pe};
pub use apple::{
    AppleClient, AppleCookie, AppleCookies, AppleError, AppleRefusal, GPTK_NAME_PREFIX,
    GptkRelease, ListingDate, ListingError, gptk_releases,
};
pub use bottle::{Backend, Bottle, BottleChange, BottleIdentity};
pub use certstore::{RootTrust, TRUSTED_ROOT, thumbprint};
pub use crossover::{
    CrossOverInstall, GptkDir, ProcessProbe, Ps, QuitOutcome, QuitResult, WineProcess,
};
pub use dmg::{Attached, DmgError, sweep as sweep_mounts};
pub use dxmt::{DxmtError, DxmtPayload, DxmtSource, DxmtView, NvapiIdentity};
pub use engine::Engine;
pub use error::{Blocker, Error, Result};
pub use games_see::{GamesSee, Layer, LayerReport, NamedGame, Remedy, Unsupported, Verdict};
pub use github::{
    DxmtBuild, DxmtBuilds, DxmtCommitBuild, DxmtRelease, GithubClient, GithubError, ReleaseAsset,
    RunArtifact, WithheldBuild,
};
pub use gptk::mirror::{Copier, MirroredDll};
pub use gptk::{
    DllSignature, GptkKind, GptkSource, GptkVersion, Payload, PayloadError, Prerelease, Verifier,
};
pub use identity::{Card, DriverVersion, GpuIdentity, NVIDIA_VENDOR_ID, arch};
pub use jobs::{
    BottleResult, CancelToken, DxmtBottleResult, DxmtJobReport, DxmtRunnerResult, GptkBottleResult,
    GptkInstallResult, GptkJobReport, GptkResult, JobReport, JobSink, NoSink, RunnerResult,
    TargetOutcome, fold,
};
pub use net::{Download, DownloadProgress};
pub use patch::{Codesign, Signer};
pub use paths::Paths;
pub use report::{FileReport, FileState, Outcome, Report, Summary};
pub use runner::{GptkView, Runner, RunnerKind};
pub use signing::{
    KEY_BITS, KeyStore, MemoryKeyStore, Origin, SigningError, SigningIdentity, load_or_create,
};
pub use yaagl::YaaglInstall;

/// Version of the patching engine, shown in the app's About panel.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_the_package_version() {
        assert_eq!(version(), env!("CARGO_PKG_VERSION"));
    }
}

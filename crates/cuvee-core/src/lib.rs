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
mod crash_handlers;
mod crossover;
mod digest;
mod dmg;
mod downloads;
mod dxmt;
mod engine;
mod error;
mod frame_generation;
mod front;
mod fsx;
mod games_see;
mod github;
mod gptk;
pub mod gptk_words;
mod gst_plugin;
mod identity;
mod jobs;
mod macho;
mod macos;
mod net;
mod ntdll;
mod patch;
mod paths;
mod pattern;
mod pe;
mod reach;
#[cfg(test)]
mod real;
mod report;
mod rosetta_cpu;
mod runner;
mod sample_launch;
mod script;
mod shader_cache;
mod signing;
mod sites;
mod udif;
/// Found by `just check-release-lib` in an engine library built with test
/// support, whichever part of that support the library still holds:
/// `#[used]` keeps it whether anything reads it or not.
#[cfg(feature = "test-support")]
#[used]
static CUVEE_TEST_SUPPORT: u8 = 0;
mod launcher_env;
mod library;
#[cfg(any(test, feature = "test-support"))]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test support: a panic is the test's failure"
)]
pub mod testing;
mod video_decoder;
mod wineloader;
mod winereg;
mod yaagl;

pub use crate::authenticode::SignatureState;
pub use apple::{
    AppleClient, AppleCookie, AppleCookies, AppleError, AppleRefusal, GPTK_NAME_PREFIX,
    GptkRelease, ListingDate,
};
pub use bottle::{Backend, Bottle, BottleChange, BottleIdentity};
pub use crash_handlers::{LeftHandler, REUSE_OPEN_FILES};
pub use crossover::{OpenFiles, ProcessProbe, QuitOutcome, QuitResult, WineProcess};
pub use dxmt::{DxmtArmView, DxmtError, DxmtSource, DxmtView, NVAPI_AS_SHIPPED, NvapiIdentity};
pub use engine::{Engine, RunnerRunning};
pub use error::{Blocker, Error, Result};
pub use frame_generation::FrameGenerationView;
pub use front::{Cover as FrontCover, LIBRARY_TERMS, LeftOut as FrontLeftOut, View as FrontView};
pub use games_see::{
    GamesSee, Layer, LayerReport, NamedGame, Remedy, Unsupported, Verdict, shown_driver,
};
pub use github::{
    DxmtBuild, DxmtBuilds, DxmtCommitBuild, DxmtRelease, GithubClient, GithubError, IntelOnlyBuild,
    ReleaseAsset, RunArtifact, WithheldBuild, WithheldRelease,
};
pub use gptk::mirror::{Copier, MirroredDll};
pub use gptk::{DllSignature, GptkKind, GptkLicence, GptkSource, GptkVersion, Payload};
pub use identity::{Card, GpuIdentity};
pub use jobs::{
    BottleResult, CancelToken, DxmtBottleResult, DxmtBottles, DxmtJobReport, DxmtRunnerResult,
    GptkBottleResult, GptkBottles, GptkInstallResult, GptkJobReport, GptkResult, JobReport,
    JobSink, RunnerResult, TargetOutcome, bottle_left_alone,
};
pub use paths::{Paths, sample_disk};
pub use reach::{GraphicsLayer, Reach, Reaches};
pub use report::{FileReport, FileState, Outcome, Report, Summary};
pub use runner::{Arch, CrossArchitectureView, GptkView, Runner, RunnerKind};
pub use sample_launch::sample_launch;
pub use shader_cache::{
    Cover as ShaderCacheCover, LeftOut as ShaderCacheLeftOut, ShaderCacheSize, ShaderCacheView,
};
pub use signing::{KeyStore, SigningError};
pub use udif::{Licence, UdifError};

/// Version of the patching engine; the app's tests check the bindings reach it.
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

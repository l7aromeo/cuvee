//! What the engine reports, in shapes Swift can hold: the types of
//! `cuvee-core` with paths as text. Nothing here decides anything; each
//! conversion copies what the engine said.

use std::path::Path;

use cuvee_core as core;

/// A path as text. macOS file names are valid Unicode, so nothing is lost.
pub(crate) fn text(path: &Path) -> String {
    path.display().to_string()
}

/// A card a runner can be made to report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum Card {
    Rtx4090,
    Rtx5090,
    Rtx4070,
    Rtx4080,
}

impl From<core::Card> for Card {
    fn from(card: core::Card) -> Self {
        match card {
            core::Card::Rtx4090 => Card::Rtx4090,
            core::Card::Rtx5090 => Card::Rtx5090,
            core::Card::Rtx4070 => Card::Rtx4070,
            core::Card::Rtx4080 => Card::Rtx4080,
        }
    }
}

impl From<Card> for core::Card {
    fn from(card: Card) -> Self {
        match card {
            Card::Rtx4090 => core::Card::Rtx4090,
            Card::Rtx5090 => core::Card::Rtx5090,
            Card::Rtx4070 => core::Card::Rtx4070,
            Card::Rtx4080 => core::Card::Rtx4080,
        }
    }
}

/// A runner a job names, with the card it is to report.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RunnerCard {
    pub runner: String,
    pub card: Card,
}

/// The CrossOver bottles a DXMT job names, and the CrossOver whose DXMT
/// they take: the one whose page they were picked on.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DxmtBottles {
    pub source: String,
    pub bottles: Vec<String>,
}

/// The CrossOver bottles a GPTK job names, and the CrossOver whose GPTK
/// they take: the one whose page they were picked on.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct GptkBottles {
    pub source: String,
    pub bottles: Vec<String>,
}

/// Each runner of `picked` as a path, with its card.
pub(crate) fn runner_cards(picked: Vec<RunnerCard>) -> Vec<(std::path::PathBuf, core::Card)> {
    picked
        .into_iter()
        .map(|p| (std::path::PathBuf::from(p.runner), p.card.into()))
        .collect()
}

/// How one version stands to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum VersionOrder {
    Older,
    Newer,
}

/// The processor a bottle's Wine runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Arch {
    Intel,
    Arm,
}

impl From<core::Arch> for Arch {
    fn from(arch: core::Arch) -> Self {
        match arch {
            core::Arch::Intel => Arch::Intel,
            core::Arch::Arm => Arch::Arm,
        }
    }
}

/// Which family of Wine runner an install belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RunnerKind {
    CrossOver,
    Yaagl,
}

impl From<core::RunnerKind> for RunnerKind {
    fn from(kind: core::RunnerKind) -> Self {
        match kind {
            core::RunnerKind::CrossOver => RunnerKind::CrossOver,
            core::RunnerKind::Yaagl => RunnerKind::Yaagl,
        }
    }
}

/// What one file holds where the identity goes: a binary at its patch
/// sites, a settings file in its identity keys.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FileState {
    Missing,
    Original,
    Patched,
    /// Patched, but its signature does not verify: macOS will not load it.
    PatchedUnsigned,
    PatchedEarlierIdentity,
    PartlyPatched,
    /// A settings file holds the user's own values for these keys, which are
    /// kept; the rest is set. The engine counts it as patched.
    OwnValues {
        keys: Vec<String>,
    },
    /// Cuvee mirrored this file and something has replaced it since; Apply
    /// puts it back.
    Reverted,
    Unrecognised {
        reason: String,
        /// The patch site no known build was found at; none when the file
        /// is unknown for any other reason.
        site: Option<String>,
    },
    /// Holds Cuvee's lines as another version of Cuvee wrote them, which
    /// this version can't change.
    AnotherVersion {
        reason: String,
    },
}

impl From<core::FileState> for FileState {
    fn from(state: core::FileState) -> Self {
        match state {
            core::FileState::Missing => FileState::Missing,
            core::FileState::Original => FileState::Original,
            core::FileState::Patched => FileState::Patched,
            core::FileState::PatchedUnsigned => FileState::PatchedUnsigned,
            core::FileState::PatchedEarlierIdentity => FileState::PatchedEarlierIdentity,
            core::FileState::PartlyPatched => FileState::PartlyPatched,
            core::FileState::OwnValues { keys } => FileState::OwnValues { keys },
            core::FileState::Reverted => FileState::Reverted,
            core::FileState::Unrecognised { reason, site } => {
                FileState::Unrecognised { reason, site }
            }
            core::FileState::AnotherVersion { reason } => FileState::AnotherVersion { reason },
        }
    }
}

/// What an operation did to one file.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FileOutcome {
    Unchanged,
    Patched,
    /// It was patched already and only lacked a valid signature.
    Resigned,
    /// Settings the engine wrote were taken out again.
    Removed,
    Restored {
        /// Whether codesign accepts the original that was put back.
        signature_verified: bool,
    },
    Refused {
        reason: String,
    },
    Failed {
        reason: String,
    },
}

impl From<core::Outcome> for FileOutcome {
    fn from(outcome: core::Outcome) -> Self {
        match outcome {
            core::Outcome::Unchanged => FileOutcome::Unchanged,
            core::Outcome::Patched => FileOutcome::Patched,
            core::Outcome::Resigned => FileOutcome::Resigned,
            core::Outcome::Removed => FileOutcome::Removed,
            core::Outcome::Restored { signature_verified } => {
                FileOutcome::Restored { signature_verified }
            }
            core::Outcome::Refused { reason } => FileOutcome::Refused { reason },
            core::Outcome::Failed { reason } => FileOutcome::Failed { reason },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FileReport {
    /// Short name of the binary, such as `winemac.so`.
    pub label: String,
    pub path: String,
    pub before: FileState,
    pub after: FileState,
    pub outcome: FileOutcome,
    /// A sentence to show beside the outcome, such as that a patch was
    /// redone from the installed file because no original is kept.
    #[uniffi(default = None)]
    pub note: Option<String>,
}

impl From<core::FileReport> for FileReport {
    fn from(report: core::FileReport) -> Self {
        FileReport {
            label: report.label,
            path: text(&report.path),
            before: report.before.into(),
            after: report.after.into(),
            outcome: report.outcome.into(),
            note: report.note,
        }
    }
}

/// The state of one patch as a whole, derived by the engine from its files.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PatchSummary {
    Original,
    Patched,
    PatchedUnsigned,
    PatchedEarlierIdentity,
    PartlyPatched,
    Unsupported { reason: String },
    Missing,
}

impl From<core::Summary> for PatchSummary {
    fn from(summary: core::Summary) -> Self {
        match summary {
            core::Summary::Original => PatchSummary::Original,
            core::Summary::Patched => PatchSummary::Patched,
            core::Summary::PatchedUnsigned => PatchSummary::PatchedUnsigned,
            core::Summary::PatchedEarlierIdentity => PatchSummary::PatchedEarlierIdentity,
            core::Summary::PartlyPatched => PatchSummary::PartlyPatched,
            core::Summary::Unsupported { reason } => PatchSummary::Unsupported { reason },
            core::Summary::Missing => PatchSummary::Missing,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PatchReport {
    pub files: Vec<FileReport>,
    pub summary: PatchSummary,
}

impl From<core::Report> for PatchReport {
    fn from(report: core::Report) -> Self {
        PatchReport {
            files: report.files.into_iter().map(Into::into).collect(),
            summary: report.summary.into(),
        }
    }
}

/// Which condition stops patching; the sentence is in [`Blocker::message`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum BlockerKind {
    Running,
    CannotCheckRunning,
    AwaitingFirstLaunch,
    NotWritable,
    /// macOS refused a write inside another app's bundle because Cuvee does
    /// not have App Management; the path is the bundle.
    NeedsAppManagement,
    /// A volume lacks the space an install needs; the sentence gives both
    /// sizes.
    NotEnoughSpace,
}

/// A reason patching must not start now.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Blocker {
    pub kind: BlockerKind,
    /// The app or the file the reason is about.
    pub path: String,
    /// The engine's sentence, saying what to do about it.
    pub message: String,
}

impl From<core::Blocker> for Blocker {
    fn from(blocker: core::Blocker) -> Self {
        let message = blocker.to_string();
        let (kind, path) = match &blocker {
            core::Blocker::Running { app } => (BlockerKind::Running, app),
            // The process, its pid and what to do are in the message.
            core::Blocker::InUse { app, .. } => (BlockerKind::Running, app),
            core::Blocker::CannotCheckRunning { app, .. } => (BlockerKind::CannotCheckRunning, app),
            core::Blocker::AwaitingFirstLaunch { app } => (BlockerKind::AwaitingFirstLaunch, app),
            core::Blocker::NotWritable { path } => (BlockerKind::NotWritable, path),
            core::Blocker::NeedsAppManagement { app } => (BlockerKind::NeedsAppManagement, app),
            core::Blocker::NotEnoughSpace { path, .. } => (BlockerKind::NotEnoughSpace, path),
        };
        Blocker {
            kind,
            path: text(path),
            message,
        }
    }
}

/// Which of CrossOver's GPTK folders this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum GptkKind {
    /// `apple_gptk`, which CrossOver uses and Cuvee installs into.
    Current,
    /// Another, such as `apple_gptk3`; shown, never changed.
    Fallback,
}

impl From<core::GptkKind> for GptkKind {
    fn from(kind: core::GptkKind) -> Self {
        match kind {
            core::GptkKind::Current => GptkKind::Current,
            core::GptkKind::Fallback => GptkKind::Fallback,
        }
    }
}

/// Where the GPTK in a folder came from.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum GptkSource {
    /// As CrossOver shipped it.
    CodeWeavers,
    /// Installed by Cuvee, and unchanged since but for the identity.
    Cuvee { release: String },
    /// Installed by an earlier tool, which left its stamp.
    EarlierTool { stamp: String },
    /// None of these; the reason says what is unlike them.
    Unrecognised { reason: String },
}

impl From<core::GptkSource> for GptkSource {
    fn from(source: core::GptkSource) -> Self {
        match source {
            core::GptkSource::CodeWeavers => GptkSource::CodeWeavers,
            core::GptkSource::Cuvee { release } => GptkSource::Cuvee { release },
            core::GptkSource::EarlierTool { stamp } => GptkSource::EarlierTool { stamp },
            core::GptkSource::Unrecognised { reason } => GptkSource::Unrecognised { reason },
        }
    }
}

/// Where a GPTK build stands with the licence its image carries.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum GptkLicence {
    /// The image is not kept, so its licence is unknown until it is
    /// downloaded.
    NotKept,
    /// The image carries no licence.
    Unlicensed,
    /// The user agreed to this build's licence.
    Agreed,
    /// A licence the user has not agreed to: `build`, the image's SHA-256,
    /// which agreeing names, and the licence as an RTF document.
    Asks { build: String, rtf: Vec<u8> },
}

impl From<core::GptkLicence> for GptkLicence {
    fn from(licence: core::GptkLicence) -> Self {
        match licence {
            core::GptkLicence::NotKept => GptkLicence::NotKept,
            core::GptkLicence::Unlicensed => GptkLicence::Unlicensed,
            core::GptkLicence::Agreed => GptkLicence::Agreed,
            core::GptkLicence::Asks { build, licence } => GptkLicence::Asks {
                build,
                rtf: licence.rtf,
            },
        }
    }
}

/// Whose Authenticode signature a Windows DLL carries.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SignatureState {
    Unsigned,
    /// Signed by Cuvee's own chain, and unchanged since.
    Ours,
    /// Signed by someone else, such as Apple or CodeWeavers.
    Others,
    /// Names Cuvee's root but does not hold; the reason says why.
    Invalid {
        why: String,
    },
}

impl From<core::SignatureState> for SignatureState {
    fn from(state: core::SignatureState) -> Self {
        match state {
            core::SignatureState::Unsigned => SignatureState::Unsigned,
            core::SignatureState::Ours => SignatureState::Ours,
            core::SignatureState::Others => SignatureState::Others,
            core::SignatureState::Invalid { why } => SignatureState::Invalid { why },
        }
    }
}

/// One of a GPTK folder's Windows DLLs and whose signature it carries.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DllSignature {
    /// The file's name, such as `dxgi.dll`.
    pub label: String,
    pub path: String,
    pub state: SignatureState,
}

impl From<core::DllSignature> for DllSignature {
    fn from(dll: core::DllSignature) -> Self {
        DllSignature {
            label: dll.label,
            path: text(&dll.path),
            state: dll.state.into(),
        }
    }
}

/// One folder of a runner that holds a D3DMetal.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct GptkFolder {
    pub dir: String,
    pub d3dmetal_version: Option<String>,
    /// State of the GPU identity in its D3DMetal.
    pub identity: PatchReport,
    /// The card D3DMetal reports, when it holds one of Cuvee's.
    pub card: Option<Card>,
    pub kind: GptkKind,
    pub source: GptkSource,
    /// Whether CrossOver's own GPTK is kept for this version, so Restore can
    /// put it back.
    pub original_kept: bool,
    pub dlls: Vec<DllSignature>,
    /// Whether it holds the DLLs Arm bottles take.
    pub serves_arm: bool,
    /// The CrossArchitecture folder an install into this folder changes
    /// with it, where CrossOver has one.
    pub cross_architecture: Option<CrossArchitectureFolder>,
}

/// CrossOver's `apple_crossarchitecture`, as found on disk.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CrossArchitectureFolder {
    pub dir: String,
    pub source: GptkSource,
    /// Whether CrossOver's own is kept for this version, so Restore can
    /// put it back.
    pub original_kept: bool,
}

impl From<core::CrossArchitectureView> for CrossArchitectureFolder {
    fn from(view: core::CrossArchitectureView) -> Self {
        CrossArchitectureFolder {
            dir: text(&view.dir),
            source: view.source.into(),
            original_kept: view.original_kept,
        }
    }
}

impl From<core::GptkView> for GptkFolder {
    fn from(view: core::GptkView) -> Self {
        GptkFolder {
            dir: text(&view.dir),
            d3dmetal_version: view.d3dmetal_version,
            identity: view.identity.into(),
            card: view.card.map(Into::into),
            kind: view.kind.into(),
            source: view.source.into(),
            original_kept: view.original_kept,
            dlls: view.dlls.into_iter().map(Into::into).collect(),
            serves_arm: view.serves_arm,
            cross_architecture: view.cross_architecture.map(Into::into),
        }
    }
}

/// The switch that has games keep more compiled shaders, on one CrossOver.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ShaderCache {
    /// State of the files for Intel bottles, "ntdll.so (x86_64)",
    /// "cuvee.dylib" and "cuvee.conf", then of those for Arm ones where the
    /// runner has any: "ntdll.so (arm64)", "cv" and "cuvee.conf (arm64)".
    /// The files of a kind that is left out and not on read as
    /// unrecognised, and the summary leaves them out unless no kind is
    /// covered or on: only then is it unsupported for being left out.
    pub report: PatchReport,
    /// The size on disk in MiB; absent when the switch is off, the two
    /// kinds hold different sizes, or one holds a size Cuvee never writes.
    pub size_mib: Option<u32>,
    pub intel: ShaderCacheCover,
    pub arm: ShaderCacheCover,
    /// Bytes free on the volume macOS keeps compiled shaders on; absent
    /// when it cannot be read.
    pub free_bytes: Option<u64>,
}

/// Whether one kind of bottle can get the bigger limit, whether or not the
/// switch is on.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ShaderCacheCover {
    Covered,
    /// The runner runs no such bottles.
    Absent,
    LeftOut {
        why: ShaderCacheLeftOut,
    },
}

/// Why one kind of bottle cannot get the bigger limit. Each reason is a
/// clause.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ShaderCacheLeftOut {
    /// Its ntdll.so has no room to load Cuvee's library.
    NoRoom,
    /// The switch would write `file`, which is not one Cuvee knows.
    UnknownFile { file: String, reason: String },
    /// The limit was not found in this Mac's Metal. Where the switch is on
    /// already, it has no effect.
    LimitNotFound { reason: String },
    /// This Mac's Metal could not be looked at.
    NotChecked { reason: String },
}

impl From<core::ShaderCacheView> for ShaderCache {
    fn from(view: core::ShaderCacheView) -> Self {
        ShaderCache {
            report: view.report.into(),
            size_mib: view.size.map(core::ShaderCacheSize::mib),
            intel: view.intel.into(),
            arm: view.arm.into(),
            free_bytes: view.free_bytes,
        }
    }
}

impl From<core::ShaderCacheCover> for ShaderCacheCover {
    fn from(cover: core::ShaderCacheCover) -> Self {
        match cover {
            core::ShaderCacheCover::Covered => ShaderCacheCover::Covered,
            core::ShaderCacheCover::Absent => ShaderCacheCover::Absent,
            core::ShaderCacheCover::LeftOut(why) => ShaderCacheCover::LeftOut { why: why.into() },
        }
    }
}

impl From<core::ShaderCacheLeftOut> for ShaderCacheLeftOut {
    fn from(why: core::ShaderCacheLeftOut) -> Self {
        use core::ShaderCacheLeftOut as Why;
        match why {
            Why::NoRoom => ShaderCacheLeftOut::NoRoom,
            Why::UnknownFile { file, reason } => ShaderCacheLeftOut::UnknownFile { file, reason },
            Why::LimitNotFound { reason } => ShaderCacheLeftOut::LimitNotFound { reason },
            Why::NotChecked { reason } => ShaderCacheLeftOut::NotChecked { reason },
        }
    }
}

/// The switch that fixes ray tracing crashes, on one CrossOver.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RayTracing {
    /// State of the files for Intel bottles, "ntdll.so (x86_64)",
    /// "cuvee.dylib", "cuvee-d3dmetal.dylib" and "cuvee.conf", then of those
    /// for Arm ones where the runner has any that load D3DMetal: "ntdll.so
    /// (arm64)", "cv", "cuvee-d3dmetal.dylib (arm64)" and "cuvee.conf
    /// (arm64)". The files of a kind that is left out and not on read as
    /// unrecognised, and the summary leaves them out unless no kind is
    /// covered or on: only then is it unsupported for being left out.
    pub report: PatchReport,
    pub intel: FrontCover,
    pub arm: FrontCover,
}

/// The switch that has Cuvee's library in front of D3DMetal make the frames of
/// multi frame generation, on one CrossOver.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FrameGeneration {
    /// State of the files, the same ones as [`RayTracing::report`]'s.
    pub report: PatchReport,
    /// How its frames go out, by the settings of each kind of bottle it is
    /// on for, "cuvee.conf" and "cuvee.conf (arm64)": patched where they are
    /// left unpaced, original while they are paced, the default.
    pub unpaced: PatchReport,
    pub intel: FrontCover,
    pub arm: FrontCover,
    /// Why this Mac keeps it from working, as a sentence: DLSS is off.
    /// Absent where it can work.
    pub dlss_off: Option<String>,
}

impl From<core::FrameGenerationView> for FrameGeneration {
    fn from(view: core::FrameGenerationView) -> Self {
        FrameGeneration {
            report: view.front.report.into(),
            unpaced: view.unpaced.into(),
            intel: view.front.intel.into(),
            arm: view.front.arm.into(),
            dlss_off: view.dlss_off,
        }
    }
}

/// Whether one kind of bottle can have D3DMetal opened through Cuvee's
/// library in front of it, which some switches are parts of, whether or not
/// one is on.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FrontCover {
    Covered,
    /// The runner runs no such bottles, or loads no D3DMetal in them.
    Absent,
    LeftOut {
        why: FrontLeftOut,
    },
}

/// Why one kind of bottle cannot. Each reason is a clause. Where a switch is
/// on already and D3DMetal is why, it has no effect.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FrontLeftOut {
    /// Its ntdll.so has no room to load Cuvee's library.
    NoRoom,
    /// The switch would write `file`, which is not one Cuvee knows.
    UnknownFile { file: String, reason: String },
    /// The runner has no D3DMetal.
    NoD3dMetal,
    /// Its D3DMetal is too old for the library, as those before GPTK 4.0
    /// beta 4 are.
    TooOld,
    /// `file` of its D3DMetal is not built as Cuvee knows it.
    UnknownD3dMetal { file: String, reason: String },
}

impl From<core::FrontView> for RayTracing {
    fn from(view: core::FrontView) -> Self {
        RayTracing {
            report: view.report.into(),
            intel: view.intel.into(),
            arm: view.arm.into(),
        }
    }
}

impl From<core::FrontCover> for FrontCover {
    fn from(cover: core::FrontCover) -> Self {
        match cover {
            core::FrontCover::Covered => FrontCover::Covered,
            core::FrontCover::Absent => FrontCover::Absent,
            core::FrontCover::LeftOut(why) => FrontCover::LeftOut { why: why.into() },
        }
    }
}

impl From<core::FrontLeftOut> for FrontLeftOut {
    fn from(why: core::FrontLeftOut) -> Self {
        use core::FrontLeftOut as Why;
        match why {
            Why::NoRoom => FrontLeftOut::NoRoom,
            Why::UnknownFile { file, reason } => FrontLeftOut::UnknownFile { file, reason },
            Why::NoD3dMetal => FrontLeftOut::NoD3dMetal,
            Why::TooOld => FrontLeftOut::TooOld,
            Why::UnknownD3dMetal { file, reason } => FrontLeftOut::UnknownD3dMetal { file, reason },
        }
    }
}

/// A graphics layer a switch works with alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum GraphicsLayer {
    D3dMetal,
    Dxmt,
}

/// What one switch reaches on one runner, whether it is on or off: the
/// kinds of bottle it changes something for, and the only layer whose
/// games it helps where there is one. A switch Cuvee does not support
/// there reaches nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct Reach {
    pub intel: bool,
    pub arm: bool,
    pub layer: Option<GraphicsLayer>,
}

/// What each switch of the Fixes and features row reaches on one
/// CrossOver.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct Reaches {
    pub wineloader: Reach,
    pub launcher_env: Reach,
    pub cpu_features: Reach,
    pub shader_cache: Reach,
    pub ray_tracing: Reach,
    pub video_decoder: Reach,
    pub frame_generation: Reach,
}

impl From<core::GraphicsLayer> for GraphicsLayer {
    fn from(layer: core::GraphicsLayer) -> Self {
        match layer {
            core::GraphicsLayer::D3dMetal => GraphicsLayer::D3dMetal,
            core::GraphicsLayer::Dxmt => GraphicsLayer::Dxmt,
        }
    }
}

impl From<core::Reach> for Reach {
    fn from(reach: core::Reach) -> Self {
        Reach {
            intel: reach.intel,
            arm: reach.arm,
            layer: reach.layer.map(Into::into),
        }
    }
}

impl From<core::Reaches> for Reaches {
    fn from(reach: core::Reaches) -> Self {
        Reaches {
            wineloader: reach.wineloader.into(),
            launcher_env: reach.launcher_env.into(),
            cpu_features: reach.cpu_features.into(),
            shader_cache: reach.shader_cache.into(),
            ray_tracing: reach.ray_tracing.into(),
            frame_generation: reach.frame_generation.into(),
            video_decoder: reach.video_decoder.into(),
        }
    }
}

/// One runner with everything the window shows about it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Runner {
    pub kind: RunnerKind,
    pub name: String,
    pub path: String,
    pub version: Option<String>,
    pub wine_version: Option<String>,
    /// State of the GPU identity in Wine's own files.
    pub wine: PatchReport,
    /// The card Wine reports, when every file holds one of Cuvee's; `wine`
    /// is judged against it, or against the default card without one.
    pub card: Option<Card>,
    /// The card an earlier tool's identity in Wine names, when Wine holds
    /// one and the card is known.
    pub earlier_card: Option<Card>,
    pub gptk: Vec<GptkFolder>,
    pub dxmt_present: bool,
    /// Whether the runner runs Arm bottles beside Intel ones.
    pub arm_bottles: bool,
    /// Whether its Arm bottles may run D3DMetal: its arm64 Wine loads it.
    pub d3dmetal_in_arm: bool,
    /// The backend the runner runs every game with, where the runner and
    /// not a bottle chooses it; absent for CrossOver and when it cannot be
    /// read.
    pub render_backend: Option<Backend>,
    /// State of the files that hide WINELOADER from games; absent for
    /// Yaagl.
    pub wineloader: Option<PatchReport>,
    /// State of the launcher's patch that starts launcher apps with the
    /// bottle's variables; absent for Yaagl.
    pub launcher_env: Option<PatchReport>,
    /// State of ntdll.so with Cuvee's library and its settings beside it,
    /// which fill in the CPU features Rosetta lacks for Intel bottles:
    /// "ntdll.so (x86_64)", "cuvee.dylib", then "cuvee.conf"; absent for
    /// Yaagl.
    pub cpu_features: Option<PatchReport>,
    /// Whether games may keep more compiled shaders than macOS lets them;
    /// absent for Yaagl.
    pub shader_cache: Option<ShaderCache>,
    /// Whether games with ray tracing that D3DMetal stops are kept running;
    /// absent for Yaagl.
    pub ray_tracing: Option<RayTracing>,
    /// State of the switch that fixes in-game videos: "winegstreamer.dll
    /// (x86_64)", then "(i386)" and "(arm64)" when present, then "WMV and
    /// WMA decoder" and "bin/wine (WMV and WMA decoder)". An i386 or arm64
    /// build that Cuvee does not know yet is left as shipped: it reads as
    /// unrecognised with a note saying so, and the summary leaves it out.
    /// The decoder's two rows are left out the same way, with a note, when
    /// that part is left as it is. Absent for Yaagl.
    pub video_decoder: Option<PatchReport>,
    /// Whether every D3DMetal bottle where DLSS is on gets multi frame
    /// generation, and which kinds can; absent for Yaagl.
    #[uniffi(default = None)]
    pub frame_generation: Option<FrameGeneration>,
    /// What each of the switches above reaches; absent for Yaagl.
    #[uniffi(default = None)]
    pub reach: Option<Reaches>,
    pub blockers: Vec<Blocker>,
}

impl From<core::Runner> for Runner {
    fn from(runner: core::Runner) -> Self {
        Runner {
            kind: runner.kind.into(),
            name: runner.name,
            path: text(&runner.path),
            version: runner.version,
            wine_version: runner.wine_version,
            wine: runner.wine.into(),
            card: runner.card.map(Into::into),
            earlier_card: runner.earlier_card.map(Into::into),
            gptk: runner.gptk.into_iter().map(Into::into).collect(),
            dxmt_present: runner.dxmt_present,
            arm_bottles: runner.arm_bottles,
            d3dmetal_in_arm: runner.d3dmetal_in_arm,
            render_backend: runner.render_backend.map(Into::into),
            wineloader: runner.wineloader.map(Into::into),
            launcher_env: runner.launcher_env.map(Into::into),
            cpu_features: runner.cpu_features.map(Into::into),
            shader_cache: runner.shader_cache.map(Into::into),
            ray_tracing: runner.ray_tracing.map(Into::into),
            video_decoder: runner.video_decoder.map(Into::into),
            frame_generation: runner.frame_generation.map(Into::into),
            reach: runner.reach.map(Into::into),
            blockers: runner.blockers.into_iter().map(Into::into).collect(),
        }
    }
}

/// The folders the engine reads runners and bottles from, so the app can
/// watch them for changes.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Places {
    /// Folders searched for CrossOver.app and CrossOver Preview.app.
    pub applications: Vec<String>,
    /// Each of `applications` as a person reads it, such as
    /// `/Applications`.
    pub applications_shown: Vec<String>,
    /// `~/Library/Application Support`, where Yaagl lives.
    pub application_support: String,
    /// `application_support` as a person reads it.
    pub application_support_shown: String,
    /// CrossOver's bottle folder, as last read.
    pub bottle_dir: String,
    /// Where Cuvee keeps originals, records and downloads.
    pub keep_root: String,
    /// CrossOver's preferences file: when it changes, the bottle folder
    /// may have moved.
    pub crossover_preferences: String,
}

impl From<&core::Engine> for Places {
    fn from(engine: &core::Engine) -> Self {
        let paths = engine.paths();
        Places {
            applications: paths.applications.iter().map(|p| text(p)).collect(),
            applications_shown: paths.applications.iter().map(|p| paths.shown(p)).collect(),
            application_support: text(&paths.application_support),
            application_support_shown: paths.shown(&paths.application_support),
            bottle_dir: text(&engine.bottle_dir()),
            keep_root: text(&paths.keep_root),
            crossover_preferences: text(&paths.crossover_preferences()),
        }
    }
}

/// Whether one runner runs now, read without its files: its running
/// blockers, or none at all when no runner is at the path any more, and
/// the crash handlers closed games left running on its Wine.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RunnerRunning {
    pub path: String,
    pub blockers: Option<Vec<Blocker>>,
    pub handlers: Vec<LeftHandler>,
    /// The handlers are all that keeps the runner in use: once they end,
    /// the rest ends with them.
    pub only_handlers: bool,
}

impl From<core::RunnerRunning> for RunnerRunning {
    fn from(running: core::RunnerRunning) -> Self {
        RunnerRunning {
            path: text(&running.path),
            blockers: running
                .blockers
                .map(|found| found.into_iter().map(Into::into).collect()),
            handlers: running.handlers.into_iter().map(Into::into).collect(),
            only_handlers: running.only_handlers,
        }
    }
}

/// A crash handler still running after its game closed.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LeftHandler {
    pub pid: u32,
    /// Its file name, such as `crashpad_handler.exe`.
    pub name: String,
    /// The game's program, such as `Game.exe`.
    pub game: String,
}

impl From<core::LeftHandler> for LeftHandler {
    fn from(handler: core::LeftHandler) -> Self {
        LeftHandler {
            pid: handler.pid,
            name: handler.name,
            game: handler.game,
        }
    }
}

impl From<LeftHandler> for core::LeftHandler {
    fn from(handler: LeftHandler) -> Self {
        core::LeftHandler {
            pid: handler.pid,
            name: handler.name,
            game: handler.game,
        }
    }
}

/// The graphics backend a bottle is set to use.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Backend {
    D3DMetal,
    Dxmt,
    Other { name: String },
    Unset,
}

impl From<core::Backend> for Backend {
    fn from(backend: core::Backend) -> Self {
        match backend {
            core::Backend::D3DMetal => Backend::D3DMetal,
            core::Backend::Dxmt => Backend::Dxmt,
            core::Backend::Other(name) => Backend::Other { name },
            core::Backend::Unset => Backend::Unset,
        }
    }
}

/// How a bottle's identity settings compare to its runner family's identity.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum BottleIdentity {
    Set,
    OwnValues { keys: Vec<String> },
    Partial { missing: Vec<String> },
    NotSet,
    NotApplicable { reason: String },
}

impl From<core::BottleIdentity> for BottleIdentity {
    fn from(identity: core::BottleIdentity) -> Self {
        match identity {
            core::BottleIdentity::Set => BottleIdentity::Set,
            core::BottleIdentity::OwnValues { keys } => BottleIdentity::OwnValues { keys },
            core::BottleIdentity::Partial { missing } => BottleIdentity::Partial { missing },
            core::BottleIdentity::NotSet => BottleIdentity::NotSet,
            core::BottleIdentity::NotApplicable { reason } => {
                BottleIdentity::NotApplicable { reason }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Bottle {
    pub path: String,
    pub name: String,
    pub backend: Backend,
    /// DXMT's NVIDIA mode is on in the bottle.
    pub nvidia_extension: bool,
    /// Cuvee turned DXMT's NVIDIA mode on, and it is still on.
    pub nvidia_extension_added: bool,
    /// Whether the bottle's own `CUVEE_MFG` turns multi frame generation on,
    /// over the switch of its CrossOver; `None` where it sets none or runs
    /// no D3DMetal.
    pub own_frame_generation: Option<bool>,
    /// Whether the bottle's own `CUVEE_MFG_PACING` paces those frames,
    /// likewise.
    pub own_frame_pacing: Option<bool>,
    pub identity: BottleIdentity,
    /// The card whose every identity setting the bottle holds.
    pub card: Option<Card>,
    /// Whether the GPU identity's Restore has something to take out of the
    /// bottle, written for the backend it uses now or for an earlier one.
    pub identity_restorable: bool,
    /// The runner family whose jobs take this bottle.
    pub family: RunnerKind,
    /// The processor the bottle's Wine runs on.
    pub arch: Arch,
    /// Whether the bottle trusts the root of Cuvee's signing chain, which
    /// the GPTK DLLs Cuvee signs need.
    pub trusts_cuvee_ca: FileState,
    /// The NVIDIA DLLs GPTK or DXMT mirror into the bottle's `system32`,
    /// each with whose copy it is.
    pub mirrored_dlls: Vec<MirroredDll>,
    /// The mirrors whose Restore has something to put back in the bottle.
    pub restorable: Vec<Copier>,
    /// The card the bottle's `nvapi64.dll` tells when it is DXMT's copy
    /// Cuvee mirrored; `None` for any other copy.
    pub dxmt_card: Option<Card>,
    /// Why the bottle's settings could not be read, naming the file and the
    /// error; nothing may change the bottle until they can be.
    pub unreadable: Option<String>,
}

impl From<core::Bottle> for Bottle {
    fn from(bottle: core::Bottle) -> Self {
        Bottle {
            path: text(&bottle.dir),
            name: bottle.name,
            backend: bottle.backend.into(),
            nvidia_extension: bottle.nvidia_extension,
            nvidia_extension_added: bottle.nvidia_extension_added,
            own_frame_generation: bottle.own_frame_generation,
            own_frame_pacing: bottle.own_frame_pacing,
            identity: bottle.identity.into(),
            card: bottle.card.map(Into::into),
            identity_restorable: bottle.identity_restorable,
            family: bottle.family.into(),
            arch: bottle.arch.into(),
            trusts_cuvee_ca: bottle.trusts_cuvee_ca.into(),
            mirrored_dlls: bottle.mirrored_dlls.into_iter().map(Into::into).collect(),
            restorable: bottle.restorable.into_iter().map(Into::into).collect(),
            dxmt_card: bottle.dxmt_card.map(Into::into),
            unreadable: bottle.unreadable,
        }
    }
}

/// How one target of a job ended.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum TargetOutcome {
    Done,
    Unchanged,
    PartlyDone {
        reason: String,
    },
    Refused {
        reason: String,
    },
    Failed {
        reason: String,
    },
    /// Not reached because the run was cancelled; still to do.
    Cancelled {
        reason: String,
    },
}

impl From<core::TargetOutcome> for TargetOutcome {
    fn from(outcome: core::TargetOutcome) -> Self {
        match outcome {
            core::TargetOutcome::Done => TargetOutcome::Done,
            core::TargetOutcome::Unchanged => TargetOutcome::Unchanged,
            core::TargetOutcome::PartlyDone { reason } => TargetOutcome::PartlyDone { reason },
            core::TargetOutcome::Refused { reason } => TargetOutcome::Refused { reason },
            core::TargetOutcome::Failed { reason } => TargetOutcome::Failed { reason },
            core::TargetOutcome::Cancelled { reason } => TargetOutcome::Cancelled { reason },
        }
    }
}

/// What a job did to one bottle's settings.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BottleChange {
    pub changed: bool,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    /// Settings the bottle has its own values for, left as they are.
    pub kept_own: Vec<String>,
    /// Why nothing was done, when that is not simply "already done".
    pub skipped: Option<String>,
}

impl From<core::BottleChange> for BottleChange {
    fn from(change: core::BottleChange) -> Self {
        BottleChange {
            changed: change.changed,
            added: change.added,
            removed: change.removed,
            kept_own: change.kept_own,
            skipped: change.skipped,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct GptkResult {
    pub dir: String,
    pub report: PatchReport,
}

impl From<core::GptkResult> for GptkResult {
    fn from(result: core::GptkResult) -> Self {
        GptkResult {
            dir: text(&result.dir),
            report: result.report.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RunnerResult {
    pub path: String,
    pub name: String,
    pub outcome: TargetOutcome,
    pub wine: PatchReport,
    pub gptk: Vec<GptkResult>,
}

impl From<core::RunnerResult> for RunnerResult {
    fn from(result: core::RunnerResult) -> Self {
        RunnerResult {
            path: text(&result.path),
            name: result.name,
            outcome: result.outcome.into(),
            wine: result.wine.into(),
            gptk: result.gptk.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BottleResult {
    pub path: String,
    pub name: String,
    pub outcome: TargetOutcome,
    /// The bottle's identity after the job.
    pub identity: BottleIdentity,
    pub change: Option<BottleChange>,
}

impl From<core::BottleResult> for BottleResult {
    fn from(result: core::BottleResult) -> Self {
        BottleResult {
            path: text(&result.path),
            name: result.name,
            outcome: result.outcome.into(),
            identity: result.identity.into(),
            change: result.change.map(Into::into),
        }
    }
}

/// Everything a job did: one result for the runner and one per bottle, in
/// the order the bottles were given.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct JobReport {
    pub runner: RunnerResult,
    pub bottles: Vec<BottleResult>,
}

impl From<core::JobReport> for JobReport {
    fn from(report: core::JobReport) -> Self {
        JobReport {
            runner: report.runner.into(),
            bottles: report.bottles.into_iter().map(Into::into).collect(),
        }
    }
}

/// What one CrossOver holds after a GPTK job.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct GptkInstallResult {
    pub path: String,
    pub name: String,
    pub outcome: TargetOutcome,
    /// What its `apple_gptk` holds after the job, read from disk.
    pub source: GptkSource,
    pub dlls: Vec<DllSignature>,
    /// D3DMetal's identity after the job.
    pub identity: PatchReport,
}

impl From<core::GptkInstallResult> for GptkInstallResult {
    fn from(result: core::GptkInstallResult) -> Self {
        GptkInstallResult {
            path: text(&result.path),
            name: result.name,
            outcome: result.outcome.into(),
            source: result.source.into(),
            dlls: result.dlls.into_iter().map(Into::into).collect(),
            identity: result.identity.into(),
        }
    }
}

/// One bottle's part of a GPTK job.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct GptkBottleResult {
    pub path: String,
    pub name: String,
    pub outcome: TargetOutcome,
    /// The trusted root, then each mirrored DLL: what was done to it and
    /// its state after the job, read from disk.
    pub files: Vec<FileReport>,
}

impl From<core::GptkBottleResult> for GptkBottleResult {
    fn from(result: core::GptkBottleResult) -> Self {
        GptkBottleResult {
            path: text(&result.path),
            name: result.name,
            outcome: result.outcome.into(),
            files: result.files.into_iter().map(Into::into).collect(),
        }
    }
}

/// What a GPTK install or restore did: one result per CrossOver named and
/// one per bottle named, each in the order given.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct GptkJobReport {
    pub installs: Vec<GptkInstallResult>,
    pub bottles: Vec<GptkBottleResult>,
}

impl From<core::GptkJobReport> for GptkJobReport {
    fn from(report: core::GptkJobReport) -> Self {
        GptkJobReport {
            installs: report.installs.into_iter().map(Into::into).collect(),
            bottles: report.bottles.into_iter().map(Into::into).collect(),
        }
    }
}

/// When Apple last changed a listing entry, as the listing writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct ListingDate {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
}

impl From<core::ListingDate> for ListingDate {
    fn from(date: core::ListingDate) -> Self {
        ListingDate {
            year: date.year,
            month: date.month,
            day: date.day,
            hour: date.hour,
            minute: date.minute,
        }
    }
}

impl From<ListingDate> for core::ListingDate {
    fn from(date: ListingDate) -> Self {
        core::ListingDate {
            year: date.year,
            month: date.month,
            day: date.day,
            hour: date.hour,
            minute: date.minute,
        }
    }
}

/// A GPTK release Apple offers, as the engine listed it. The app hands it
/// back unchanged to install it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct GptkRelease {
    /// Apple's name for it, such as "Evaluation environment for Windows
    /// games 4.0 beta 3".
    pub name: String,
    /// The version in Apple's words, such as "4.0 beta 3".
    pub version: String,
    pub date: ListingDate,
    /// The file's path on Apple's download host.
    pub remote_path: String,
}

impl From<core::GptkRelease> for GptkRelease {
    fn from(release: core::GptkRelease) -> Self {
        GptkRelease {
            name: release.name,
            version: release.version.to_string(),
            date: release.date.into(),
            remote_path: release.remote_path,
        }
    }
}

impl TryFrom<GptkRelease> for core::GptkRelease {
    type Error = crate::EngineError;

    /// The release the engine listed. A version the engine would not have
    /// written is refused, naming it.
    fn try_from(release: GptkRelease) -> Result<Self, Self::Error> {
        let version = core::GptkVersion::parse(&release.version).ok_or_else(|| {
            crate::EngineError::Failed {
                message: format!(
                    "{:?} is not a GPTK version as Apple's listing writes one.",
                    release.version
                ),
            }
        })?;
        Ok(core::GptkRelease {
            name: release.name,
            version,
            date: release.date.into(),
            remote_path: release.remote_path,
        })
    }
}

/// A cookie of Apple's session, as the app keeps it in the Keychain.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AppleCookie {
    pub name: String,
    pub value: String,
    /// The host it is for, or the domain it is for with every host under
    /// it, without a leading dot.
    pub domain: String,
    pub path: String,
    /// When it expires, in seconds since the Unix epoch; none for a
    /// session cookie.
    pub expires: Option<i64>,
}

/// Everything but the value, which is never printed.
impl std::fmt::Debug for AppleCookie {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppleCookie")
            .field("name", &self.name)
            .field("domain", &self.domain)
            .field("path", &self.path)
            .field("expires", &self.expires)
            .finish_non_exhaustive()
    }
}

impl From<core::AppleCookie> for AppleCookie {
    fn from(cookie: core::AppleCookie) -> Self {
        AppleCookie {
            name: cookie.name,
            value: cookie.value,
            domain: cookie.domain,
            path: cookie.path,
            expires: cookie.expires,
        }
    }
}

impl From<AppleCookie> for core::AppleCookie {
    fn from(cookie: AppleCookie) -> Self {
        core::AppleCookie {
            name: cookie.name,
            value: cookie.value,
            domain: cookie.domain,
            path: cookie.path,
            expires: cookie.expires,
        }
    }
}

/// What Cuvee can install of DXMT: its releases and the commit builds the
/// mirror holds unchanged, each newest first.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DxmtBuilds {
    pub releases: Vec<DxmtRelease>,
    pub commits: Vec<DxmtCommitBuild>,
    /// Commit builds the mirror holds that are not offered, and why.
    pub withheld: Vec<WithheldBuild>,
    /// Commit builds offered without their Arm files, and why.
    pub intel_only: Vec<IntelOnlyBuild>,
    /// Published releases newer than every one offered that are not
    /// offered, and why, newest first; with none offered, every one.
    pub withheld_releases: Vec<WithheldRelease>,
}

impl From<core::DxmtBuilds> for DxmtBuilds {
    fn from(builds: core::DxmtBuilds) -> Self {
        DxmtBuilds {
            releases: builds.releases.into_iter().map(Into::into).collect(),
            commits: builds.commits.into_iter().map(Into::into).collect(),
            withheld: builds.withheld.into_iter().map(Into::into).collect(),
            intel_only: builds.intel_only.into_iter().map(Into::into).collect(),
            withheld_releases: builds
                .withheld_releases
                .into_iter()
                .map(Into::into)
                .collect(),
        }
    }
}

/// A build to install: a release, or one commit's build from the mirror.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum DxmtBuild {
    Release { release: DxmtRelease },
    Commit { build: DxmtCommitBuild },
}

impl From<DxmtBuild> for core::DxmtBuild {
    fn from(build: DxmtBuild) -> Self {
        match build {
            DxmtBuild::Release { release } => core::DxmtBuild::Release(release.into()),
            DxmtBuild::Commit { build } => core::DxmtBuild::Commit(build.into()),
        }
    }
}

/// A stable release of DXMT.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DxmtRelease {
    /// Such as `v0.80`.
    pub tag: String,
    /// ISO 8601, UTC, as GitHub writes it.
    pub published: String,
    /// The commit it was made from, in full; none when GitHub did not say.
    pub commit: Option<String>,
    /// When its code was built, by which it stands beside a commit's build:
    /// ISO 8601, UTC.
    pub built: String,
    pub prerelease: bool,
    pub asset: DxmtReleaseAsset,
    /// Whether the build has Direct3D 12: none until it is downloaded.
    pub carries_d3d12: Option<bool>,
}

impl From<core::DxmtRelease> for DxmtRelease {
    fn from(release: core::DxmtRelease) -> Self {
        let carries_d3d12 = core::DxmtBuild::Release(release.clone()).carries_d3d12();
        DxmtRelease {
            tag: release.tag,
            published: release.published,
            commit: release.commit,
            built: release.built,
            prerelease: release.prerelease,
            asset: release.asset.into(),
            carries_d3d12,
        }
    }
}

/// The engine's answer, without what it reported of the build.
impl From<DxmtRelease> for core::DxmtRelease {
    fn from(release: DxmtRelease) -> Self {
        core::DxmtRelease {
            tag: release.tag,
            published: release.published,
            commit: release.commit,
            built: release.built,
            prerelease: release.prerelease,
            asset: release.asset.into(),
        }
    }
}

/// A release's archive.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DxmtReleaseAsset {
    pub id: u64,
    pub name: String,
    pub size: u64,
    /// SHA-256 in lower-case hex, when GitHub gives one.
    pub sha256: Option<String>,
}

impl From<core::ReleaseAsset> for DxmtReleaseAsset {
    fn from(asset: core::ReleaseAsset) -> Self {
        DxmtReleaseAsset {
            id: asset.id,
            name: asset.name,
            size: asset.size,
            sha256: asset.sha256,
        }
    }
}

impl From<DxmtReleaseAsset> for core::ReleaseAsset {
    fn from(asset: DxmtReleaseAsset) -> Self {
        core::ReleaseAsset {
            id: asset.id,
            name: asset.name,
            size: asset.size,
            sha256: asset.sha256,
        }
    }
}

/// The build of one commit on DXMT's `main`, as the mirror holds it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DxmtCommitBuild {
    /// The full commit id.
    pub sha: String,
    /// The first line of its message.
    pub title: String,
    /// When its run started: ISO 8601, UTC, as GitHub writes it.
    pub date: String,
    pub run_id: u64,
    /// The 64-bit build.
    pub x86_64: DxmtRunArtifact,
    /// The 32-bit build.
    pub x86: DxmtRunArtifact,
    /// The Arm build, for Arm bottles, when the mirror holds DXMT's.
    pub arm64: Option<DxmtRunArtifact>,
    /// Whether the build has Direct3D 12, as far as its listing tells.
    pub carries_d3d12: Option<bool>,
}

impl From<core::DxmtCommitBuild> for DxmtCommitBuild {
    fn from(build: core::DxmtCommitBuild) -> Self {
        let carries_d3d12 = core::DxmtBuild::Commit(build.clone()).carries_d3d12();
        DxmtCommitBuild {
            sha: build.sha,
            title: build.title,
            date: build.date,
            run_id: build.run_id,
            x86_64: build.x86_64.into(),
            x86: build.x86.into(),
            arm64: build.arm64.map(Into::into),
            carries_d3d12,
        }
    }
}

/// The engine's answer, without what it reported of the build.
impl From<DxmtCommitBuild> for core::DxmtCommitBuild {
    fn from(build: DxmtCommitBuild) -> Self {
        core::DxmtCommitBuild {
            sha: build.sha,
            title: build.title,
            date: build.date,
            run_id: build.run_id,
            x86_64: build.x86_64.into(),
            x86: build.x86.into(),
            arm64: build.arm64.map(Into::into),
        }
    }
}

/// One archive of a commit build.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DxmtRunArtifact {
    /// The mirror's copy's size.
    pub size: u64,
    /// SHA-256 in lower-case hex, as DXMT's CI lists it.
    pub sha256: String,
    /// DXMT's own copy is gone; the mirror's stays.
    pub expired: bool,
    /// When DXMT's copy expires or expired: ISO 8601, UTC.
    pub expires: String,
}

impl From<core::RunArtifact> for DxmtRunArtifact {
    fn from(artifact: core::RunArtifact) -> Self {
        DxmtRunArtifact {
            size: artifact.size,
            sha256: artifact.sha256,
            expired: artifact.expired,
            expires: artifact.expires,
        }
    }
}

impl From<DxmtRunArtifact> for core::RunArtifact {
    fn from(artifact: DxmtRunArtifact) -> Self {
        core::RunArtifact {
            size: artifact.size,
            sha256: artifact.sha256,
            expired: artifact.expired,
            expires: artifact.expires,
        }
    }
}

/// A commit build the mirror holds that Cuvee does not offer.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WithheldBuild {
    pub sha: String,
    pub run_id: u64,
    pub why: String,
}

impl From<core::WithheldBuild> for WithheldBuild {
    fn from(build: core::WithheldBuild) -> Self {
        WithheldBuild {
            sha: build.sha,
            run_id: build.run_id,
            why: build.why,
        }
    }
}

/// A commit build offered for Intel bottles only: its Arm files are
/// missing or cannot be checked.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct IntelOnlyBuild {
    pub sha: String,
    pub run_id: u64,
    pub why: String,
}

impl From<core::IntelOnlyBuild> for IntelOnlyBuild {
    fn from(build: core::IntelOnlyBuild) -> Self {
        IntelOnlyBuild {
            sha: build.sha,
            run_id: build.run_id,
            why: build.why,
        }
    }
}

/// A published release of DXMT with no archive Cuvee can take.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WithheldRelease {
    pub tag: String,
    pub why: String,
}

impl From<core::WithheldRelease> for WithheldRelease {
    fn from(release: core::WithheldRelease) -> Self {
        WithheldRelease {
            tag: release.tag,
            why: release.why,
        }
    }
}

/// Where the DXMT in a runner's folder came from.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum DxmtSource {
    /// As the runner's vendor put it there: CodeWeavers, or Yaagl's launcher.
    Vendor,
    /// Installed by Cuvee and unchanged since: a release's tag or a commit's
    /// short id.
    Cuvee { build: String },
    /// Built and signed by an earlier tool ("DXMT Code Signing").
    EarlierTool,
    /// None of these, and why.
    Unrecognised { why: String },
    /// The runner has no DXMT folder.
    Missing,
}

impl From<core::DxmtSource> for DxmtSource {
    fn from(source: core::DxmtSource) -> Self {
        match source {
            core::DxmtSource::Vendor => DxmtSource::Vendor,
            core::DxmtSource::Cuvee { build } => DxmtSource::Cuvee { build },
            core::DxmtSource::EarlierTool => DxmtSource::EarlierTool,
            core::DxmtSource::Unrecognised { why } => DxmtSource::Unrecognised { why },
            core::DxmtSource::Missing => DxmtSource::Missing,
        }
    }
}

/// Whether a DXMT NVAPI tells the runner's card.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum NvapiIdentity {
    /// It answers as this card.
    Patched { card: Card },
    /// Left as DXMT ships it, for this reason.
    AsShipped { why: String },
    /// It names no card, so there is nothing to tell: games take the card
    /// from DXGI.
    NoCard,
}

impl From<core::NvapiIdentity> for NvapiIdentity {
    fn from(identity: core::NvapiIdentity) -> Self {
        match identity {
            core::NvapiIdentity::Patched { card } => NvapiIdentity::Patched { card: card.into() },
            core::NvapiIdentity::AsShipped { why } => NvapiIdentity::AsShipped { why },
            core::NvapiIdentity::NoCard => NvapiIdentity::NoCard,
        }
    }
}

/// What a runner's DXMT folder holds, read from disk.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DxmtView {
    pub dir: String,
    pub source: DxmtSource,
    pub nvapi: NvapiIdentity,
    /// Whether `d3d12.dll` is in place; never on Yaagl.
    pub d3d12: bool,
    /// Whether the vendor's folder is kept for this runner build.
    pub original_kept: bool,
    /// The folder's side for Arm bottles; absent when it has none.
    pub arm64: Option<DxmtArmView>,
    pub dlls: Vec<DllSignature>,
}

/// What the side of a runner's DXMT folder for Arm bottles holds.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DxmtArmView {
    pub nvapi: NvapiIdentity,
    /// Whether its `d3d12.dll` is in place.
    pub d3d12: bool,
    /// Whether it is still CrossOver's own while the rest of the folder is
    /// Cuvee's build, which had no Arm files.
    pub crossover_s_own: bool,
}

impl From<core::DxmtArmView> for DxmtArmView {
    fn from(view: core::DxmtArmView) -> Self {
        DxmtArmView {
            nvapi: view.nvapi.into(),
            d3d12: view.d3d12,
            crossover_s_own: view.crossover_s_own,
        }
    }
}

impl From<core::DxmtView> for DxmtView {
    fn from(view: core::DxmtView) -> Self {
        DxmtView {
            dir: text(&view.dir),
            source: view.source.into(),
            nvapi: view.nvapi.into(),
            d3d12: view.d3d12,
            original_kept: view.original_kept,
            arm64: view.arm64.map(Into::into),
            dlls: view.dlls.into_iter().map(Into::into).collect(),
        }
    }
}

/// What a DXMT job did to one runner.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DxmtRunnerResult {
    pub path: String,
    pub name: String,
    pub kind: RunnerKind,
    pub outcome: TargetOutcome,
    /// What the runner should know beside its outcome.
    pub notes: Vec<String>,
    /// Its DXMT folder after the job, read from disk.
    pub view: DxmtView,
}

impl From<core::DxmtRunnerResult> for DxmtRunnerResult {
    fn from(result: core::DxmtRunnerResult) -> Self {
        DxmtRunnerResult {
            path: text(&result.path),
            name: result.name,
            kind: result.kind.into(),
            outcome: result.outcome.into(),
            notes: result.notes,
            view: result.view.into(),
        }
    }
}

/// What a DXMT job did to one bottle.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DxmtBottleResult {
    pub path: String,
    pub name: String,
    pub outcome: TargetOutcome,
    /// What the bottle should know beside its outcome, such as which
    /// CrossOver's DXMT it took.
    pub notes: Vec<String>,
    /// The trusted root, DXMT_ENABLE_NVEXT, then each mirrored DLL: what
    /// was done to it and its state after the job, read from disk.
    pub files: Vec<FileReport>,
}

impl From<core::DxmtBottleResult> for DxmtBottleResult {
    fn from(result: core::DxmtBottleResult) -> Self {
        DxmtBottleResult {
            path: text(&result.path),
            name: result.name,
            outcome: result.outcome.into(),
            notes: result.notes,
            files: result.files.into_iter().map(Into::into).collect(),
        }
    }
}

/// What a DXMT install or restore did: one result per runner named and
/// one per bottle named, each in the order given.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DxmtJobReport {
    pub runners: Vec<DxmtRunnerResult>,
    pub bottles: Vec<DxmtBottleResult>,
}

impl From<core::DxmtJobReport> for DxmtJobReport {
    fn from(report: core::DxmtJobReport) -> Self {
        DxmtJobReport {
            runners: report.runners.into_iter().map(Into::into).collect(),
            bottles: report.bottles.into_iter().map(Into::into).collect(),
        }
    }
}

/// Where a game learns about the GPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Layer {
    /// Wine's device list, registry and WMI.
    WineDevices,
    Dxgi,
    Nvapi,
}

impl From<core::Layer> for Layer {
    fn from(layer: core::Layer) -> Self {
        match layer {
            core::Layer::WineDevices => Layer::WineDevices,
            core::Layer::Dxgi => Layer::Dxgi,
            core::Layer::Nvapi => Layer::Nvapi,
        }
    }
}

/// How a layer stands against the card picked for the runner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Verdict {
    /// Every value it reports is the picked card's.
    Tells,
    /// A value it reports is not the picked card's.
    Other,
    /// Nothing could be read.
    Unread,
    /// A runner's layer whose answer each bottle decides.
    PerBottle,
}

impl From<core::Verdict> for Verdict {
    fn from(verdict: core::Verdict) -> Self {
        match verdict {
            core::Verdict::Tells => Verdict::Tells,
            core::Verdict::Other => Verdict::Other,
            core::Verdict::Unread => Verdict::Unread,
            core::Verdict::PerBottle => Verdict::PerBottle,
        }
    }
}

/// What one layer tells a game, as the engine read it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LayerReport {
    pub layer: Layer,
    /// The backend serving the layer; none for Wine's device list.
    pub backend: Option<Backend>,
    /// The file the answer was read from.
    pub source: Option<String>,
    /// The card's name as the layer gives it.
    pub card: Option<String>,
    pub vendor_id: Option<u16>,
    pub device_id: Option<u16>,
    /// The driver as the layer writes it.
    pub driver: Option<String>,
    /// The engine's sentence saying why the card is unknown.
    pub why_unknown: Option<String>,
    /// How the layer stands against the picked card.
    pub verdict: Verdict,
    /// The engine's sentence on what an `Other` layer reports instead of
    /// the picked card, naming its backend.
    pub short_of_card: Option<String>,
    /// Whether the layer is the runner's own reading shown on a bottle:
    /// the runner's card says what it reports and fixes it.
    pub runner_wide: bool,
    /// Whether the layer is off the picked card by its driver alone, which
    /// is older than Cuvee's.
    pub old_driver: bool,
    /// The folders of the layer's backend it was read in, where a runner
    /// has several; every folder that reads the same. Empty where the
    /// backend has one folder.
    pub folders: Vec<String>,
    /// What makes an `Other` layer tell the picked card, in the order to
    /// apply them.
    pub remedies: Vec<Remedy>,
    /// Why Cuvee leaves the file it was read from as it is, when it cannot
    /// patch it but still reads the card it names.
    pub left_as_is: Option<String>,
    /// What the layer reports, in a few words; none when nothing could be
    /// read.
    pub tells: Option<String>,
    /// The file of a build Cuvee does not know, left as the vendor shipped
    /// it; none for a file that is missing, unreadable or partly patched.
    pub unsupported: Option<Unsupported>,
    /// On D3DMetal's DXGI layers, the games D3DMetal names itself, with
    /// what it gives them while DLSS is off; none elsewhere or when the list
    /// could not be read.
    pub named_games: Option<Vec<NamedGame>>,
    /// The bottles the row holds for, where a runner's Intel and Arm
    /// bottles read different files that tell different things; absent
    /// where it holds for every bottle.
    pub arch: Option<Arch>,
}

/// A file of a build Cuvee does not know, so it does not patch it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Unsupported {
    /// The file's name, such as `winemac.so`.
    pub file: String,
    /// Why the engine does not know it, in its own words, for the log.
    pub detail: String,
}

impl From<core::Unsupported> for Unsupported {
    fn from(unsupported: core::Unsupported) -> Self {
        Unsupported {
            file: unsupported.file,
            detail: unsupported.detail,
        }
    }
}

/// A game D3DMetal names in its own list, by its executable, with the
/// vendor and, where D3DMetal keeps one per game, the device it reports.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NamedGame {
    pub exe: String,
    pub vendor: u16,
    pub device: Option<u16>,
}

impl From<core::NamedGame> for NamedGame {
    fn from(game: core::NamedGame) -> Self {
        NamedGame {
            exe: game.exe,
            vendor: game.vendor,
            device: game.device,
        }
    }
}

/// What makes a layer tell the picked card.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Remedy {
    /// Applying the runner's GPU identity.
    GpuIdentity,
    /// Applying the runner's GPU identity with this bottle ticked.
    BottleIdentity { bottle: String },
    /// Installing Cuvee's DXMT on the runner.
    Dxmt,
    /// This bottle's DXMT step.
    BottleDxmt { bottle: String },
    /// Nothing Cuvee changes: `setting` in `file` sets the value.
    Setting { setting: String, file: String },
    /// Picking `card` for the runner, the card a layer Cuvee cannot patch
    /// tells, and applying its GPU identity.
    Card { card: Card },
    /// Installing a DXMT build whose NVAPI Cuvee can patch.
    OtherDxmtBuild,
    /// This bottle's GPTK step, which turns DLSS on and puts GPTK's
    /// nvngx.dll in it, so D3DMetal reports NVIDIA.
    BottleGptk { bottle: String },
}

impl From<core::Remedy> for Remedy {
    fn from(remedy: core::Remedy) -> Self {
        match remedy {
            core::Remedy::GpuIdentity => Remedy::GpuIdentity,
            core::Remedy::BottleIdentity { bottle } => Remedy::BottleIdentity {
                bottle: text(&bottle),
            },
            core::Remedy::Dxmt => Remedy::Dxmt,
            core::Remedy::BottleDxmt { bottle } => Remedy::BottleDxmt {
                bottle: text(&bottle),
            },
            core::Remedy::Setting { setting, file } => Remedy::Setting {
                setting,
                file: text(&file),
            },
            core::Remedy::Card { card } => Remedy::Card { card: card.into() },
            core::Remedy::OtherDxmtBuild => Remedy::OtherDxmtBuild,
            core::Remedy::BottleGptk { bottle } => Remedy::BottleGptk {
                bottle: text(&bottle),
            },
        }
    }
}

impl From<core::LayerReport> for LayerReport {
    fn from(report: core::LayerReport) -> Self {
        LayerReport {
            layer: report.layer.into(),
            backend: report.backend.map(Into::into),
            source: report.source.as_deref().map(text),
            card: report.card,
            vendor_id: report.vendor_id,
            device_id: report.device_id,
            driver: report.driver,
            why_unknown: report.why_unknown,
            verdict: report.verdict.into(),
            short_of_card: report.short_of_card,
            runner_wide: report.runner_wide,
            old_driver: report.old_driver,
            folders: report.folders,
            remedies: report.remedies.into_iter().map(Into::into).collect(),
            left_as_is: report.left_as_is,
            tells: report.tells,
            unsupported: report.unsupported.map(Into::into),
            named_games: report
                .named_games
                .map(|games| games.into_iter().map(Into::into).collect()),
            arch: report.arch.map(Into::into),
        }
    }
}

/// What each layer of a runner or a bottle tells a game, in the engine's
/// order.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct GamesSee {
    pub layers: Vec<LayerReport>,
}

impl From<core::GamesSee> for GamesSee {
    fn from(seen: core::GamesSee) -> Self {
        GamesSee {
            layers: seen.layers.into_iter().map(Into::into).collect(),
        }
    }
}

/// A Windows process still running on a Wine that has been removed, such
/// as one a deleted CrossOver left behind.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WineProcess {
    pub pid: u32,
    /// Its file name, such as `winedevice.exe`.
    pub name: String,
    /// The files and folders it has open, its working folder included.
    pub files: Vec<String>,
}

impl From<core::WineProcess> for WineProcess {
    fn from(process: core::WineProcess) -> Self {
        WineProcess {
            pid: process.pid,
            name: process.name,
            files: process.files.iter().map(|file| text(file)).collect(),
        }
    }
}

/// Who put a mirrored DLL into a bottle's `system32`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Copier {
    Gptk,
    Dxmt,
}

impl From<core::Copier> for Copier {
    fn from(copier: core::Copier) -> Self {
        match copier {
            core::Copier::Gptk => Copier::Gptk,
            core::Copier::Dxmt => Copier::Dxmt,
        }
    }
}

/// One mirrored DLL of a bottle as it is now.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MirroredDll {
    pub file: FileReport,
    /// Whose copy is in `system32`; none when neither mirror wrote it:
    /// the vendor's, someone else's, one replaced since, or a missing one.
    pub copier: Option<Copier>,
    /// The copy was replaced by Wine's own placeholder, as CrossOver writes
    /// when it updates the bottle for another Wine.
    pub crossover_put_back: bool,
}

impl From<core::MirroredDll> for MirroredDll {
    fn from(dll: core::MirroredDll) -> Self {
        MirroredDll {
            file: dll.file.into(),
            copier: dll.copier.map(Into::into),
            crossover_put_back: dll.crossover_put_back,
        }
    }
}

/// How a Force Quit of one leftover Wine process or crash handler went.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum QuitOutcome {
    /// It was signalled and has ended.
    Quit,
    /// It had ended before it could be signalled.
    Gone,
    /// Its Wine is still installed, or could not be told, so it was left
    /// running.
    NotLeftover,
    /// It could not be ended; `why` is the engine's whole sentence.
    Failed { why: String },
    /// It is no longer what it was listed as, so nothing was signalled;
    /// `why` is the engine's whole sentence.
    LeftRunning { why: String },
}

impl From<core::QuitOutcome> for QuitOutcome {
    fn from(outcome: core::QuitOutcome) -> Self {
        match outcome {
            core::QuitOutcome::Quit => QuitOutcome::Quit,
            core::QuitOutcome::Gone => QuitOutcome::Gone,
            core::QuitOutcome::NotLeftover => QuitOutcome::NotLeftover,
            core::QuitOutcome::Failed { why } => QuitOutcome::Failed { why },
            core::QuitOutcome::LeftRunning { why } => QuitOutcome::LeftRunning { why },
        }
    }
}

/// What a Force Quit did to one pid.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct QuitResult {
    pub pid: u32,
    /// Its file name, when a listing showed it.
    pub name: Option<String>,
    pub outcome: QuitOutcome,
    /// The engine's sentence about it.
    pub message: String,
}

impl From<core::QuitResult> for QuitResult {
    fn from(result: core::QuitResult) -> Self {
        let message = result.message();
        QuitResult {
            pid: result.pid,
            name: result.name,
            outcome: result.outcome.into(),
            message,
        }
    }
}

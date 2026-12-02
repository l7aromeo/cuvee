//! What the engine reports, in shapes Swift can hold: the types of
//! `cuvee-core` with paths as text. Nothing here decides anything; each
//! conversion copies what the engine said.

use std::path::Path;

use cuvee_core as core;

/// A path as text. macOS file names are valid Unicode, so nothing is lost.
pub(crate) fn text(path: &Path) -> String {
    path.display().to_string()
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
            core::FileState::Unrecognised { reason } => FileState::Unrecognised { reason },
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
}

impl From<core::FileReport> for FileReport {
    fn from(report: core::FileReport) -> Self {
        FileReport {
            label: report.label,
            path: text(&report.path),
            before: report.before.into(),
            after: report.after.into(),
            outcome: report.outcome.into(),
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
            core::Blocker::CannotCheckRunning { app, .. } => (BlockerKind::CannotCheckRunning, app),
            core::Blocker::AwaitingFirstLaunch { app } => (BlockerKind::AwaitingFirstLaunch, app),
            core::Blocker::NotWritable { path } => (BlockerKind::NotWritable, path),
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
    pub kind: GptkKind,
    pub source: GptkSource,
    /// Whether CrossOver's own GPTK is kept for this version, so Restore can
    /// put it back.
    pub original_kept: bool,
    pub dlls: Vec<DllSignature>,
}

impl From<core::GptkView> for GptkFolder {
    fn from(view: core::GptkView) -> Self {
        GptkFolder {
            dir: text(&view.dir),
            d3dmetal_version: view.d3dmetal_version,
            identity: view.identity.into(),
            kind: view.kind.into(),
            source: view.source.into(),
            original_kept: view.original_kept,
            dlls: view.dlls.into_iter().map(Into::into).collect(),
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
    pub gptk: Vec<GptkFolder>,
    pub dxmt_present: bool,
    /// The backend the runner runs every game with, where the runner and
    /// not a bottle chooses it; absent for CrossOver and when it cannot be
    /// read.
    pub render_backend: Option<Backend>,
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
            gptk: runner.gptk.into_iter().map(Into::into).collect(),
            dxmt_present: runner.dxmt_present,
            render_backend: runner.render_backend.map(Into::into),
            blockers: runner.blockers.into_iter().map(Into::into).collect(),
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
    pub identity: BottleIdentity,
    /// The runner family whose jobs take this bottle.
    pub family: RunnerKind,
    /// Whether the bottle trusts the root of Cuvee's signing chain, which
    /// the GPTK DLLs Cuvee signs need.
    pub trusts_cuvee_ca: FileState,
    /// GPTK's NVIDIA DLLs in the bottle's `system32`, as Cuvee mirrored
    /// them.
    pub gptk_dlls: Vec<FileReport>,
}

impl From<core::Bottle> for Bottle {
    fn from(bottle: core::Bottle) -> Self {
        Bottle {
            path: text(&bottle.dir),
            name: bottle.name,
            backend: bottle.backend.into(),
            nvidia_extension: bottle.nvidia_extension,
            identity: bottle.identity.into(),
            family: bottle.family.into(),
            trusts_cuvee_ca: bottle.trusts_cuvee_ca.into(),
            gptk_dlls: bottle.gptk_dlls.into_iter().map(Into::into).collect(),
        }
    }
}

/// How one target of a job ended.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum TargetOutcome {
    Done,
    Unchanged,
    PartlyDone { reason: String },
    Refused { reason: String },
    Failed { reason: String },
}

impl From<core::TargetOutcome> for TargetOutcome {
    fn from(outcome: core::TargetOutcome) -> Self {
        match outcome {
            core::TargetOutcome::Done => TargetOutcome::Done,
            core::TargetOutcome::Unchanged => TargetOutcome::Unchanged,
            core::TargetOutcome::PartlyDone { reason } => TargetOutcome::PartlyDone { reason },
            core::TargetOutcome::Refused { reason } => TargetOutcome::Refused { reason },
            core::TargetOutcome::Failed { reason } => TargetOutcome::Failed { reason },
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

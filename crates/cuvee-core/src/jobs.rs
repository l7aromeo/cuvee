//! Whole jobs on one runner and the bottles of its family, with one outcome
//! per target.
//!
//! The rules, each tested in `jobs::tests` and the real-binary scenarios:
//!
//! 1. Everything named is checked before anything is touched: the runner
//!    path must be a runner the engine knows and every bottle path a bottle,
//!    or the job is an error naming the path; a Yaagl job names no bottles,
//!    since Yaagl runs its games in its own prefix. Then the runner's
//!    blockers are checked once, and any blocker makes the job an error.
//! 2. Every target named gets exactly one outcome: the runner as one target,
//!    each bottle as one, in the order given, and the sink hears
//!    `target_finished` once for each.
//! 3. Apply does Wine's files, then D3DMetal in every GPTK folder whose
//!    D3DMetal build is supported (others are left out and logged), then the
//!    bottles. A bottle gets the identity only if the runner's Wine reports
//!    it afterwards (its summary is Patched); otherwise the bottle is left
//!    alone and its outcome says why. Bottle settings and Wine then never
//!    disagree because of this job. On Yaagl, apply does Wine's files, then
//!    dxmt.conf, then DXMT's NVIDIA mode, all as files of the one runner
//!    target: nothing changes while a part is missing or unknown, and the
//!    settings are left alone when Wine was not patched. A binary already
//!    patched is patched again from scratch and signed: from its build's
//!    kept original, or from the installed file when none is kept, which
//!    the file's note then says.
//! 4. Restore does the runner first, then the bottles. A bottle loses the
//!    identity only if no CrossOver install the engine knows of (the
//!    defaults found, and the job's runner) still reports it in Wine; a
//!    second install sharing the bottles keeps them consistent. It loses
//!    what was written for a backend it no longer uses too. Doing the
//!    bottles first would strip them even when the runner's restore is then
//!    refused, leaving Wine and DXGI disagreeing. On Yaagl, restore puts all
//!    four parts back.
//! 5. A runner's file outcomes fold into one outcome (see [`fold`]); the
//!    per-file detail stays in the result for the log.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::bottle::{Bottle, BottleChange, BottleIdentity};
use crate::dxmt::DxmtView;
use crate::gptk::{DllSignature, GptkSource};
use crate::report::{FileReport, Outcome, Report, Summary};
use crate::runner::RunnerKind;

/// Hears a job's progress. Called on the job's own thread, between steps.
pub trait JobSink {
    /// A step starts, in words a person reads ("Patching Wine").
    fn step(&self, text: &str);
    /// A line for the log, such as one file's outcome.
    fn log(&self, line: &str);
    /// A target got its one outcome.
    fn target_finished(&self, path: &Path, outcome: &TargetOutcome);
    /// How far a long step has come, such as a download: `done` of
    /// `total`, when the total is known.
    fn progress(&self, _done: u64, _total: Option<u64>) {}
}

/// Asks a job to stop. Every clone shares one request; the job looks at
/// it between steps and stops before it starts changing anything more, so
/// nothing is left half done.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> CancelToken {
        CancelToken::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// A sink that hears nothing, for tests that run a job for its result.
#[cfg(test)]
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct NoSink;

#[cfg(test)]
impl JobSink for NoSink {
    fn step(&self, _: &str) {}
    fn log(&self, _: &str) {}
    fn target_finished(&self, _: &Path, _: &TargetOutcome) {}
}

/// The one outcome of a target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetOutcome {
    /// Something changed and nothing was refused or failed.
    Done,
    /// Nothing needed doing.
    Unchanged,
    /// Some parts changed, others were refused; the reason names them.
    PartlyDone { reason: String },
    /// Left alone on purpose; the reason says why and what to do.
    Refused { reason: String },
    /// A part failed (and was put back as it was); the reason names it.
    Failed { reason: String },
    /// Not reached because the run was cancelled: left as it was, and still
    /// to do.
    Cancelled { reason: String },
}

impl TargetOutcome {
    /// Left alone on purpose for `reason`.
    pub(crate) fn refused(reason: impl Into<String>) -> TargetOutcome {
        TargetOutcome::Refused {
            reason: reason.into(),
        }
    }

    /// The sentence that says why, for every outcome that has one.
    pub fn reason(&self) -> Option<&str> {
        match self {
            TargetOutcome::Done | TargetOutcome::Unchanged => None,
            TargetOutcome::PartlyDone { reason }
            | TargetOutcome::Refused { reason }
            | TargetOutcome::Failed { reason }
            | TargetOutcome::Cancelled { reason } => Some(reason),
        }
    }
}

/// How file outcomes fold into one: any failure makes the target Failed;
/// otherwise refusals beside changes make it PartlyDone, refusals alone
/// Refused, changes alone Done, and nothing at all Unchanged. Reasons are
/// prefixed with the file's label.
pub(crate) fn fold(files: &[FileReport]) -> TargetOutcome {
    let reasons = |pick: fn(&Outcome) -> Option<&String>| -> Vec<String> {
        files
            .iter()
            .filter_map(|f| pick(&f.outcome).map(|r| format!("{}: {r}", f.label)))
            .collect()
    };
    let failed = reasons(|o| match o {
        Outcome::Failed { reason } => Some(reason),
        _ => None,
    });
    if !failed.is_empty() {
        return TargetOutcome::Failed {
            reason: failed.join(" "),
        };
    }
    let refused = reasons(|o| match o {
        Outcome::Refused { reason } => Some(reason),
        _ => None,
    });
    let changed = files.iter().any(|f| {
        matches!(
            f.outcome,
            Outcome::Patched | Outcome::Resigned | Outcome::Restored { .. } | Outcome::Removed
        )
    });
    match (changed, refused.is_empty()) {
        (true, true) => TargetOutcome::Done,
        (true, false) => TargetOutcome::PartlyDone {
            reason: refused.join(" "),
        },
        (false, false) => TargetOutcome::Refused {
            reason: refused.join(" "),
        },
        (false, true) => TargetOutcome::Unchanged,
    }
}

/// One GPTK folder's part of a job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GptkResult {
    pub dir: PathBuf,
    pub report: Report,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerResult {
    pub path: PathBuf,
    pub name: String,
    pub outcome: TargetOutcome,
    /// Wine's libraries, and for Yaagl also dxmt.conf and DXMT's NVIDIA
    /// mode.
    pub wine: Report,
    pub gptk: Vec<GptkResult>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BottleResult {
    pub path: PathBuf,
    pub name: String,
    pub outcome: TargetOutcome,
    /// The bottle's identity after the job.
    pub identity: BottleIdentity,
    /// What set or unset did; `None` when the bottle was left alone.
    pub change: Option<BottleChange>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobReport {
    pub runner: RunnerResult,
    /// One per bottle named, in the order given.
    pub bottles: Vec<BottleResult>,
}

/// One CrossOver's part of a GPTK job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GptkInstallResult {
    pub path: PathBuf,
    pub name: String,
    pub outcome: TargetOutcome,
    /// What its `apple_gptk` holds after the job, read from disk.
    pub source: GptkSource,
    pub dlls: Vec<DllSignature>,
    /// D3DMetal's identity after the job.
    pub identity: Report,
}

/// One bottle's part of a GPTK job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GptkBottleResult {
    pub path: PathBuf,
    pub name: String,
    pub outcome: TargetOutcome,
    /// The trusted root, then each mirrored DLL: what was done to it and
    /// its state after the job, read from disk.
    pub files: Vec<FileReport>,
}

/// What a GPTK install or restore did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GptkJobReport {
    /// One per CrossOver named, in the order given.
    pub installs: Vec<GptkInstallResult>,
    /// One per bottle named, in the order given.
    pub bottles: Vec<GptkBottleResult>,
}

/// One runner's part of a DXMT job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DxmtRunnerResult {
    pub path: PathBuf,
    pub name: String,
    pub kind: RunnerKind,
    pub outcome: TargetOutcome,
    /// What the runner should know beside its outcome, such as that it does
    /// not use Direct3D 12.
    pub notes: Vec<String>,
    /// What its DXMT folder holds after the job, read from disk.
    pub view: DxmtView,
}

/// One bottle's part of a DXMT job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DxmtBottleResult {
    pub path: PathBuf,
    pub name: String,
    pub outcome: TargetOutcome,
    /// The trusted root, DXMT_ENABLE_NVEXT, then each mirrored DLL: what
    /// was done to it and its state after the job, read from disk.
    pub files: Vec<FileReport>,
    /// Sentences on how the work was done, such as why an Arm bottle keeps
    /// its CrossOver's own DXMT.
    pub notes: Vec<String>,
}

/// The CrossOver bottles a DXMT job puts DXMT into, and the CrossOver
/// whose DXMT they take. Every CrossOver runs the same bottles, so the
/// source is named rather than found: it is the CrossOver whose page the
/// bottles were picked on.
#[derive(Debug, Clone, Copy)]
pub struct DxmtBottles<'a> {
    pub source: &'a Path,
    pub bottles: &'a [PathBuf],
}

/// The CrossOver bottles a GPTK install names, and the CrossOver whose GPTK
/// they take. As with [`DxmtBottles`], the source is named rather than
/// found: it is the CrossOver whose page the bottles were picked on.
#[derive(Debug, Clone, Copy)]
pub struct GptkBottles<'a> {
    pub source: &'a Path,
    pub bottles: &'a [PathBuf],
}

/// What a DXMT install or restore did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DxmtJobReport {
    /// One per runner named, in the order given.
    pub runners: Vec<DxmtRunnerResult>,
    /// One per bottle named, in the order given.
    pub bottles: Vec<DxmtBottleResult>,
}

/// Whether a bottle may get the identity after the runner step of apply.
pub(crate) fn may_set_bottles(runner_name: &str, wine: &Summary) -> Result<(), String> {
    match wine {
        Summary::Patched => Ok(()),
        other => Err(format!(
            "Left alone, because {runner_name}'s Wine does not report the identity ({}).",
            describe(other)
        )),
    }
}

/// Whether bottles may lose the identity after the runner step of
/// restore: `still_reporting` names the runners whose Wine still reports it.
pub(crate) fn may_unset_bottles(still_reporting: &[String]) -> Result<(), String> {
    match still_reporting {
        [] => Ok(()),
        names => Err(format!(
            "Left alone, because Wine of {} still reports the identity.",
            names.join(", ")
        )),
    }
}

/// Whether a Wine in this state still tells Windows it is the identity.
pub(crate) fn reports_identity(wine: &Summary) -> bool {
    matches!(
        wine,
        Summary::Patched
            | Summary::PatchedUnsigned
            | Summary::PatchedEarlierIdentity
            | Summary::PartlyPatched
    )
}

fn describe(summary: &Summary) -> String {
    match summary {
        Summary::Original => "it is original".into(),
        Summary::Patched => "it is patched".into(),
        Summary::PatchedUnsigned => "it is patched but unsigned".into(),
        Summary::PatchedEarlierIdentity => "it carries an earlier identity".into(),
        Summary::PartlyPatched => "it is partly patched".into(),
        Summary::Unsupported { reason } => format!("unsupported: {reason}"),
        Summary::Missing => "its files are missing".into(),
    }
}

/// A bottle's outcome from what set or unset did.
pub(crate) fn bottle_outcome(change: &crate::error::Result<BottleChange>) -> TargetOutcome {
    match change {
        Ok(BottleChange { changed: true, .. }) => TargetOutcome::Done,
        Ok(BottleChange {
            skipped: Some(reason),
            ..
        }) => TargetOutcome::Refused {
            reason: reason.clone(),
        },
        Ok(_) => TargetOutcome::Unchanged,
        Err(e) => TargetOutcome::Failed {
            reason: e.to_string(),
        },
    }
}

/// How a log line starts for the bottle `name`: as a bottle, so one named
/// like a component, such as "DXMT", is not read as that component.
pub(crate) fn bottle_prefix(name: &str) -> String {
    format!("Bottle {name}: ")
}

/// How a step names the bottle `name`, for the same reason.
pub(crate) fn the_bottle(name: &str) -> String {
    format!("the bottle “{name}”")
}

/// The log line of the bottle `name`, left alone for `reason`. The window
/// says it too, of a bottle it leaves out of a job.
pub fn bottle_left_alone(name: &str, reason: &str) -> String {
    format!("{}left alone: {reason}", bottle_prefix(name))
}

/// The log lines for a bottle, from what set or unset did: which settings
/// were set, which removed, which the bottle keeps as its own, and why
/// nothing was done when something stopped it.
pub(crate) fn bottle_log(name: &str, change: &crate::error::Result<BottleChange>) -> Vec<String> {
    let prefix = bottle_prefix(name);
    let change = match change {
        Ok(change) => change,
        Err(e) => return vec![format!("{prefix}failed: {e}")],
    };
    let mut lines = Vec::new();
    for (keys, what) in [
        (&change.added, "set"),
        (&change.removed, "removed"),
        (&change.kept_own, "kept its own"),
    ] {
        if !keys.is_empty() {
            lines.push(format!("{prefix}{what} {}", keys.join(", ")));
        }
    }
    if let Some(reason) = &change.skipped {
        lines.push(bottle_left_alone(name, reason));
    }
    if lines.is_empty() {
        lines.push(format!("{prefix}unchanged"));
    }
    lines
}

/// The bottle result for a bottle left alone.
pub(crate) fn left_alone(bottle: &Bottle, reason: String) -> BottleResult {
    BottleResult {
        path: bottle.dir.clone(),
        name: bottle.name.clone(),
        outcome: TargetOutcome::Refused { reason },
        identity: bottle.identity.clone(),
        change: None,
    }
}

#[cfg(test)]
mod tests;

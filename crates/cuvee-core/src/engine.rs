//! The entry point: one value holding where to look and how to sign and
//! check for running processes, with every operation the app needs.

use std::path::{Path, PathBuf};

use crate::bottle::{self, Bottle, BottleChange};
use crate::crossover::{self, CrossOverInstall, GptkDir, ProcessProbe, Ps};
use crate::error::{Blocker, Error, Result};
use crate::identity::GpuIdentity;
use crate::jobs::{self, BottleResult, GptkResult, JobReport, JobSink, RunnerResult};
use crate::patch::{self, Codesign, Signer, Target};
use crate::paths::Paths;
use crate::report::{FileReport, Outcome, Report, Summary};
use crate::runner::{self, GptkView, Runner, RunnerKind};
use crate::yaagl::{self, YaaglInstall};

/// Why Yaagl shows as found but not patchable.
const YAAGL_NOT_YET: &str = "patching Yaagl is not available yet";

fn log_files(sink: &dyn JobSink, files: &[FileReport]) {
    for f in files {
        let what = match &f.outcome {
            Outcome::Unchanged => "unchanged".to_owned(),
            Outcome::Patched => "patched".to_owned(),
            Outcome::Resigned => "signed again".to_owned(),
            Outcome::Restored {
                signature_verified: true,
            } => "restored".to_owned(),
            Outcome::Restored {
                signature_verified: false,
            } => "restored, but codesign rejects the original".to_owned(),
            Outcome::Refused { reason } => format!("left alone: {reason}"),
            Outcome::Failed { reason } => format!("failed: {reason}"),
        };
        sink.log(&format!("{}: {what}", f.label));
    }
}

fn describe_unsupported(summary: &Summary) -> String {
    match summary {
        Summary::Unsupported { reason } => reason.clone(),
        _ => "no file of this runner could be worked on".into(),
    }
}

pub struct Engine {
    paths: Paths,
    signer: Box<dyn Signer>,
    processes: Box<dyn ProcessProbe>,
}

impl Engine {
    /// An engine signing with codesign and listing processes with ps.
    pub fn new(paths: Paths) -> Engine {
        Engine {
            paths,
            signer: Box::new(Codesign),
            processes: Box::new(Ps),
        }
    }

    pub fn with_signer(mut self, signer: Box<dyn Signer>) -> Engine {
        self.signer = signer;
        self
    }

    pub fn with_process_probe(mut self, processes: Box<dyn ProcessProbe>) -> Engine {
        self.processes = processes;
        self
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    /// CrossOver.app and CrossOver Preview.app in the applications folders.
    pub fn find_crossover(&self) -> Vec<CrossOverInstall> {
        crossover::find(&self.paths)
    }

    /// An app bundle picked by hand; refused unless it is CrossOver.
    pub fn inspect_crossover(&self, app: &Path) -> Result<CrossOverInstall> {
        crossover::inspect(app)
    }

    /// Bottles in CrossOver's bottle folder, judged against `identity`.
    pub fn find_bottles(&self, identity: &GpuIdentity) -> Result<Vec<Bottle>> {
        bottle::find(&self.paths.bottle_dir, identity)
    }

    /// A bottle folder picked by hand.
    pub fn inspect_bottle(&self, dir: &Path, identity: &GpuIdentity) -> Result<Bottle> {
        bottle::inspect(dir, identity)
    }

    pub fn find_yaagl(&self) -> Vec<YaaglInstall> {
        yaagl::find(&self.paths.application_support)
    }

    /// Reasons patching `install` must not start now, as sentences a person
    /// can act on. Apply and restore refuse on the same conditions.
    pub fn preflight(&self, install: &CrossOverInstall, identity: &GpuIdentity) -> Vec<Blocker> {
        let mut targets = install
            .wine_targets(&self.paths, identity)
            .unwrap_or_default();
        for gptk in &install.gptk {
            if let Ok(target) = install.d3dmetal_target(&self.paths, gptk, identity) {
                targets.push(target);
            }
        }
        install.blockers(self.processes.as_ref(), &targets)
    }

    /// State of Wine's identity (winemac.so, win32u.so) against `identity`.
    pub fn wine_identity_status(
        &self,
        install: &CrossOverInstall,
        identity: &GpuIdentity,
    ) -> Result<Report> {
        let targets = install.wine_targets(&self.paths, identity)?;
        Ok(Report::new(
            targets
                .iter()
                .map(|t| patch::status(t, self.signer.as_ref()))
                .collect(),
        ))
    }

    pub fn apply_wine_identity(
        &self,
        install: &CrossOverInstall,
        identity: &GpuIdentity,
    ) -> Result<Report> {
        let targets = install.wine_targets(&self.paths, identity)?;
        self.guarded(install, &targets, |t| patch::apply(t, self.signer.as_ref()))
    }

    pub fn restore_wine_identity(
        &self,
        install: &CrossOverInstall,
        identity: &GpuIdentity,
    ) -> Result<Report> {
        let targets = install.wine_targets(&self.paths, identity)?;
        self.guarded(install, &targets, |t| {
            patch::restore(t, self.signer.as_ref())
        })
    }

    /// State of D3DMetal's NVAPI identity in one GPTK folder.
    pub fn d3dmetal_identity_status(
        &self,
        install: &CrossOverInstall,
        gptk: &GptkDir,
        identity: &GpuIdentity,
    ) -> Result<Report> {
        let target = install.d3dmetal_target(&self.paths, gptk, identity)?;
        Ok(Report::new(vec![patch::status(
            &target,
            self.signer.as_ref(),
        )]))
    }

    pub fn apply_d3dmetal_identity(
        &self,
        install: &CrossOverInstall,
        gptk: &GptkDir,
        identity: &GpuIdentity,
    ) -> Result<Report> {
        let target = install.d3dmetal_target(&self.paths, gptk, identity)?;
        self.guarded(install, &[target], |t| {
            patch::apply(t, self.signer.as_ref())
        })
    }

    pub fn restore_d3dmetal_identity(
        &self,
        install: &CrossOverInstall,
        gptk: &GptkDir,
        identity: &GpuIdentity,
    ) -> Result<Report> {
        let target = install.d3dmetal_target(&self.paths, gptk, identity)?;
        self.guarded(install, &[target], |t| {
            patch::restore(t, self.signer.as_ref())
        })
    }

    /// Gives a bottle the DXGI identity its backend takes from settings.
    pub fn set_bottle_identity(
        &self,
        bottle: &Bottle,
        identity: &GpuIdentity,
    ) -> Result<BottleChange> {
        bottle::set(bottle, identity)
    }

    /// Removes the settings set would write, leaving the bottle's own.
    pub fn unset_bottle_identity(
        &self,
        bottle: &Bottle,
        identity: &GpuIdentity,
    ) -> Result<BottleChange> {
        bottle::unset(bottle, identity)
    }

    /// Every runner found: CrossOver installs in the applications folders,
    /// then Yaagl folders.
    pub fn runners(&self) -> Vec<Runner> {
        let mut found: Vec<Runner> = self
            .find_crossover()
            .iter()
            .map(|i| self.crossover_view(i))
            .collect();
        found.extend(self.find_yaagl().iter().map(|y| self.yaagl_view(y)));
        found
    }

    /// A runner picked by hand: a CrossOver app or a Yaagl folder.
    pub fn inspect_runner(&self, path: &Path) -> Result<Runner> {
        if let Some(yaagl) = yaagl::inspect(path) {
            return Ok(self.yaagl_view(&yaagl));
        }
        match crossover::inspect(path) {
            Ok(install) => Ok(self.crossover_view(&install)),
            Err(Error::NotCrossOver { why, .. }) => Err(Error::NotRunner {
                path: path.to_path_buf(),
                why: format!("it is neither a Yaagl folder nor a CrossOver app ({why})"),
            }),
            Err(e) => Err(e),
        }
    }

    /// Bottles of the CrossOver family, judged against its identity.
    pub fn bottles(&self) -> Result<Vec<Bottle>> {
        self.find_bottles(RunnerKind::CrossOver.identity())
    }

    fn crossover_view(&self, install: &CrossOverInstall) -> Runner {
        let identity = RunnerKind::CrossOver.identity();
        let unsupported = |e: Error| Report {
            files: Vec::new(),
            summary: Summary::Unsupported {
                reason: e.to_string(),
            },
        };
        Runner {
            kind: RunnerKind::CrossOver,
            name: install.name.clone(),
            path: install.app.clone(),
            version: (!install.version.is_empty()).then(|| install.version.clone()),
            wine_version: install
                .wine_unix_dir
                .as_deref()
                .and_then(runner::wine_version),
            wine: self
                .wine_identity_status(install, identity)
                .unwrap_or_else(unsupported),
            gptk: install
                .gptk
                .iter()
                .map(|g| GptkView {
                    dir: g.dir.clone(),
                    d3dmetal_version: g.d3dmetal_version.clone(),
                    identity: self
                        .d3dmetal_identity_status(install, g, identity)
                        .unwrap_or_else(unsupported),
                })
                .collect(),
            dxmt_present: install.dxmt_dir.is_some(),
            blockers: self.preflight(install, identity),
        }
    }

    fn yaagl_view(&self, install: &YaaglInstall) -> Runner {
        Runner {
            kind: RunnerKind::Yaagl,
            name: install
                .dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: install.dir.clone(),
            version: None,
            wine_version: install
                .wine_unix_dir
                .as_deref()
                .and_then(runner::wine_version),
            wine: Report {
                files: Vec::new(),
                summary: Summary::Unsupported {
                    reason: YAAGL_NOT_YET.into(),
                },
            },
            gptk: Vec::new(),
            dxmt_present: install.dxmt_dir.is_some(),
            blockers: Vec::new(),
        }
    }

    /// Applies the identity of the runner's kind to the runner at
    /// `runner`, then to the bottles at `bottles`. The rules are in
    /// [`crate::jobs`].
    pub fn apply_identity(
        &self,
        runner: &Path,
        bottles: &[PathBuf],
        sink: &dyn JobSink,
    ) -> Result<JobReport> {
        let (install, bottles) = self.prepare_job(runner, bottles)?;
        let identity = RunnerKind::CrossOver.identity();
        let runner = self.runner_step(&install, identity, true, sink);
        let gate = jobs::may_set_bottles(&install.name, &runner.wine.summary);
        let bottles = bottles
            .iter()
            .map(|b| self.bottle_step(b, identity, &gate, true, sink))
            .collect();
        Ok(JobReport { runner, bottles })
    }

    /// Restores the runner at `runner`, then takes the identity out of the
    /// bottles at `bottles` unless a CrossOver install still reports it.
    pub fn restore_identity(
        &self,
        runner: &Path,
        bottles: &[PathBuf],
        sink: &dyn JobSink,
    ) -> Result<JobReport> {
        let (install, bottles) = self.prepare_job(runner, bottles)?;
        let identity = RunnerKind::CrossOver.identity();
        let runner = self.runner_step(&install, identity, false, sink);
        let mut family = self.find_crossover();
        if !family.iter().any(|i| i.app == install.app) {
            family.push(install.clone());
        }
        let still: Vec<String> = family
            .iter()
            .filter(|i| {
                self.wine_identity_status(i, identity)
                    .is_ok_and(|r| jobs::reports_identity(&r.summary))
            })
            .map(|i| i.name.clone())
            .collect();
        let gate = jobs::may_unset_bottles(&still);
        let bottles = bottles
            .iter()
            .map(|b| self.bottle_step(b, identity, &gate, false, sink))
            .collect();
        Ok(JobReport { runner, bottles })
    }

    /// Checks everything a job names, then the blockers, before anything is
    /// touched.
    fn prepare_job(
        &self,
        runner: &Path,
        bottles: &[PathBuf],
    ) -> Result<(CrossOverInstall, Vec<Bottle>)> {
        if yaagl::inspect(runner).is_some() {
            return Err(Error::NotSupported {
                path: runner.to_path_buf(),
                why: YAAGL_NOT_YET.into(),
            });
        }
        let install = crossover::inspect(runner).map_err(|e| match e {
            Error::NotCrossOver { path, why } => Error::NotRunner { path, why },
            e => e,
        })?;
        let identity = RunnerKind::CrossOver.identity();
        let bottles = bottles
            .iter()
            .map(|dir| self.inspect_bottle(dir, identity))
            .collect::<Result<Vec<_>>>()?;
        let reasons = self.preflight(&install, identity);
        if !reasons.is_empty() {
            return Err(Error::Blocked { reasons });
        }
        Ok((install, bottles))
    }

    /// Wine's files, then D3DMetal in every supported GPTK folder.
    fn runner_step(
        &self,
        install: &CrossOverInstall,
        identity: &GpuIdentity,
        apply: bool,
        sink: &dyn JobSink,
    ) -> RunnerResult {
        let act = |t: &Target| {
            if apply {
                patch::apply(t, self.signer.as_ref())
            } else {
                patch::restore(t, self.signer.as_ref())
            }
        };
        sink.step(if apply {
            "Patching Wine"
        } else {
            "Restoring Wine"
        });
        let wine = match install.wine_targets(&self.paths, identity) {
            Ok(targets) => Report::new(targets.iter().map(act).collect()),
            Err(e) => Report {
                files: Vec::new(),
                summary: Summary::Unsupported {
                    reason: e.to_string(),
                },
            },
        };
        log_files(sink, &wine.files);
        let mut gptk = Vec::new();
        for folder in &install.gptk {
            let Ok(target) = install.d3dmetal_target(&self.paths, folder, identity) else {
                continue;
            };
            let state = patch::status(&target, self.signer.as_ref());
            if let crate::report::FileState::Unrecognised { reason } = &state.before {
                sink.log(&format!("{}: left out, {reason}", folder.dir.display()));
                continue;
            }
            sink.step(&format!(
                "{} D3DMetal in {}",
                if apply { "Patching" } else { "Restoring" },
                folder
                    .dir
                    .file_name()
                    .map(|n| n.to_string_lossy())
                    .unwrap_or_default()
            ));
            let report = Report::new(vec![act(&target)]);
            log_files(sink, &report.files);
            gptk.push(GptkResult {
                dir: folder.dir.clone(),
                report,
            });
        }
        let all: Vec<FileReport> = wine
            .files
            .iter()
            .chain(gptk.iter().flat_map(|g| &g.report.files))
            .cloned()
            .collect();
        let mut outcome = jobs::fold(&all);
        if all.is_empty() {
            outcome = jobs::TargetOutcome::Refused {
                reason: describe_unsupported(&wine.summary),
            };
        }
        sink.target_finished(&install.app, &outcome);
        RunnerResult {
            path: install.app.clone(),
            name: install.name.clone(),
            outcome,
            wine,
            gptk,
        }
    }

    fn bottle_step(
        &self,
        bottle: &Bottle,
        identity: &GpuIdentity,
        gate: &std::result::Result<(), String>,
        apply: bool,
        sink: &dyn JobSink,
    ) -> BottleResult {
        let result = match gate {
            Err(reason) => {
                sink.log(&format!("{}: {reason}", bottle.name));
                jobs::left_alone(bottle, reason.clone())
            }
            Ok(()) => {
                let change = if apply {
                    bottle::set(bottle, identity)
                } else {
                    bottle::unset(bottle, identity)
                };
                for line in jobs::bottle_log(&bottle.name, &change) {
                    sink.log(&line);
                }
                let outcome = jobs::bottle_outcome(&change);
                BottleResult {
                    path: bottle.dir.clone(),
                    name: bottle.name.clone(),
                    outcome,
                    identity: bottle::inspect(&bottle.dir, identity)
                        .map(|b| b.identity)
                        .unwrap_or_else(|_| bottle.identity.clone()),
                    change: change.ok(),
                }
            }
        };
        sink.target_finished(&result.path, &result.outcome);
        result
    }

    fn guarded(
        &self,
        install: &CrossOverInstall,
        targets: &[Target],
        act: impl Fn(&Target) -> crate::report::FileReport,
    ) -> Result<Report> {
        let reasons = install.blockers(self.processes.as_ref(), targets);
        if !reasons.is_empty() {
            return Err(Error::Blocked { reasons });
        }
        Ok(Report::new(targets.iter().map(act).collect()))
    }
}

#[cfg(test)]
mod tests;

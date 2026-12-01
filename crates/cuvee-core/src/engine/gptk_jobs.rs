//! The GPTK jobs: Apple's image downloaded once and installed into each
//! CrossOver named, or CrossOver's own GPTK put back.
//!
//! The rules, each tested in `engine::tests`:
//!
//! 1. Everything named is checked before anything is downloaded or
//!    touched: each path must be a CrossOver app, none may be running or
//!    awaiting its first launch, every folder written to must be writable
//!    and every volume must have room. Installing also needs a key store.
//! 2. A cancel is seen between steps, never inside an install. With
//!    nothing changed yet, the job is [`Error::Cancelled`]; once an install
//!    changed, the report says which changed and which were left.
//! 3. The image is detached and deleted on every way out.
//! 4. Each install gets one outcome and is read again from disk after.
//!
//! Bottles (the CA and the mirrored DLLs) come with the next part of this
//! work; these jobs touch only the CrossOver installs.

use std::fs;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use super::{Engine, unsupported};
use crate::apple::{AppleCookies, Download, GptkRelease};
use crate::crossover::{self, CrossOverInstall, GptkDir};
use crate::dmg::{self, Attached};
use crate::error::{Blocker, Error, Result};
use crate::gptk::install::{self, Done, GptkKind, Stop, Work};
use crate::gptk::{Payload, tree};
use crate::jobs::{CancelToken, GptkInstallResult, GptkJobReport, JobSink, TargetOutcome};
use crate::paths::Paths;
use crate::runner::RunnerKind;
use crate::signing::{self, SigningError};

/// Bytes one GPTK tree takes, with room to grow: 4.0 beta 3's measures
/// 71 MB.
const TREE_BYTES: u64 = 200_000_000;
/// Bytes Apple's image takes. It holds one tree, compressed, so a tree's
/// room is enough.
const IMAGE_BYTES: u64 = TREE_BYTES;
/// The name the image is downloaded under, whatever the release.
const IMAGE_NAME: &str = "GPTK.dmg";

/// The downloaded image, deleted when the job is done with it.
struct Image(PathBuf);

impl Drop for Image {
    fn drop(&mut self) {
        // Nobody to report to here; a leftover is replaced by the next
        // download.
        let _ = fs::remove_file(&self.0);
    }
}

impl Engine {
    /// Downloads Apple's `release` with `cookies` and installs it into each
    /// CrossOver at `apps`. `cookies` come back as Apple left them. The
    /// rules are in this module's documentation.
    pub fn install_gptk(
        &self,
        apps: &[PathBuf],
        release: &GptkRelease,
        cookies: &mut AppleCookies,
        sink: &dyn JobSink,
        cancel: &CancelToken,
    ) -> Result<GptkJobReport> {
        let store = self.key_store.as_deref().ok_or_else(|| {
            Error::Signing(SigningError::KeyStore("no key store was given".into()))
        })?;
        let installs = self.prepare_gptk(apps, true)?;
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let (chain, _) = signing::load_or_create(&self.paths.signing(), store)?;
        let mounts = self.paths.mounts();
        for mount in dmg::sweep(&mounts)? {
            sink.log(&format!(
                "{}: detached, left by an earlier run",
                mount.display()
            ));
        }
        let image = Image(self.paths.downloads().join(IMAGE_NAME));
        sink.step("Downloading GPTK");
        let download = self
            .apple
            .download(cookies, release, &image.0, &mut |progress| {
                sink.progress(progress.received, progress.total);
                if cancel.is_cancelled() {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            })?;
        if download == Download::Cancelled {
            return Err(Error::Cancelled);
        }
        sink.step("Checking GPTK");
        let attached = Attached::attach(&image.0, &mounts)?;
        let payload = Payload::open(attached.mount_point(), self.verifier.as_ref())?;
        let mut installs_done = Vec::new();
        let mut changed = false;
        for install in &installs {
            let outcome = if cancel.is_cancelled() {
                let reason = "Cancelled before GPTK went in, so it was left as it was.";
                sink.log(&format!("{}: {reason}", install.name));
                TargetOutcome::Refused {
                    reason: reason.into(),
                }
            } else {
                sink.step(&format!("Installing GPTK into {}", install.name));
                let done = self.with_work(install, sink, |work| {
                    install::install(
                        work,
                        &payload,
                        &release.version,
                        self.verifier.as_ref(),
                        &chain,
                    )
                });
                outcome_of(done, &install.name, sink)
            };
            changed |= outcome == TargetOutcome::Done;
            installs_done.push(self.gptk_result(install, outcome, sink));
        }
        if let Err(e) = attached.detach() {
            sink.log(&e.to_string());
        }
        if !changed && cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        Ok(GptkJobReport {
            installs: installs_done,
        })
    }

    /// Puts CrossOver's own GPTK back into each CrossOver at `apps`, where
    /// it was kept for that version.
    pub fn restore_gptk(&self, apps: &[PathBuf], sink: &dyn JobSink) -> Result<GptkJobReport> {
        let installs = self.prepare_gptk(apps, false)?;
        let installs = installs
            .iter()
            .map(|install| {
                sink.step(&format!(
                    "Putting back CrossOver's own GPTK in {}",
                    install.name
                ));
                let done = self.with_work(install, sink, install::restore);
                let outcome = outcome_of(done, &install.name, sink);
                self.gptk_result(install, outcome, sink)
            })
            .collect();
        Ok(GptkJobReport { installs })
    }

    /// Checks every app named and what a job on it needs, before anything
    /// is touched.
    fn prepare_gptk(&self, apps: &[PathBuf], installing: bool) -> Result<Vec<CrossOverInstall>> {
        let installs = apps
            .iter()
            .map(|app| {
                crossover::inspect(app).map_err(|e| match e {
                    Error::NotCrossOver { path, why } => Error::NotRunner { path, why },
                    e => e,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let mut reasons = Vec::new();
        for install in &installs {
            reasons.extend(install.blockers(self.processes.as_ref(), &[]));
            let Some(dir) = install::current_dir(install) else {
                continue;
            };
            let originals = self.paths.originals(&install.name, &install.version);
            let record = self.paths.installed_gptk(&install.name, &install.version);
            reasons.extend(crossover::not_writable(
                std::slice::from_ref(&dir),
                &[tree::incoming(&dir), originals, record],
            ));
        }
        reasons.extend(space_blockers(
            &space_needs(&self.paths, &installs, installing),
            free_space,
        ));
        if reasons.is_empty() {
            Ok(installs)
        } else {
            Err(Error::Blocked { reasons })
        }
    }

    fn with_work<T>(
        &self,
        install: &CrossOverInstall,
        sink: &dyn JobSink,
        act: impl FnOnce(&Work) -> T,
    ) -> T {
        let identity = RunnerKind::CrossOver.identity();
        let d3dmetal = |dir: &Path| install::d3dmetal_of(&self.paths, install, identity, dir);
        let log = |line: &str| sink.log(&format!("{}: {line}", install.name));
        act(&Work {
            paths: &self.paths,
            install,
            d3dmetal: &d3dmetal,
            signer: self.signer.as_ref(),
            log: &log,
        })
    }

    /// One install's result, read again from disk.
    fn gptk_result(
        &self,
        install: &CrossOverInstall,
        outcome: TargetOutcome,
        sink: &dyn JobSink,
    ) -> GptkInstallResult {
        sink.target_finished(&install.app, &outcome);
        let read = crossover::inspect(&install.app).unwrap_or_else(|_| install.clone());
        let current = read
            .gptk
            .iter()
            .find(|gptk| install::kind(&gptk.dir) == GptkKind::Current)
            .cloned()
            .or_else(|| {
                install::current_dir(&read).map(|dir| GptkDir {
                    dir,
                    d3dmetal_version: None,
                })
            });
        let (source, dlls, identity) = match current {
            Some(gptk) => {
                let view = self.gptk_view(&read, &gptk);
                (view.source, view.dlls, view.identity)
            }
            None => (
                install::GptkSource::Unrecognised {
                    reason: "there is no library folder".into(),
                },
                Vec::new(),
                unsupported(Error::NotSupported {
                    path: install.app.clone(),
                    why: "there is no library folder".into(),
                }),
            ),
        };
        GptkInstallResult {
            path: install.app.clone(),
            name: install.name.clone(),
            outcome,
            source,
            dlls,
            identity,
        }
    }
}

/// The outcome of an install or restore, with its reason logged.
fn outcome_of(
    done: std::result::Result<Done, Stop>,
    name: &str,
    sink: &dyn JobSink,
) -> TargetOutcome {
    let (outcome, line) = match done {
        Ok(Done::Changed) => (TargetOutcome::Done, "done".to_owned()),
        Ok(Done::Unchanged(reason)) => (TargetOutcome::Unchanged, format!("unchanged: {reason}")),
        Err(Stop::Refused(reason)) => (
            TargetOutcome::Refused {
                reason: reason.clone(),
            },
            format!("left alone: {reason}"),
        ),
        Err(Stop::Failed(reason)) => (
            TargetOutcome::Failed {
                reason: reason.clone(),
            },
            format!("failed: {reason}"),
        ),
    };
    sink.log(&format!("{name}: {line}"));
    outcome
}

/// What a job writes where: the image once when installing, a new tree
/// beside each CrossOver's, and CrossOver's own tree kept the first time.
fn space_needs(
    paths: &Paths,
    installs: &[CrossOverInstall],
    installing: bool,
) -> Vec<(PathBuf, u64)> {
    let mut needs = Vec::new();
    if installing {
        needs.push((paths.downloads(), IMAGE_BYTES));
    }
    for install in installs {
        let Some(dir) = install::current_dir(install) else {
            continue;
        };
        needs.push((dir, TREE_BYTES));
        if installing && !install::original_kept(paths, install) {
            needs.push((paths.originals(&install.name, &install.version), TREE_BYTES));
        }
    }
    needs
}

/// Blockers for volumes without room for what is written to them: `needs`
/// pairs a path with the bytes written below it, and `volume` tells the
/// volume a path is on and its free bytes.
fn space_blockers(
    needs: &[(PathBuf, u64)],
    volume: impl Fn(&Path) -> Option<(u64, u64)>,
) -> Vec<Blocker> {
    let mut volumes: Vec<(u64, PathBuf, u64, u64)> = Vec::new();
    for (path, bytes) in needs {
        let Some((id, available)) = volume(path) else {
            continue;
        };
        match volumes.iter_mut().find(|(seen, ..)| *seen == id) {
            Some((_, _, needed, _)) => *needed = needed.saturating_add(*bytes),
            None => volumes.push((id, path.clone(), *bytes, available)),
        }
    }
    volumes
        .into_iter()
        .filter(|(_, _, needed, available)| available < needed)
        .map(|(_, path, needed, available)| Blocker::NotEnoughSpace {
            path,
            needed,
            available,
        })
        .collect()
}

/// The volume `path` is on, or will be once made, and its free bytes.
fn free_space(path: &Path) -> Option<(u64, u64)> {
    let existing = path.ancestors().find(|dir| dir.exists())?;
    let stat = rustix::fs::statvfs(existing).ok()?;
    Some((stat.f_fsid, stat.f_bavail.saturating_mul(stat.f_frsize)))
}

#[cfg(test)]
mod tests;

//! The DXMT jobs: a build downloaded, prepared once and installed into
//! each runner named, or each runner's own DXMT put back.
//!
//! The rules, each tested in `dxmt_jobs::tests`:
//!
//! 1. A job names at least one runner and no bottle yet. Everything named
//!    is checked before anything is downloaded or touched: each path must
//!    be a CrossOver app or a Yaagl folder, none may be running or awaiting
//!    its first launch, every folder written to must be writable and every
//!    volume must have room. Installing also needs a key store.
//! 2. Preparing a build happens under Cuvee's `Downloads/dxmt` folder. What
//!    an earlier run left of the same build there is removed first; on any
//!    failure or cancel nothing of it is left, and once the job is done the
//!    prepared build goes too.
//! 3. Direct3D 12 asked of a build without it refuses the job after the
//!    download and before any runner changes. Only CrossOver takes
//!    `d3d12.dll`; a Yaagl named in such a job says it does not use it.
//! 4. A cancel is seen during the download and between steps, never inside
//!    one. With nothing changed yet, the job is [`Error::Cancelled`]; once a
//!    runner changed, the report says which changed and which were left.
//! 5. Each runner gets one outcome and is read again from disk after.

use std::fs::{self, DirBuilder};
use std::ops::ControlFlow;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use super::Engine;
use super::gptk_jobs::{free_space, outcome_of, space_blockers};
use crate::crossover::{self, CrossOverInstall, not_writable};
use crate::dxmt::install::{self as dxmt_install, Place};
use crate::dxmt::{self, Archive, DxmtError, DxmtPayload, DxmtView};
use crate::error::{Blocker, Error, Result};
use crate::github::{DxmtBuild, GithubError};
use crate::gptk::tree;
use crate::jobs::{CancelToken, DxmtJobReport, DxmtRunnerResult, JobSink, TargetOutcome};
use crate::net::{Download, DownloadProgress};
use crate::paths::Paths;
use crate::runner::RunnerKind;
use crate::signing::{self, SigningError};
use crate::yaagl::{self, YaaglInstall};

/// The folder under Cuvee's downloads where DXMT builds are prepared.
const WORK_DIR: &str = "dxmt";
/// A commit is shown by the first seven digits of its id, as Git does.
const SHORT_SHA: usize = 7;
/// The folders a build is unpacked into are this user's alone.
const PRIVATE: u32 = 0o700;
/// Bytes a build takes in Cuvee's downloads while it is prepared: its
/// archives, them unpacked and the gathered build. v0.80's release
/// archive is 19 MB and unpacks to about 200 MB.
const BUILD_BYTES: u64 = 600_000_000;
/// Bytes one runner's DXMT folder takes, with room to grow: Yaagl's v0.80
/// holds 81 MB, and CrossOver's adds 32-bit and Arm builds.
const FOLDER_BYTES: u64 = 400_000_000;
/// Why a Yaagl named in a job asking for Direct3D 12 does not get it: its
/// launcher copies d3d10core, d3d11, dxgi, winemetal and nvngx from its
/// DXMT folder into Wine at each launch, never d3d12 (DXMT design §0.2).
const YAAGL_NO_D3D12: &str =
    "Direct3D 12 was not put in: Yaagl's launcher does not copy d3d12.dll from its DXMT folder.";
/// Why a runner was left alone when a cancel came before its turn.
const CANCELLED_BEFORE: &str = "Cancelled before DXMT went in, so it was left as it was.";

/// A runner a DXMT job works on.
enum Runner {
    CrossOver(CrossOverInstall),
    Yaagl(YaaglInstall),
}

impl Runner {
    fn path(&self) -> &Path {
        match self {
            Runner::CrossOver(install) => &install.app,
            Runner::Yaagl(install) => &install.dir,
        }
    }
}

/// Where one build is prepared.
struct Work {
    /// What each archive is downloaded to, with how it is packed and the
    /// folder it is unpacked into.
    archives: Vec<(PathBuf, Archive, PathBuf)>,
    /// The folder holding the unpacked folders.
    unpacked: PathBuf,
    /// The gathered and signed build.
    build: PathBuf,
    /// The build as people read it: a tag, or a short commit id.
    label: String,
}

impl Work {
    fn of(dir: &Path, build: &DxmtBuild) -> Work {
        match build {
            DxmtBuild::Release(release) => {
                let unpacked = dir.join(format!("{}.unpacked", release.tag));
                Work {
                    archives: vec![(
                        dir.join(&release.asset.name),
                        Archive::TarGz,
                        unpacked.join("release"),
                    )],
                    unpacked,
                    build: dir.join(&release.tag),
                    label: release.tag.clone(),
                }
            }
            DxmtBuild::Commit(commit) => {
                let key = format!("run-{}", commit.run_id);
                let unpacked = dir.join(format!("{key}.unpacked"));
                Work {
                    archives: ["x86_64", "x86"]
                        .iter()
                        .map(|half| {
                            (
                                dir.join(format!("{key}-{half}.zip")),
                                Archive::Zip,
                                unpacked.join(half),
                            )
                        })
                        .collect(),
                    unpacked,
                    build: dir.join(&key),
                    label: commit.sha.chars().take(SHORT_SHA).collect(),
                }
            }
        }
    }

    /// Everything of this build in the work folder.
    fn all(&self) -> Vec<&Path> {
        let mut all: Vec<&Path> = self.archives.iter().map(|(a, _, _)| a.as_path()).collect();
        all.extend([self.unpacked.as_path(), self.build.as_path()]);
        all
    }
}

impl Engine {
    /// Downloads `build` and installs it into each runner at `runners`: a
    /// CrossOver app (its `lib/dxmt`) or a Yaagl folder (its `dxmt`), with
    /// Direct3D 12 where `d3d12` and the runner takes it. `bottles` must be
    /// empty until bottles take DXMT. The rules are in this module's
    /// documentation.
    pub fn install_dxmt(
        &self,
        build: &DxmtBuild,
        runners: &[PathBuf],
        bottles: &[PathBuf],
        d3d12: bool,
        sink: &dyn JobSink,
        cancel: &CancelToken,
    ) -> Result<DxmtJobReport> {
        let named = self.dxmt_runners(runners, bottles)?;
        if self.key_store.is_none() {
            return Err(Error::Signing(SigningError::KeyStore(
                "no key store was given".into(),
            )));
        }
        self.dxmt_blockers(&named, true)?;
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let payload = self.prepare_dxmt(build, sink, cancel)?;
        let report = self.install_payload(&named, &payload, d3d12, sink, cancel);
        // The prepared build has served; a later install downloads again.
        if let Err(error) = remove(payload.root()) {
            sink.log(&error.to_string());
        }
        report
    }

    /// Puts back each runner's own DXMT, kept for its build when Cuvee
    /// first replaced it. `bottles` must be empty until bottles take DXMT.
    pub fn restore_dxmt(
        &self,
        runners: &[PathBuf],
        bottles: &[PathBuf],
        sink: &dyn JobSink,
    ) -> Result<DxmtJobReport> {
        let named = self.dxmt_runners(runners, bottles)?;
        self.dxmt_blockers(&named, false)?;
        let root = signing::kept_root(&self.paths.signing());
        let results = named
            .iter()
            .map(|(runner, place)| {
                sink.step(&format!("Putting back {}'s own DXMT", place.name));
                let log = |line: &str| sink.log(&format!("{}: {line}", place.name));
                let done = dxmt_install::restore(place, &log);
                let outcome = outcome_of(done, &place.name, sink);
                self.dxmt_result(runner, place, outcome, Vec::new(), root.as_ref(), sink)
            })
            .collect();
        Ok(DxmtJobReport { runners: results })
    }

    /// What the DXMT folder of the runner at `runner` holds, read from disk.
    pub fn dxmt_view(&self, runner: &Path) -> Result<DxmtView> {
        let (_, place) = self.dxmt_runner(runner)?;
        let root = signing::kept_root(&self.paths.signing());
        Ok(dxmt_install::view(&place, root.as_ref()))
    }

    /// Installs a prepared build into each runner of `named`.
    fn install_payload(
        &self,
        named: &[(Runner, Place)],
        payload: &DxmtPayload,
        d3d12: bool,
        sink: &dyn JobSink,
        cancel: &CancelToken,
    ) -> Result<DxmtJobReport> {
        if d3d12 && !payload.has_d3d12() {
            return Err(DxmtError::NoD3d12 {
                build: payload.build().to_owned(),
            }
            .into());
        }
        let root = signing::kept_root(&self.paths.signing());
        let mut changed = false;
        let mut results = Vec::new();
        for (runner, place) in named {
            let mut notes = Vec::new();
            if d3d12 && place.kind == RunnerKind::Yaagl {
                sink.log(&format!("{}: {YAAGL_NO_D3D12}", place.name));
                notes.push(YAAGL_NO_D3D12.to_owned());
            }
            let outcome = if cancel.is_cancelled() {
                sink.log(&format!("{}: {CANCELLED_BEFORE}", place.name));
                TargetOutcome::Refused {
                    reason: CANCELLED_BEFORE.into(),
                }
            } else {
                sink.step(&format!(
                    "Installing DXMT {} into {}",
                    payload.build(),
                    place.name
                ));
                let log = |line: &str| sink.log(&format!("{}: {line}", place.name));
                let done = dxmt_install::install(place, payload, d3d12, root.as_ref(), &log);
                outcome_of(done, &place.name, sink)
            };
            changed |= outcome == TargetOutcome::Done;
            results.push(self.dxmt_result(runner, place, outcome, notes, root.as_ref(), sink));
        }
        if !changed && cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        Ok(DxmtJobReport { runners: results })
    }

    /// The runners at `runners`, each with its DXMT folder, after the
    /// checks every job makes of what it names.
    fn dxmt_runners(
        &self,
        runners: &[PathBuf],
        bottles: &[PathBuf],
    ) -> Result<Vec<(Runner, Place)>> {
        if !bottles.is_empty() {
            return Err(DxmtError::BottlesNotYet.into());
        }
        if runners.is_empty() {
            return Err(Error::NothingNamed);
        }
        runners.iter().map(|path| self.dxmt_runner(path)).collect()
    }

    /// The runner at `path`: a Yaagl folder or a CrossOver app.
    fn dxmt_runner(&self, path: &Path) -> Result<(Runner, Place)> {
        if let Some(install) = yaagl::inspect(path) {
            let place = Place::yaagl(&self.paths, &install);
            return Ok((Runner::Yaagl(install), place));
        }
        let install = crossover::inspect(path).map_err(|e| match e {
            Error::NotCrossOver { path, why } => Error::NotRunner {
                path,
                why: format!("it is neither a Yaagl folder nor a CrossOver app ({why})"),
            },
            e => e,
        })?;
        let place = Place::crossover(&self.paths, &install).ok_or_else(|| Error::NotSupported {
            path: install.app.clone(),
            why: "it has no library folder to put DXMT into".into(),
        })?;
        Ok((Runner::CrossOver(install), place))
    }

    /// Every reason the job on `named` must not start now.
    fn dxmt_blockers(&self, named: &[(Runner, Place)], installing: bool) -> Result<()> {
        let mut reasons: Vec<Blocker> = Vec::new();
        for (runner, place) in named {
            reasons.extend(match runner {
                Runner::CrossOver(install) => install.blockers(self.processes.as_ref(), &[]),
                Runner::Yaagl(install) => install.running(&self.paths, self.processes.as_ref()),
            });
            reasons.extend(not_writable(
                std::slice::from_ref(&place.dir),
                &[
                    tree::incoming(&place.dir),
                    place.kept.clone(),
                    place.record.clone(),
                ],
            ));
        }
        let places: Vec<&Place> = named.iter().map(|(_, place)| place).collect();
        reasons.extend(space_blockers(
            &space_needs(&self.paths, &places, installing),
            free_space,
        ));
        if reasons.is_empty() {
            Ok(())
        } else {
            Err(Error::Blocked { reasons })
        }
    }

    /// One runner's result, read again from disk.
    fn dxmt_result(
        &self,
        runner: &Runner,
        place: &Place,
        outcome: TargetOutcome,
        notes: Vec<String>,
        root: Option<&x509_cert::Certificate>,
        sink: &dyn JobSink,
    ) -> DxmtRunnerResult {
        sink.target_finished(runner.path(), &outcome);
        DxmtRunnerResult {
            path: runner.path().to_path_buf(),
            name: place.name.clone(),
            kind: place.kind,
            outcome,
            notes,
            view: dxmt_install::view(place, root),
        }
    }

    /// Downloads `build`, checks it against the checksums DXMT lists,
    /// unpacks it, recognises DXMT's files and signs them, under Cuvee's
    /// downloads folder. Returns the signed build. The rules are in this
    /// module's documentation.
    pub(crate) fn prepare_dxmt(
        &self,
        build: &DxmtBuild,
        sink: &dyn JobSink,
        cancel: &CancelToken,
    ) -> Result<DxmtPayload> {
        let store = self.key_store.as_deref().ok_or_else(|| {
            Error::Signing(SigningError::KeyStore("no key store was given".into()))
        })?;
        let work = Work::of(&self.paths.downloads().join(WORK_DIR), build);
        for leftover in work.all() {
            remove(leftover)?;
        }
        let result = self.prepare(build, &work, store, sink, cancel);
        // The archives and the unpacked folders are never needed again; the
        // build only when it is complete.
        for path in work.all() {
            if result.is_ok() && path == work.build {
                continue;
            }
            if let Err(error) = remove(path) {
                sink.log(&error.to_string());
            }
        }
        result
    }

    fn prepare(
        &self,
        build: &DxmtBuild,
        work: &Work,
        store: &dyn signing::KeyStore,
        sink: &dyn JobSink,
        cancel: &CancelToken,
    ) -> Result<DxmtPayload> {
        let (chain, _) = signing::load_or_create(&self.paths.signing(), store)?;
        sink.step(&format!("Downloading DXMT {}", work.label));
        let mut progress = |now: DownloadProgress| {
            sink.progress(now.received, now.total);
            if cancel.is_cancelled() {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let download = match build {
            DxmtBuild::Release(release) => {
                self.github
                    .download_release(release, &work.archives[0].0, &mut progress)
            }
            DxmtBuild::Commit(commit) => self.github.download_commit_build(
                commit,
                &work.archives[0].0,
                &work.archives[1].0,
                &mut progress,
            ),
        }
        .map_err(|error: GithubError| DxmtError::from(error))?;
        if download == Download::Cancelled {
            return Err(Error::Cancelled);
        }
        sink.step(&format!("Checking DXMT {}", work.label));
        DirBuilder::new()
            .mode(PRIVATE)
            .create(&work.unpacked)
            .map_err(|error| dxmt::io_error(&work.unpacked, error))?;
        for (archive, kind, into) in &work.archives {
            dxmt::unpack(archive, *kind, into)?;
        }
        let sources: Vec<&Path> = work
            .archives
            .iter()
            .map(|(_, _, into)| into.as_path())
            .collect();
        let payload = DxmtPayload::gather(&sources, &work.build, &work.label)?;
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        sink.step(&format!("Signing DXMT {}", work.label));
        dxmt::sign(&payload, &chain, self.signer.as_ref())?;
        Ok(payload)
    }
}

/// What a job writes where: a build in Cuvee's downloads when installing,
/// a new folder beside each runner's, and a runner's own folder kept the
/// first time it is replaced.
fn space_needs(paths: &Paths, places: &[&Place], installing: bool) -> Vec<(PathBuf, u64)> {
    let mut needs = Vec::new();
    if installing {
        needs.push((paths.downloads(), BUILD_BYTES));
    }
    for place in places {
        needs.push((place.dir.clone(), FOLDER_BYTES));
        if installing && !place.kept.exists() {
            needs.push((place.kept.clone(), FOLDER_BYTES));
        }
    }
    needs
}

/// Removes a file or folder of Cuvee's own, if it is there.
fn remove(path: &Path) -> Result<()> {
    let gone = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    };
    gone.map_err(|error| Error::from(crate::dxmt::io_error(path, error)))
}

#[cfg(test)]
mod tests;

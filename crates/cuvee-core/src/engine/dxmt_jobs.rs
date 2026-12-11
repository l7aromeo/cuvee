//! The DXMT jobs: a build downloaded, prepared once and installed into
//! each runner named, then into each CrossOver bottle named; or what each
//! had before put back.
//!
//! The rules, each tested in `dxmt_jobs::tests`:
//!
//! 1. A job names a runner or a bottle. An install that names a runner
//!    needs a build; one that names bottles alone needs none, and downloads
//!    nothing. Everything named is checked before anything is downloaded or
//!    touched: each runner must be a CrossOver app or a Yaagl folder and
//!    each bottle a bottle, none may be running or awaiting its first
//!    launch, every folder written to must be writable and every volume
//!    must have room. While a bottle is to change, no CrossOver found may
//!    be running and no Windows process may have the bottle's files open.
//!    Installing also needs a key store.
//! 2. Preparing a build happens under Cuvee's `Downloads/dxmt` folder. What
//!    an earlier run left of the same build there is removed first; on any
//!    failure or cancel nothing of it is left, and once the job is done the
//!    prepared build goes too. The archives of a build prepared without
//!    fault, with no cancel by then, are kept for reuse (see
//!    [`crate::downloads`]); a cancel that comes later, during the
//!    installs, still keeps them. A kept build is used only once each
//!    archive is the size and SHA-256 the listing gives; one that is not is
//!    removed and downloaded again, saying so. A reused build is unpacked,
//!    checked and signed as a downloaded one is.
//! 3. Direct3D 12 asked of a build without it refuses the job after the
//!    download and before any runner changes. Only CrossOver takes
//!    `d3d12.dll`; a Yaagl named in such a job says it does not use it,
//!    and a CrossOver that runs Arm bottles says when the build's Arm half
//!    has none.
//! 4. A cancel is seen during the download and between steps, never inside
//!    one. With nothing changed yet, the job is [`Error::Cancelled`]; once a
//!    runner changed, the report says which changed and which were left.
//! 5. Each runner and each bottle gets one outcome and is read again from
//!    disk after.
//! 6. A bottle that runs games with DXMT gets Cuvee's root, then DLSS's
//!    pair as CrossOver's DLSS setting writes it, each where the bottle
//!    sets none: D3DM_ENABLE_METALFX=1 from macOS 26 on, as CrossOver
//!    keeps it off below, and DXMT_ENABLE_NVEXT=1 on any macOS. Writing
//!    one alone would not last, since CrossOver syncs the pair when it
//!    loads the bottle. Then nvapi64.dll and
//!    nvngx.dll from the first CrossOver of the job that ends with Cuvee's
//!    DXMT; with no runner named, from the first CrossOver found that holds
//!    Cuvee's DXMT, saying so when others found hold other builds. A DLL
//!    goes in only when its signature holds. A bottle of another backend,
//!    or with no such CrossOver, is left alone, saying why. A bottle's own
//!    value of either key is kept, "0" included.
//! 7. Restore puts back what DXMT's copies replaced and leaves GPTK's,
//!    takes out each of the pair only where Cuvee added it and the GPTK
//!    step does not rely on it, then Cuvee's roots once no DLL in the
//!    bottle is Cuvee's copy.
//!
//! Why a bottle takes DXMT's DLLs: its `system32` copy is a Wine
//! placeholder, which makes Wine load DXMT's builtin, so a game's process
//! runs the same DLLs either way. What the copies change is what is read by
//! path: NGX loads nvngx.dll by the full path it looks up, and
//! WinVerifyTrust checks the file found there. That reason is inferred
//! from how NGX and WinVerifyTrust work; a DLSS game measured before and
//! after the step is still missing.

use crate::fsx::fs;
use std::ops::ControlFlow;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use x509_cert::Certificate;

use super::Engine;
use super::gptk_jobs::{
    KEPT_FOR_DLLS, NOT_TRUSTED, free_space, outcome_of, space_blockers, untouched,
};
use crate::bottle::{self, Backend, Bottle, Switch, SwitchStep};
use crate::certstore::RootTrust;
use crate::crossover::{self, CrossOverInstall, not_writable};
use crate::downloads::{Expected, Found, Kind, Shelf};
use crate::dxmt::install::{self as dxmt_install, DxmtSource, Place};
use crate::dxmt::{self, Archive, DxmtError, DxmtPayload, DxmtView};
use crate::error::{Blocker, Error, Result};
use crate::github::{DxmtBuild, GithubError};
use crate::gptk::mirror::{Copier, MIRRORED, Mirror, MirroredDll};
use crate::gptk::tree;
use crate::identity::{Card, GpuIdentity};
use crate::jobs::{
    self, CancelToken, DxmtBottleResult, DxmtJobReport, DxmtRunnerResult, JobSink, TargetOutcome,
};
use crate::net::{Download, DownloadProgress};
use crate::paths::Paths;
use crate::report::{FileReport, FileState};
use crate::runner::{Arch, RunnerKind};
use crate::signing::{self, SigningError};
use crate::yaagl::{self, YaaglInstall};

/// The folder under Cuvee's downloads where DXMT builds are prepared.
const WORK_DIR: &str = "dxmt";
/// What a commit build's Arm archive and its kept entry are named by.
const ARM64_HALF: &str = "arm64";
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
/// What a CrossOver running Arm bottles is told when Direct3D 12 is asked
/// of a build whose Arm half has none: DXMT's CI builds `d3d12.dll` for
/// x86_64 only, so its Arm bottles get DXMT without it.
const NO_D3D12_FOR_ARM: &str =
    "Direct3D 12 went in for Intel bottles only: this DXMT build has none for Arm bottles.";
/// What a CrossOver running Arm bottles is told when the build has no
/// arm64 half: its `aarch64-*` folders stay as they were.
const NO_ARM_FILES: &str =
    "This DXMT build has no Arm files, so Arm bottles keep the DXMT they had.";
/// Why a runner was left alone when a cancel came before its turn.
const CANCELLED_BEFORE: &str = "Cancelled before DXMT went in, so it was left as it was.";
/// Why a bottle was left alone when a cancel came before its turn.
const CANCELLED_BEFORE_BOTTLE: &str = "Cancelled before DXMT reached it, so it was left as it was.";
/// Why a D3DMetal bottle takes none of DXMT's DLLs.
/// Why an Arm bottle is left alone when the CrossOver whose DXMT it would
/// take has no build for Arm bottles.
const NO_ARM_DXMT: &str = "This is an Arm bottle, and this CrossOver's DXMT has no Arm files.";
/// What an Arm bottle is told when Cuvee's DXMT in its CrossOver is for
/// Intel bottles only: it keeps running CrossOver's own, a working setup
/// the job leaves as it is.
const ARM_KEEPS_CROSSOVER_S: &str = "This Arm bottle keeps CrossOver's own DXMT, since the DXMT build in this CrossOver has no Arm files.";
const D3DMETAL_BOTTLE: &str = "This bottle runs games with D3DMetal, which does not load DXMT's DLLs. Its NVAPI comes from GPTK.";
/// Why a bottle is left alone when no signing root is kept to trust.
const NO_ROOT: &str = "Cuvee's signing root could not be read, so it was left as it was.";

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
                let mut halves = vec!["x86_64", "x86"];
                if commit.arm64.is_some() {
                    halves.push(ARM64_HALF);
                }
                Work {
                    archives: halves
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
    /// Whether `build`'s archives are kept for reuse as the listing gives
    /// them, so an install of it downloads nothing. A look that changes
    /// nothing; the checksums are checked when the install reuses them.
    pub fn is_dxmt_kept(&self, build: &DxmtBuild) -> bool {
        let work = Work::of(&self.paths.downloads().join(WORK_DIR), build);
        kept_entry(build, &work).is_some_and(|(name, wanted)| {
            Shelf::new(&self.paths, Kind::Dxmt).holds(&name, Some(&wanted))
        })
    }

    /// Downloads `build` and installs it into each runner at `runners`: a
    /// CrossOver app (its `lib/dxmt`) or a Yaagl folder (its `dxmt`), with
    /// Direct3D 12 where `d3d12` and the runner takes it; then into each
    /// CrossOver bottle at `bottles`. With bottles alone, `build` and
    /// `d3d12` go unused: the bottles take Cuvee's DXMT from a CrossOver
    /// found. The rules are in this module's documentation.
    pub fn install_dxmt(
        &self,
        build: Option<&DxmtBuild>,
        runners: &[(PathBuf, Card)],
        bottles: &[PathBuf],
        d3d12: bool,
        sink: &dyn JobSink,
        cancel: &CancelToken,
    ) -> Result<DxmtJobReport> {
        if runners.is_empty() && bottles.is_empty() {
            return Err(Error::NothingNamed);
        }
        let named = self.dxmt_runners(runners.iter().map(|(path, _)| path))?;
        let cards: Vec<Card> = runners.iter().map(|(_, card)| *card).collect();
        let bottles = self.dxmt_bottles(bottles)?;
        let build = match build {
            Some(build) => Some(build),
            None if named.is_empty() => None,
            None => return Err(DxmtError::NoBuild.into()),
        };
        // Bottles alone sign nothing.
        if !named.is_empty() && self.key_store.is_none() {
            return Err(Error::Signing(SigningError::KeyStore(
                "no key store was given".into(),
            )));
        }
        self.dxmt_blockers(&named, &bottles, true)?;
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let Some(build) = build.filter(|_| !named.is_empty()) else {
            let root = signing::kept_root(&self.paths.signing());
            let source = self.found_source(root.as_ref());
            let bottles = self.install_bottles(&bottles, source, root.as_ref(), sink, cancel);
            return finished(Vec::new(), bottles, false, cancel);
        };
        let payload = self.prepare_dxmt(build, sink, cancel)?;
        let install = Install {
            payload: &payload,
            cards: &cards,
            d3d12,
        };
        let report = self.install_payload(&named, &bottles, &install, sink, cancel);
        // The prepared build has served; a later install downloads again.
        if let Err(error) = remove(payload.root()) {
            sink.log(&error.to_string());
        }
        report
    }

    /// Puts back each runner's own DXMT, kept for its build when Cuvee
    /// first replaced it, and what each bottle had before DXMT's copies.
    pub fn restore_dxmt(
        &self,
        runners: &[PathBuf],
        bottles: &[PathBuf],
        sink: &dyn JobSink,
    ) -> Result<DxmtJobReport> {
        // Bottles alone may be restored: their CrossOver may be gone.
        if runners.is_empty() && bottles.is_empty() {
            return Err(Error::NothingNamed);
        }
        let named = self.dxmt_runners(runners)?;
        let bottles = self.dxmt_bottles(bottles)?;
        self.dxmt_blockers(&named, &bottles, false)?;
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
        let bottles = bottles
            .iter()
            .map(|bottle| {
                let step = format!(
                    "Putting back what {} had before DXMT",
                    jobs::the_bottle(&bottle.name)
                );
                self.dxmt_bottle_step(
                    bottle,
                    &step,
                    Ok(()),
                    root.as_ref(),
                    sink,
                    |(), trust, switches, mirror| {
                        // The DLLs go first, the root they need last, and
                        // only once none is Cuvee's copy; the report still
                        // lists the root first.
                        let mut files: Vec<FileReport> = MIRRORED
                            .iter()
                            .map(|dll| mirror.restore(dll, Copier::Dxmt))
                            .collect();
                        let needed = files.iter().any(|f| f.after == FileState::Patched);
                        let trusted = match (&root, needed) {
                            (Some(root), false) => trust.unset(root),
                            (None, false) => trust.unset_without_root(),
                            (Some(root), true) => untouched(trust.status(root), KEPT_FOR_DLLS),
                            (None, true) => untouched(trust.status_without_root(), KEPT_FOR_DLLS),
                        };
                        let switches = switches.iter().map(|s| s.unset(SwitchStep::Dxmt));
                        files.splice(0..0, std::iter::once(trusted).chain(switches));
                        files
                    },
                )
            })
            .collect();
        Ok(DxmtJobReport {
            runners: results,
            bottles,
        })
    }

    /// What the DXMT folder of the runner at `runner` holds, read from disk.
    pub fn dxmt_view(&self, runner: &Path) -> Result<DxmtView> {
        let (_, place) = self.dxmt_runner(runner)?;
        let root = signing::kept_root(&self.paths.signing());
        Ok(dxmt_install::view(&place, root.as_ref()))
    }

    /// Installs a prepared build into each runner of `named`, then into
    /// each of `bottles`.
    fn install_payload(
        &self,
        named: &[(Runner, Place)],
        bottles: &[Bottle],
        install: &Install,
        sink: &dyn JobSink,
        cancel: &CancelToken,
    ) -> Result<DxmtJobReport> {
        let Install {
            payload,
            cards,
            d3d12,
        } = *install;
        if d3d12 && !payload.has_d3d12() {
            return Err(DxmtError::NoD3d12 {
                build: payload.build().to_owned(),
            }
            .into());
        }
        let root = signing::kept_root(&self.paths.signing());
        let mut changed = false;
        let mut results = Vec::new();
        for ((runner, place), card) in named.iter().zip(cards) {
            let mut notes = Vec::new();
            if d3d12 && place.kind == RunnerKind::Yaagl {
                sink.log(&format!("{}: {YAAGL_NO_D3D12}", place.name));
                notes.push(YAAGL_NO_D3D12.to_owned());
            }
            if place.arm64 && !payload.has_arm64() {
                sink.log(&format!("{}: {NO_ARM_FILES}", place.name));
                notes.push(NO_ARM_FILES.to_owned());
            }
            if d3d12
                && dxmt_install::takes_arm64(place, payload)
                && !payload.has_d3d12_for(Arch::Arm)
            {
                sink.log(&format!("{}: {NO_D3D12_FOR_ARM}", place.name));
                notes.push(NO_D3D12_FOR_ARM.to_owned());
            }
            let outcome = if cancel.is_cancelled() {
                sink.log(&format!("{}: {CANCELLED_BEFORE}", place.name));
                TargetOutcome::Cancelled {
                    reason: CANCELLED_BEFORE.into(),
                }
            } else {
                sink.step(&format!(
                    "Installing DXMT {} into {}",
                    payload.build(),
                    place.name
                ));
                let log = |line: &str| sink.log(&format!("{}: {line}", place.name));
                let done = dxmt_install::install(place, payload, *card, d3d12, root.as_ref(), &log);
                // The NVAPI of each processor's bottles that went in.
                let untold = Arch::ALL
                    .into_iter()
                    .filter(|&arch| {
                        arch == Arch::Intel || dxmt_install::takes_arm64(place, payload)
                    })
                    .find_map(|arch| Some((arch, payload.nvapi_why(arch, place.kind, *card)?)));
                match (outcome_of(done, &place.name, sink), untold) {
                    (TargetOutcome::Done, Some((arch, why))) => {
                        let reason = nvapi_untold(arch, place.kind.identity(*card));
                        log(&format!("{reason} Cuvee cannot patch it: {why}."));
                        TargetOutcome::PartlyDone { reason }
                    }
                    (outcome, _) => outcome,
                }
            };
            changed |= matches!(
                outcome,
                TargetOutcome::Done | TargetOutcome::PartlyDone { .. }
            );
            results.push(self.dxmt_result(runner, place, outcome, notes, root.as_ref(), sink));
        }
        // Read again from disk: a CrossOver left with Cuvee's DXMT of an
        // earlier run serves as well as one that took it now.
        let source = named
            .iter()
            .zip(&results)
            .find(|((runner, _), result)| {
                matches!(runner, Runner::CrossOver(_))
                    && matches!(result.view.source, DxmtSource::Cuvee { .. })
            })
            .map(|((_, place), _)| (place.clone(), Vec::new()))
            .ok_or_else(|| no_source(named));
        let bottles_done = self.install_bottles(bottles, source, root.as_ref(), sink, cancel);
        finished(results, bottles_done, changed, cancel)
    }

    /// The first CrossOver found that holds Cuvee's DXMT, for bottles named
    /// without a runner, with a note when others found hold other builds.
    fn found_source(&self, root: Option<&Certificate>) -> Source {
        let found: Vec<(Place, String)> = crossover::find(&self.paths)
            .iter()
            .filter_map(|install| {
                let place = Place::crossover(&self.paths, install)?;
                match dxmt_install::view(&place, root).source {
                    DxmtSource::Cuvee { build } => Some((place, build)),
                    _ => None,
                }
            })
            .collect();
        let Some(((place, build), rest)) = found.split_first() else {
            return Err(no_source(&[]));
        };
        let others: Vec<String> = rest
            .iter()
            .filter(|(_, other)| other != build)
            .map(|(other, other_build)| format!("{} holds DXMT {other_build}", other.name))
            .collect();
        let notes = if others.is_empty() {
            Vec::new()
        } else {
            vec![format!(
                "Took DXMT {build} from {}; {}.",
                place.name,
                others.join("; ")
            )]
        };
        Ok((place.clone(), notes))
    }

    /// Puts the DXMT of `source` into each of `bottles`, or says why not.
    fn install_bottles(
        &self,
        bottles: &[Bottle],
        source: Source,
        root: Option<&Certificate>,
        sink: &dyn JobSink,
        cancel: &CancelToken,
    ) -> Vec<DxmtBottleResult> {
        bottles
            .iter()
            .map(|bottle| {
                let gate = if cancel.is_cancelled() {
                    Err(TargetOutcome::Cancelled {
                        reason: CANCELLED_BEFORE_BOTTLE.into(),
                    })
                } else if let Err(reason) = uses_dxmt(bottle) {
                    Err(TargetOutcome::refused(reason))
                } else {
                    match (&source, root) {
                        (Err(reason), _) => Err(TargetOutcome::refused(reason.clone())),
                        (Ok(_), None) => Err(TargetOutcome::refused(NO_ROOT)),
                        (Ok((place, _)), Some(_))
                            if place.dll_for(bottle.arch, MIRRORED[0]).is_none() =>
                        {
                            Err(TargetOutcome::refused(NO_ARM_DXMT))
                        }
                        (Ok((place, _)), Some(_))
                            if bottle.arch == Arch::Arm
                                && dxmt_install::arm64_left_as_shipped(place) =>
                        {
                            Err(TargetOutcome::Unchanged)
                        }
                        (Ok(source), Some(root)) => Ok((source, root)),
                    }
                };
                let notes = match &gate {
                    Ok(((_, notes), _)) => notes.clone(),
                    Err(TargetOutcome::Unchanged) => {
                        sink.log(&format!(
                            "{}{ARM_KEEPS_CROSSOVER_S}",
                            jobs::bottle_prefix(&bottle.name)
                        ));
                        vec![ARM_KEEPS_CROSSOVER_S.to_owned()]
                    }
                    Err(_) => Vec::new(),
                };
                let step = format!("Putting DXMT into {}", jobs::the_bottle(&bottle.name));
                let result = self.dxmt_bottle_step(
                    bottle,
                    &step,
                    gate,
                    root,
                    sink,
                    |((source, _), root), trust, _, mirror| {
                        let trusted = trust.set(root);
                        let trusts = matches!(
                            trusted.after,
                            FileState::Patched | FileState::OwnValues { .. }
                        );
                        let mut files = vec![trusted];
                        files.extend(self.dlss_on(&bottle.dir, SwitchStep::Dxmt));
                        for dll in MIRRORED {
                            // The gate made sure the folder has a build
                            // for the bottle's processor.
                            let from = source.dll_for(bottle.arch, dll).unwrap_or_default();
                            files.push(if trusts {
                                mirror.mirror(dll, &from, root, Copier::Dxmt)
                            } else {
                                untouched(mirror.status(dll), NOT_TRUSTED)
                            });
                        }
                        files
                    },
                );
                DxmtBottleResult { notes, ..result }
            })
            .collect()
    }

    /// The runners at `runners`, each with its DXMT folder.
    fn dxmt_runners<'a>(
        &self,
        runners: impl IntoIterator<Item = &'a PathBuf>,
    ) -> Result<Vec<(Runner, Place)>> {
        runners
            .into_iter()
            .map(|path| self.dxmt_runner(path))
            .collect()
    }

    /// The CrossOver bottles at `bottles`.
    fn dxmt_bottles(&self, bottles: &[PathBuf]) -> Result<Vec<Bottle>> {
        self.admit(bottles.iter().map(PathBuf::as_path))?;
        let family = RunnerKind::CrossOver.identities();
        bottles
            .iter()
            .map(|dir| bottle::inspect(dir, family))
            .collect()
    }

    /// The trusted root, DLSS's switches and the mirrored DLLs of the
    /// bottle at `dir`.
    fn dxmt_bottle(&self, dir: &Path) -> (RootTrust, [Switch; 2], Mirror) {
        let (trust, mirror) = self.bottle_mirror(dir);
        (trust, self.dlss_switches(dir), mirror)
    }

    /// The bottle at `dir` as the bottle steps left it: whether it trusts
    /// Cuvee's root (the one kept, if any), each mirrored DLL with whose
    /// copy it is, and whether Cuvee added DXMT_ENABLE_NVEXT.
    pub(crate) fn bottle_status(&self, dir: &Path) -> (FileState, Vec<MirroredDll>, bool) {
        let (trust, _, mirror) = self.dxmt_bottle(dir);
        let trusted = match signing::kept_root(&self.paths.signing()) {
            Some(root) => trust.state(&root),
            None => trust.status_without_root().after,
        };
        let dlls = MIRRORED.map(|dll| mirror.view(dll)).to_vec();
        (trusted, dlls, self.nvidia_switch(dir).added())
    }

    /// One bottle's part of a job: `act` with what `gate` lets it have,
    /// else the bottle's state with the outcome the gate gives.
    fn dxmt_bottle_step<T>(
        &self,
        bottle: &Bottle,
        step: &str,
        gate: std::result::Result<T, TargetOutcome>,
        root: Option<&Certificate>,
        sink: &dyn JobSink,
        act: impl FnOnce(T, &RootTrust, &[Switch; 2], &Mirror) -> Vec<FileReport>,
    ) -> DxmtBottleResult {
        let (trust, switches, mirror) = self.dxmt_bottle(&bottle.dir);
        let (outcome, files) = match gate {
            Err(outcome) => {
                if let Some(reason) = outcome.reason() {
                    sink.log(&format!("{}{reason}", jobs::bottle_prefix(&bottle.name)));
                }
                let mut files = vec![match root {
                    Some(root) => trust.status(root),
                    None => trust.status_without_root(),
                }];
                files.extend(switches.iter().map(Switch::status));
                files.extend(MIRRORED.map(|dll| mirror.status(dll)));
                (outcome, files)
            }
            Ok(given) => {
                sink.step(step);
                let files = act(given, &trust, &switches, &mirror);
                super::log_files(sink, &jobs::bottle_prefix(&bottle.name), &files);
                (jobs::fold(&files), files)
            }
        };
        sink.target_finished(&bottle.dir, &outcome);
        DxmtBottleResult {
            path: bottle.dir.clone(),
            name: bottle.name.clone(),
            outcome,
            files,
            notes: Vec::new(),
        }
    }

    /// The runner at `path`: a Yaagl folder or a CrossOver app.
    fn dxmt_runner(&self, path: &Path) -> Result<(Runner, Place)> {
        self.admit([path])?;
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

    /// Every reason the job on `named` and `bottles` must not start now.
    fn dxmt_blockers(
        &self,
        named: &[(Runner, Place)],
        bottles: &[Bottle],
        installing: bool,
    ) -> Result<()> {
        let mut reasons: Vec<Blocker> = self.bottles_in_use(bottles);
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
        // Restore puts back what is there whatever the backend is now.
        let changing: Vec<&Bottle> = bottles
            .iter()
            .filter(|b| !installing || uses_dxmt(b).is_ok())
            .collect();
        if !changing.is_empty() {
            let crossovers: Vec<CrossOverInstall> = named
                .iter()
                .filter_map(|(runner, _)| match runner {
                    Runner::CrossOver(install) => Some(install.clone()),
                    Runner::Yaagl(_) => None,
                })
                .collect();
            reasons.extend(self.others_running(&crossovers));
        }
        for bottle in changing {
            let (trust, switches, mirror) = self.dxmt_bottle(&bottle.dir);
            let (mut existing, mut created) = mirror.written();
            existing.extend([trust.user_reg, trust.added_record.clone()]);
            created.push(trust.added_record);
            for switch in switches {
                existing.extend([switch.config(), switch.added_record.clone()]);
                created.push(switch.added_record);
            }
            reasons.extend(not_writable(&existing, &created));
        }
        let places: Vec<&Place> = named.iter().map(|(_, place)| place).collect();
        reasons.extend(space_blockers(
            &space_needs(&self.paths, &places, installing),
            free_space,
        ));
        if reasons.is_empty() {
            let dirs: Vec<PathBuf> = places.iter().map(|place| place.dir.clone()).collect();
            reasons = self.app_management(&dirs);
        }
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
        sink.step(signing::KEYCHAIN_STEP);
        let (chain, _) = signing::load_or_create(&self.paths.signing(), store)?;
        let shelf = Shelf::new(&self.paths, Kind::Dxmt);
        let entry = kept_entry(build, &work);
        let reused = entry
            .as_ref()
            .is_some_and(|(name, wanted)| reuse(&shelf, name, wanted, &work, sink));
        let result = self.prepare(build, &work, &chain, reused, sink, cancel);
        // Archives that made a build are kept for the next install; ones
        // that came from the shelf are there already.
        if let (Ok(_), false, Some((name, _))) = (&result, reused, &entry) {
            let files: Vec<(&Path, &str)> = work
                .archives
                .iter()
                .map(|(archive, _, _)| (archive.as_path(), file_name(archive)))
                .collect();
            if let Err(error) = shelf.keep(name, &files) {
                sink.log(&format!(
                    "DXMT {} could not be kept for reuse: {error}",
                    work.label
                ));
            }
        }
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

    /// Downloads `build`'s archives to where `work` unpacks them from.
    fn download_dxmt(
        &self,
        build: &DxmtBuild,
        work: &Work,
        sink: &dyn JobSink,
        cancel: &CancelToken,
    ) -> Result<()> {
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
                work.archives.get(2).map(|(arm64, _, _)| arm64.as_path()),
                &mut progress,
            ),
        }
        .map_err(|error: GithubError| DxmtError::from(error))?;
        if download == Download::Cancelled {
            return Err(Error::Cancelled);
        }
        Ok(())
    }

    fn prepare(
        &self,
        build: &DxmtBuild,
        work: &Work,
        chain: &signing::SigningIdentity,
        reused: bool,
        sink: &dyn JobSink,
        cancel: &CancelToken,
    ) -> Result<DxmtPayload> {
        if !reused {
            self.download_dxmt(build, work, sink, cancel)?;
        }
        sink.step(&format!("Checking DXMT {}", work.label));
        fs::create_dir_with(&work.unpacked, |b| b.mode(PRIVATE))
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
        dxmt::sign(&payload, chain, self.signer.as_ref())?;
        Ok(payload)
    }
}

/// The CrossOver DXMT folder bottles take their DLLs from, with notes on
/// the choice; or why there is none.
type Source = std::result::Result<(Place, Vec<String>), String>;

/// The report of an install, or [`Error::Cancelled`] when a cancel left
/// every runner and bottle as it was.
fn finished(
    runners: Vec<DxmtRunnerResult>,
    bottles: Vec<DxmtBottleResult>,
    runners_changed: bool,
    cancel: &CancelToken,
) -> Result<DxmtJobReport> {
    let changed = runners_changed
        || bottles.iter().any(|b| {
            matches!(
                b.outcome,
                TargetOutcome::Done | TargetOutcome::PartlyDone { .. }
            )
        });
    if !changed && cancel.is_cancelled() {
        return Err(Error::Cancelled);
    }
    Ok(DxmtJobReport { runners, bottles })
}

/// Why a runner whose DXMT went in does not tell games the card of
/// `identity`: the build's NVAPI is as DXMT ships it. The engine's reason
/// goes to the log only, as every unsupported part's does.
fn nvapi_untold(arch: Arch, identity: &GpuIdentity) -> String {
    let nvapi = match arch {
        Arch::Intel => "its NVAPI",
        Arch::Arm => "its NVAPI for Arm bottles",
    };
    format!(
        "DXMT is in, but {nvapi} could not be made to tell games {}, so it is as DXMT ships it.",
        identity.nvapi_name
    )
}

/// Why `bottle` takes no DXMT, if it does not run games with it.
fn uses_dxmt(bottle: &Bottle) -> std::result::Result<(), String> {
    match &bottle.backend {
        Backend::Dxmt => Ok(()),
        Backend::D3DMetal => Err(D3DMETAL_BOTTLE.to_owned()),
        Backend::Other(name) => Err(format!(
            "This bottle does not use DXMT (CX_GRAPHICS_BACKEND is {name})."
        )),
        Backend::Unset => {
            Err("This bottle does not use DXMT (CX_GRAPHICS_BACKEND is not set).".to_owned())
        }
    }
}

/// Why a bottle is left alone when no CrossOver of the job ended with
/// Cuvee's DXMT.
/// What a DXMT install puts into its runners: the prepared build, the card
/// each runner of the job reports, in the job's order, and whether
/// Direct3D 12 goes in.
#[derive(Clone, Copy)]
struct Install<'a> {
    payload: &'a DxmtPayload,
    cards: &'a [Card],
    d3d12: bool,
}

fn no_source(named: &[(Runner, Place)]) -> String {
    let crossovers: Vec<&str> = named
        .iter()
        .filter(|(runner, _)| matches!(runner, Runner::CrossOver(_)))
        .map(|(_, place)| place.name.as_str())
        .collect();
    if crossovers.is_empty() {
        "Install DXMT into a CrossOver first.".to_owned()
    } else {
        format!("Install DXMT into {} first.", crossovers.join(" or "))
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
/// Characters of a checksum that name a kept build: enough to tell two
/// uploads of the same build apart, short enough to read.
const KEPT_CHECKSUM: usize = 12;

/// The name `build` is kept under, its tag or short commit id and the
/// start of its first archive's checksum, and what each archive must be,
/// as the listing gives them; `None` for a build listed without checksums,
/// which is not downloaded either. A commit build with its Arm archive is
/// kept under a name of its own, so one kept before the mirror held that
/// archive is never taken for it.
fn kept_entry(build: &DxmtBuild, work: &Work) -> Option<(String, Vec<Expected>)> {
    let names = work
        .archives
        .iter()
        .map(|(archive, _, _)| file_name(archive));
    let listed: Vec<(u64, &str)> = match build {
        DxmtBuild::Release(release) => vec![(release.asset.size, release.asset.sha256.as_deref()?)],
        DxmtBuild::Commit(commit) => [
            Some(&commit.x86_64),
            Some(&commit.x86),
            commit.arm64.as_ref(),
        ]
        .into_iter()
        .flatten()
        .map(|artifact| (artifact.size, artifact.sha256.as_str()))
        .collect(),
    };
    let wanted: Vec<Expected> = names
        .zip(&listed)
        .map(|(name, (size, sha256))| Expected {
            name: name.to_owned(),
            size: *size,
            sha256: (*sha256).to_owned(),
        })
        .collect();
    let checksum: String = listed[0].1.chars().take(KEPT_CHECKSUM).collect();
    let arm64 = match build {
        DxmtBuild::Commit(commit) if commit.arm64.is_some() => format!("-{ARM64_HALF}"),
        _ => String::new(),
    };
    let name = format!("{}-{}{arm64}", work.label, checksum);
    name.chars()
        .all(|c| c.is_ascii_alphanumeric() || "-._".contains(c))
        .then_some((name, wanted))
}

/// Puts the kept archives of the entry `name` where `work` unpacks them
/// from, when they pass their check; says whether they did. One that fails
/// is removed and the build is downloaded again, saying why.
fn reuse(shelf: &Shelf, name: &str, wanted: &[Expected], work: &Work, sink: &dyn JobSink) -> bool {
    let entry = match shelf.find(name, Some(wanted)) {
        Found::Missing => return false,
        Found::Refused(why) => {
            sink.log(&format!(
                "DXMT {} kept in Downloads was not reused: {why}. It is downloaded again.",
                work.label
            ));
            return false;
        }
        Found::Ready(entry) => entry,
    };
    let placed = work.archives.iter().try_for_each(|(archive, _, _)| {
        let kept = entry.join(file_name(archive));
        fs::hard_link(&kept, archive).or_else(|_| fs::copy(&kept, archive).map(|_| ()))
    });
    if let Err(error) = placed {
        for (archive, _, _) in &work.archives {
            let _ = fs::remove_file(archive);
        }
        sink.log(&format!(
            "DXMT {} kept in Downloads could not be used: {error}. It is downloaded again.",
            work.label
        ));
        return false;
    }
    sink.log(&format!("Reusing DXMT {} kept in Downloads", work.label));
    true
}

/// The last part of `path`, which `Work` always gives one.
fn file_name(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
}

fn remove(path: &Path) -> Result<()> {
    let gone = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    };
    gone.map_err(|error| Error::from(crate::dxmt::io_error(path, error)))
}

#[cfg(any(test, feature = "test-support"))]
impl Engine {
    /// Puts `archives`, `build`'s in the order its listing names them, in
    /// Downloads as an install that downloaded them keeps them, so
    /// installing `build` downloads nothing. For the sample disks, which
    /// are built offline.
    pub(crate) fn keep_dxmt(&self, build: &DxmtBuild, archives: &[Vec<u8>]) -> Result<()> {
        let work = Work::of(&self.paths.downloads().join(WORK_DIR), build);
        let (name, _) = kept_entry(build, &work).ok_or_else(|| {
            Error::from(crate::dxmt::io_error(
                &work.build,
                std::io::Error::other("the build names no checksum to keep it under"),
            ))
        })?;
        let mut files = Vec::new();
        for ((archive, _, _), bytes) in work.archives.iter().zip(archives) {
            if let Some(dir) = archive.parent() {
                fs::create_dir_all(dir).map_err(crate::error::io_at(dir))?;
            }
            crate::fsx::write_atomically(archive, bytes, None)?;
            files.push((archive.as_path(), file_name(archive)));
        }
        Shelf::new(&self.paths, Kind::Dxmt).keep(&name, &files)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;

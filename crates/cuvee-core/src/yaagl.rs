//! Yaagl installs: finding them, and giving their Wine and DXMT one NVIDIA
//! identity.
//!
//! Three parts carry it: Wine's own libraries (winemac.so, win32u.so),
//! DXGI's options in the launcher's dxmt.conf, and DXMT's NVIDIA mode in the
//! prefix's environment, without which DXMT's NVAPI reports no GPU. The
//! launcher's environment is fixed in its code, so these are the places
//! left that it reads.

pub(crate) mod launcher;
pub(crate) mod settings;

use crate::fsx::fs;
use std::path::{Path, PathBuf};

use crate::bottle::Backend;
use crate::crossover::{self, ProcessProbe, not_writable};
use crate::error::{Blocker, Result};
use crate::identity::GpuIdentity;
use crate::patch::{self, Files, Signer, Target};
use crate::paths::Paths;
use crate::report::{FileReport, FileState, Outcome, Report};
use crate::runner::RunnerKind;
use crate::sites;
use settings::{DXMT_CONF, DxmtConf, NvidiaMode};

/// Yaagl's data folders under Application Support start with this, one per
/// game edition ("Yaagl OS", "Yaagl ZZZ OS", ...).
const FOLDER_PREFIX: &str = "Yaagl";
/// Settings Yaagl's launcher stores as one plain-text file each.
const WINE_TAG_FILE: &str = ".storage/wine_tag.neustorage";
const DXMT_VERSION_FILE: &str = ".storage/installed_dxmt_version.neustorage";
/// Wine's x86_64 Unix-side libraries, relative to Yaagl's wine folder.
const WINE_UNIX: &str = "lib/wine/x86_64-unix";
const PREFIX: &str = "wineprefix";
/// Wine's per-user registry in the prefix, holding HKCU\Environment.
const USER_REG: &str = "user.reg";
/// Noted in the keep folder while dxmt.conf exists only because the engine
/// created it.
const CREATED_MARKER: &str = "dxmt.conf.created";
/// Records in the keep folder of what the engine added to dxmt.conf and to
/// user.reg, so a restore takes out only that.
const CONF_ADDED_RECORD: &str = "dxmt.conf.added";
const NVIDIA_MODE_ADDED_MARKER: &str = "user.reg.added";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YaaglInstall {
    pub dir: PathBuf,
    pub wine_dir: PathBuf,
    /// The launcher's name for its Wine build, such as
    /// `11.8-dxmt-signed-experimental`.
    pub wine_tag: Option<String>,
    pub wine_unix_dir: Option<PathBuf>,
    pub prefix: Option<PathBuf>,
    pub dxmt_dir: Option<PathBuf>,
    /// Commit of the DXMT build the launcher installed.
    pub dxmt_version: Option<String>,
}

pub(crate) fn find(application_support: &Path) -> Vec<YaaglInstall> {
    let Ok(entries) = fs::read_dir(application_support) else {
        return Vec::new();
    };
    let mut found: Vec<YaaglInstall> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(FOLDER_PREFIX))
        })
        .filter_map(|dir| inspect(&dir))
        .collect();
    found.sort_by(|a, b| a.dir.cmp(&b.dir));
    found
}

pub(crate) fn inspect(dir: &Path) -> Option<YaaglInstall> {
    let wine_dir = dir.join("wine");
    if !wine_dir.is_dir() {
        return None;
    }
    let existing = |p: PathBuf| p.is_dir().then_some(p);
    Some(YaaglInstall {
        wine_tag: read_setting(&dir.join(WINE_TAG_FILE)),
        wine_unix_dir: existing(wine_dir.join("lib/wine/x86_64-unix")),
        prefix: existing(dir.join("wineprefix")),
        dxmt_dir: existing(dir.join("dxmt")),
        dxmt_version: read_setting(&dir.join(DXMT_VERSION_FILE)),
        dir: dir.to_path_buf(),
        wine_dir,
    })
}

fn read_setting(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

impl YaaglInstall {
    /// The data folder's name, which the launcher app shares.
    pub(crate) fn name(&self) -> String {
        self.dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    fn wine_unix(&self) -> PathBuf {
        self.wine_unix_dir
            .clone()
            .unwrap_or_else(|| self.wine_dir.join(WINE_UNIX))
    }

    /// winemac.so and win32u.so. Originals are kept per Yaagl folder and Wine
    /// build tag, mirroring their path in the folder.
    pub(crate) fn wine_targets(
        &self,
        paths: &Paths,
        identity: &GpuIdentity,
    ) -> Result<Vec<Target>> {
        let originals = paths.originals(&self.name(), self.wine_tag.as_deref().unwrap_or_default());
        let mut targets = Vec::new();
        for (name, sites) in [
            (
                "winemac.so",
                sites::yaagl_winemac(identity, &RunnerKind::Yaagl.earlier(identity))?,
            ),
            (
                "win32u.so",
                sites::win32u(identity, &RunnerKind::Yaagl.earlier(identity))?,
            ),
        ] {
            let binary = self.wine_unix().join(name);
            let relative = binary
                .strip_prefix(&self.dir)
                .unwrap_or(&binary)
                .to_path_buf();
            targets.push(Target {
                label: name.into(),
                installed: Files {
                    binary: binary.clone(),
                    companions: vec![],
                },
                sign_path: binary,
                layouts: vec![sites],
                keep: Files {
                    binary: originals.join(relative),
                    companions: vec![],
                },
                legacy: vec![],
            });
        }
        Ok(targets)
    }

    /// Where the engine notes what it changed in this folder's settings.
    fn settings_notes(&self, paths: &Paths) -> PathBuf {
        paths.keep_root.join("Settings").join(self.name())
    }

    pub(crate) fn dxmt_conf(&self, paths: &Paths) -> DxmtConf {
        let notes = self.settings_notes(paths);
        DxmtConf {
            path: self.dir.join(DXMT_CONF),
            created_marker: notes.join(CREATED_MARKER),
            added_record: notes.join(CONF_ADDED_RECORD),
        }
    }

    pub(crate) fn nvidia_mode(&self, paths: &Paths) -> NvidiaMode {
        let prefix = self.prefix.clone().unwrap_or_else(|| self.dir.join(PREFIX));
        NvidiaMode {
            user_reg: prefix.join(USER_REG),
            added_marker: self.settings_notes(paths).join(NVIDIA_MODE_ADDED_MARKER),
        }
    }

    /// Where this folder's launcher app may be: named like the folder, in
    /// each applications folder.
    fn launchers(&self, paths: &Paths) -> Vec<PathBuf> {
        paths
            .applications
            .iter()
            .map(|dir| dir.join(format!("{}.app", self.name())))
            .collect()
    }

    /// The backend the launcher runs games with, from its entry for this
    /// folder's Wine build; `None` when that cannot be read unambiguously.
    pub(crate) fn render_backend(&self, paths: &Paths) -> Option<Backend> {
        launcher::render_backend(&self.launchers(paths), self.wine_tag.as_deref()?)
    }

    /// A blocker when the launcher app or anything under this folder runs,
    /// such as its Wine, or when that cannot be told.
    pub(crate) fn running(&self, paths: &Paths, processes: &dyn ProcessProbe) -> Vec<Blocker> {
        let mut blockers = self.launched(paths, processes);
        crossover::extend_new(&mut blockers, crossover::wine_in(processes, &self.dir));
        blockers
    }

    /// Those of `executables` that are this folder's own programs: its
    /// Wine's, such as its wineserver, and its launcher's.
    pub(crate) fn own(&self, paths: &Paths, executables: &[PathBuf]) -> Vec<PathBuf> {
        let launchers = self.launchers(paths);
        executables
            .iter()
            .filter(|exe| {
                exe.starts_with(&self.dir) || launchers.iter().any(|app| exe.starts_with(app))
            })
            .cloned()
            .collect()
    }

    /// Blockers for the folder's Wine or launcher running, as macOS lists
    /// their executables.
    fn launched(&self, paths: &Paths, processes: &dyn ProcessProbe) -> Vec<Blocker> {
        match processes.executables() {
            Ok(running) if !self.own(paths, &running).is_empty() => {
                vec![Blocker::Running {
                    app: self.dir.clone(),
                }]
            }
            Ok(_) => Vec::new(),
            Err(why) => vec![Blocker::CannotCheckRunning {
                app: self.dir.clone(),
                why,
            }],
        }
    }

    /// Reasons changing this install must not start now. user.reg is read
    /// by the wineserver when it starts and written back when it stops, so
    /// nothing of Yaagl may run while it is edited.
    pub(crate) fn blockers(
        &self,
        paths: &Paths,
        processes: &dyn ProcessProbe,
        targets: &[Target],
    ) -> Vec<Blocker> {
        let mut blockers = self.running(paths, processes);
        let conf = self.dxmt_conf(paths);
        let mut existing: Vec<PathBuf> =
            targets.iter().map(|t| t.installed.binary.clone()).collect();
        let mode = self.nvidia_mode(paths);
        existing.push(mode.user_reg);
        let mut created: Vec<PathBuf> = targets.iter().map(|t| t.keep.binary.clone()).collect();
        created.extend([conf.created_marker, conf.added_record, mode.added_marker]);
        if conf.path.exists() {
            existing.push(conf.path);
        } else {
            created.push(conf.path);
        }
        blockers.extend(not_writable(&existing, &created));
        blockers
    }
}

pub(crate) fn status(
    install: &YaaglInstall,
    paths: &Paths,
    identity: &GpuIdentity,
    signer: &dyn Signer,
) -> Result<Report> {
    let mut files: Vec<FileReport> = install
        .wine_targets(paths, identity)?
        .iter()
        .map(|t| patch::status(t, signer))
        .collect();
    files.push(install.dxmt_conf(paths).status(identity));
    files.push(install.nvidia_mode(paths).status());
    Ok(Report::new(files))
}

/// Why a part stops the whole identity from being applied: Wine saying
/// NVIDIA while DXGI says Apple, or the reverse, is the disagreement this
/// exists to remove.
fn stopper(file: &FileReport) -> Option<String> {
    match &file.before {
        FileState::Unrecognised { reason, .. } => Some(format!("{}: {reason}", file.label)),
        FileState::Missing => Some(format!(
            "{} was not found at {}",
            file.label,
            file.path.display()
        )),
        _ => None,
    }
}

fn refuse_all(files: Vec<FileReport>, why: &str) -> Report {
    Report::new(
        files
            .into_iter()
            .map(|f| FileReport {
                after: f.before.clone(),
                outcome: Outcome::Refused {
                    reason: format!("Nothing was changed, because {why}."),
                },
                note: None,
                ..f
            })
            .collect(),
    )
}

pub(crate) fn apply(
    install: &YaaglInstall,
    paths: &Paths,
    identity: &GpuIdentity,
    signer: &dyn Signer,
) -> Result<Report> {
    let before = status(install, paths, identity, signer)?;
    if let Some(why) = before.files.iter().find_map(stopper) {
        return Ok(refuse_all(before.files, &why));
    }
    let mut files: Vec<FileReport> = install
        .wine_targets(paths, identity)?
        .iter()
        .map(|t| patch::apply(t, signer))
        .collect();
    let wine_failed = files
        .iter()
        .find(|f| matches!(f.outcome, Outcome::Failed { .. } | Outcome::Refused { .. }))
        .map(|f| format!("{} was not patched", f.label));
    let conf = install.dxmt_conf(paths);
    let mode = install.nvidia_mode(paths);
    match wine_failed {
        Some(why) => {
            let settings = vec![conf.status(identity), mode.status()];
            files.extend(refuse_all(settings, &why).files);
        }
        None => {
            files.push(conf.set(identity));
            files.push(mode.set());
        }
    }
    Ok(Report::new(files))
}

pub(crate) fn restore(
    install: &YaaglInstall,
    paths: &Paths,
    identity: &GpuIdentity,
    signer: &dyn Signer,
) -> Result<Report> {
    let mut files: Vec<FileReport> = install
        .wine_targets(paths, identity)?
        .iter()
        .map(|t| patch::restore(t, signer))
        .collect();
    files.push(install.dxmt_conf(paths).unset(identity));
    files.push(install.nvidia_mode(paths).unset());
    Ok(Report::new(files))
}

#[cfg(test)]
mod tests;

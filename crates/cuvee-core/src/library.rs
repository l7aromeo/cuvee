//! Cuvee's library beside Wine's `ntdll.so`, and the settings file that
//! tells it what to do, which two switches share: filling in CPU features
//! (see `rosetta_cpu`) and keeping more compiled shaders (see
//! `shader_cache`).
//!
//! `ntdll.so` loads the library into every Wine process (see `ntdll`), and
//! the library reads its settings as it starts (see [`settings`]). Each
//! switch is on by its own line there, so either turns on and off with the
//! other as it is. Intel and Arm bottles each have a folder with all three.
//!
//! The rules, each tested in `library::tests` or by the switches' tests:
//!
//! 1. The settings go in first, then the library, then `ntdll.so` loads
//!    it. Coming out, `ntdll.so` goes first and the settings last. A step
//!    that fails puts the ones before it back.
//! 2. The load command, the library and the settings file stay as long as
//!    either switch uses them, and go with the last one.
//! 3. A file at the library's place is Cuvee's only when it is a dylib for
//!    the folder's processor, named as the load command names it. Anything
//!    else is never written over or removed.
//! 4. Cuvee's library with other code than this app's reads as written by
//!    an earlier version; turning either switch on writes this app's.
//! 5. The installed copy is signed ad hoc, so the runner never holds
//!    Cuvee's own certificate.

pub(crate) mod settings;

use std::path::{Path, PathBuf};

use crate::fsx::{self, fs};
use crate::macho::{self, HEADER_LEN, read_u32};
use crate::ntdll::{Change, Ntdll, Part, cpu_type, library_name};
use crate::patch::Signer;
use crate::report::{FileReport, FileState, Outcome};
use crate::runner::Arch;
use settings::{Settings, Written};

/// The Intel library's file name, beside `ntdll.so` and in the app.
pub(crate) const INTEL_FILE: &str = "cuvee.dylib";
/// The Arm library's file name beside `ntdll.so`: short, as its load
/// command must be (see `ntdll`).
pub(crate) const ARM_FILE: &str = "cv";
/// The settings file's name, beside the library.
const SETTINGS_FILE: &str = "cuvee.conf";
/// The identifier ad hoc signing gives the installed copy.
const IDENTIFIER: &str = "cuvee";
/// A Mach-O header's file type for a dynamic library (MH_DYLIB).
const MH_DYLIB: u32 = 6;
/// Offset of the file type in a Mach-O header.
const FILETYPE: usize = 12;
/// The load command that names a dylib itself (LC_ID_DYLIB).
const LC_ID_DYLIB: u32 = 0xD;

/// Why a file at the library's place is left alone, as a clause.
pub(crate) const NOT_OURS: &str = "a file Cuvee did not write is in its place";
/// Why a library there cannot be judged, as a clause.
const NOTHING_TO_COMPARE: &str =
    "Cuvee's own copy of the library is not in this app to compare it with";
/// Why a switch cannot go on in a copy of Cuvee without the library.
pub(crate) const NOT_IN_APP: &str =
    "Cuvee's library is not in this copy of the app, so nothing was changed.";

/// The library's file name in the folder of `arch`.
fn library_file(arch: Arch) -> &'static str {
    match arch {
        Arch::Intel => INTEL_FILE,
        Arch::Arm => ARM_FILE,
    }
}

/// One folder of Wine's Unix side: the files either switch writes there.
#[derive(Debug, Clone)]
pub(crate) struct Folder {
    pub ntdll: Ntdll,
    /// Where the library goes: beside `ntdll.so`.
    pub library: PathBuf,
    /// Where its settings go: beside the library.
    pub settings: PathBuf,
    /// The app's own copy of the library, when it has one.
    pub bundled: Option<PathBuf>,
}

/// What a folder holds, apart from any one switch.
#[derive(Debug, Clone)]
pub(crate) struct Seen {
    /// `ntdll.so` is there at all.
    pub wine: bool,
    /// `ntdll.so` loads the library.
    pub loads: bool,
    /// `ntdll.so` has a place rewritten for the CPU switch.
    pub cpu_sites: bool,
    pub library: FileState,
    pub settings: Written,
}

impl Seen {
    /// Whether the CPU switch has anything here of its own.
    pub(crate) fn cpu_claims(&self) -> bool {
        self.cpu_sites || self.settings.settings().cpu_features
    }

    /// Whether the shader switch has anything here: its own line, or the
    /// shared files when neither switch has a mark of its own. Every switch
    /// that loads the library leaves one, so what is left then came of the
    /// settings file going missing, and one switch must show it for it to
    /// be taken out.
    pub(crate) fn shader_claims(&self) -> bool {
        let left = self.loads
            || self.settings != Written::Absent
            || matches!(
                self.library,
                FileState::Patched | FileState::PatchedUnsigned | FileState::PatchedEarlierIdentity
            );
        self.settings.settings().shader_cache.is_some() || (left && !self.cpu_claims())
    }
}

/// What a change did to each of a folder's files.
#[derive(Debug, Clone)]
pub(crate) struct Done {
    pub ntdll: Outcome,
    pub ntdll_note: Option<String>,
    pub library: Outcome,
    pub settings: Outcome,
}

impl Done {
    /// Nothing was done.
    pub(crate) const NOTHING: Done = Done {
        ntdll: Outcome::Unchanged,
        ntdll_note: None,
        library: Outcome::Unchanged,
        settings: Outcome::Unchanged,
    };
}

/// Which of a folder's files stops a change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    Ntdll(String),
    Library(String),
    Settings(String),
}

impl Refusal {
    /// The refusal as what a change did: that file's outcome, the others
    /// left as they are.
    pub(crate) fn done(self) -> Done {
        let refused = |reason| Outcome::Refused { reason };
        match self {
            Refusal::Ntdll(reason) => Done {
                ntdll: refused(reason),
                ..Done::NOTHING
            },
            Refusal::Library(reason) => Done {
                library: refused(reason),
                ..Done::NOTHING
            },
            Refusal::Settings(reason) => Done {
                settings: refused(reason),
                ..Done::NOTHING
            },
        }
    }
}

impl Folder {
    /// The folder `ntdll` is in, whose library is installed from `bundled`.
    pub(crate) fn of(ntdll: Ntdll, bundled: Option<PathBuf>) -> Folder {
        Folder {
            library: ntdll.installed.with_file_name(library_file(ntdll.arch)),
            settings: ntdll.installed.with_file_name(SETTINGS_FILE),
            ntdll,
            bundled,
        }
    }

    pub(crate) fn arch(&self) -> Arch {
        self.ntdll.arch
    }

    /// Every file written and every kept original, for the checks that
    /// they may be.
    pub(crate) fn paths(&self) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let beside = [self.library.clone(), self.settings.clone()];
        (
            std::iter::once(self.ntdll.installed.clone())
                .chain(beside.clone())
                .collect(),
            std::iter::once(self.ntdll.keep.clone())
                .chain(beside)
                .collect(),
        )
    }

    /// What the folder holds now.
    pub(crate) fn seen(&self, signer: &dyn Signer) -> Seen {
        Seen {
            wine: self.ntdll.installed.exists(),
            loads: self.ntdll.loads_library(),
            cpu_sites: self.ntdll.rewrites_cpu_sites(),
            library: self.library_state(signer),
            settings: settings::read(&self.settings, self.arch()),
        }
    }

    /// The report of the three files for the switch that makes `part`:
    /// `before` and `after` each hold the state of `ntdll.so`, the library
    /// and the settings. An `ntdll.so` that cannot take the part says what
    /// was found there.
    pub(crate) fn reports(
        &self,
        part: Part,
        signer: &dyn Signer,
        before: [FileState; 3],
        after: [FileState; 3],
        done: Done,
    ) -> Vec<FileReport> {
        let note = done
            .ntdll_note
            .or_else(|| self.ntdll.status(part, signer).note);
        let files = [
            (&self.ntdll.installed, done.ntdll, note),
            (&self.library, done.library, None),
            (&self.settings, done.settings, None),
        ];
        self.labels()
            .into_iter()
            .zip(files)
            .zip(before.into_iter().zip(after))
            .map(
                |((label, (path, outcome, note)), (before, after))| FileReport {
                    label,
                    path: path.clone(),
                    before,
                    after,
                    outcome,
                    note,
                },
            )
            .collect()
    }

    /// What people are shown for `ntdll.so`, the library and the settings.
    pub(crate) fn labels(&self) -> [String; 3] {
        [
            self.ntdll.label.clone(),
            library_file(self.arch()).into(),
            match self.arch() {
                Arch::Intel => SETTINGS_FILE.into(),
                Arch::Arm => format!("{SETTINGS_FILE}{}", crate::crossover::ARM64_LABEL),
            },
        ]
    }

    /// Whether the app holds the folder's library.
    pub(crate) fn has_library(&self) -> bool {
        self.bundled().is_some()
    }

    /// The app's copy, read, when it is the folder's library.
    fn bundled(&self) -> Option<Vec<u8>> {
        let data = fs::read(self.bundled.as_ref()?).ok()?;
        is_library(&data, self.arch()).then_some(data)
    }

    /// What is at the library's place.
    fn library_state(&self, signer: &dyn Signer) -> FileState {
        if !self.library.exists() {
            return FileState::Original;
        }
        let data = match fs::read(&self.library) {
            Ok(data) => data,
            Err(e) => {
                return FileState::Unrecognised {
                    reason: format!("it could not be read: {e}"),
                };
            }
        };
        if !is_library(&data, self.arch()) {
            return FileState::Unrecognised {
                reason: NOT_OURS.into(),
            };
        }
        let Some(bundled) = self.bundled() else {
            return FileState::Unrecognised {
                reason: NOTHING_TO_COMPARE.into(),
            };
        };
        // Signing the installed copy may have added a signature command
        // the app's copy lacks, which the comparison sets aside.
        match macho::same_build_masked(&data, &bundled, &[], &[]) {
            Err(_) => FileState::PatchedEarlierIdentity,
            Ok(()) if signer.verify(&self.library).is_ok() => FileState::Patched,
            Ok(()) => FileState::PatchedUnsigned,
        }
    }

    /// Why the change of `part` by `changes` cannot be made; `on` says
    /// whether it needs the app's library.
    pub(crate) fn refusal(
        &self,
        changes: &[Change],
        on: bool,
        signer: &dyn Signer,
    ) -> Option<Refusal> {
        if let Some(reason) = self.ntdll.refusal(changes, signer) {
            return Some(Refusal::Ntdll(reason));
        }
        if let FileState::Unrecognised { reason } = self.library_state(signer) {
            return Some(Refusal::Library(format!(
                "{reason}, so nothing was changed."
            )));
        }
        if on && self.bundled().is_none() {
            return Some(Refusal::Library(NOT_IN_APP.into()));
        }
        if let Written::Unreadable(why) = settings::read(&self.settings, self.arch()) {
            return Some(Refusal::Settings(format!("{why}, so nothing was changed.")));
        }
        None
    }

    /// Has the library loaded with `settings`, and makes `changes` to
    /// `ntdll.so`, its load command among them, reported as `part`.
    /// [`Folder::refusal`] was asked first. A step that fails puts the ones
    /// before it back.
    pub(crate) fn turn_on(
        &self,
        part: Part,
        changes: &[Change],
        settings: &Settings,
        signer: &dyn Signer,
    ) -> Done {
        let before = [&self.settings, &self.library].map(|path| (path, fs::read(path).ok()));
        let wrote = match self.write_settings(settings) {
            failed @ Outcome::Failed { .. } => {
                return Done {
                    settings: failed,
                    ..Done::NOTHING
                };
            }
            wrote => wrote,
        };
        let library = if self.library_state(signer) == FileState::Patched {
            Outcome::Unchanged
        } else {
            self.install(signer)
        };
        if matches!(library, Outcome::Failed { .. } | Outcome::Refused { .. }) {
            return Done {
                library,
                settings: put_back(&before),
                ..Done::NOTHING
            };
        }
        let report = self.ntdll.set(part, changes, signer);
        if matches!(
            report.outcome,
            Outcome::Failed { .. } | Outcome::Refused { .. }
        ) {
            return Done {
                ntdll: report.outcome,
                ntdll_note: report.note,
                settings: put_back(&before),
                ..Done::NOTHING
            };
        }
        Done {
            ntdll: report.outcome,
            ntdll_note: report.note,
            library,
            settings: wrote,
        }
    }

    /// Makes `changes` to `ntdll.so`, reported as `part`, then leaves the
    /// library with `settings`, or with none takes both out.
    /// [`Folder::refusal`] was asked first. Where `ntdll.so` cannot be
    /// changed the rest stays too.
    pub(crate) fn turn_off(
        &self,
        part: Part,
        changes: &[Change],
        settings: Option<&Settings>,
        signer: &dyn Signer,
    ) -> Done {
        let report = self.ntdll.set(part, changes, signer);
        let ntdll = Done {
            ntdll: report.outcome,
            ntdll_note: report.note,
            ..Done::NOTHING
        };
        if matches!(
            ntdll.ntdll,
            Outcome::Failed { .. } | Outcome::Refused { .. }
        ) {
            return ntdll;
        }
        let Some(settings) = settings else {
            let library = removed(&self.library);
            // A library that stays keeps the settings it reads.
            let settings = if matches!(library, Outcome::Failed { .. }) {
                Outcome::Unchanged
            } else {
                removed(&self.settings)
            };
            return Done {
                library,
                settings,
                ..ntdll
            };
        };
        Done {
            settings: match self.write_settings(settings) {
                Outcome::Patched => Outcome::Removed,
                other => other,
            },
            ..ntdll
        }
    }

    /// Writes `settings`, unless they are there as Cuvee writes them.
    fn write_settings(&self, settings: &Settings) -> Outcome {
        let text = settings.text();
        if fs::read(&self.settings).is_ok_and(|now| now == text.as_bytes()) {
            return Outcome::Unchanged;
        }
        match fsx::write_atomically(&self.settings, text.as_bytes(), None) {
            Ok(()) => Outcome::Patched,
            Err(e) => Outcome::Failed {
                reason: format!("{e}; nothing was changed"),
            },
        }
    }

    /// Signs a copy of the app's library and puts it in place.
    fn install(&self, signer: &dyn Signer) -> Outcome {
        let Some(bundled) = self.bundled() else {
            return Outcome::Refused {
                reason: NOT_IN_APP.into(),
            };
        };
        let copy = fsx::temp_path(&self.library);
        let done = (|| -> Result<(), String> {
            let permissions = self
                .bundled
                .as_deref()
                .map(fs::metadata)
                .transpose()
                .map_err(|e| e.to_string())?
                .map(|m| m.permissions());
            fsx::write_new(&copy, &bundled, permissions).map_err(|e| e.to_string())?;
            signer.sign(&copy, Some(IDENTIFIER))?;
            signer.verify(&copy)?;
            fsx::rename(&copy, &self.library).map_err(|e| e.to_string())
        })();
        match done {
            Ok(()) => Outcome::Patched,
            Err(why) => {
                let _ = fs::remove_file(&copy);
                Outcome::Failed {
                    reason: format!("it could not be signed ({why}), so nothing was changed"),
                }
            }
        }
    }
}

/// Removes the file at `path`, when there is one.
fn removed(path: &Path) -> Outcome {
    if !path.exists() {
        return Outcome::Unchanged;
    }
    match fsx::remove_if_present(path) {
        Ok(()) => Outcome::Removed,
        Err(reason) => Outcome::Failed { reason },
    }
}

/// Puts each path's bytes back as they were, removing a file that was not
/// there; what comes of it.
fn put_back(before: &[(&PathBuf, Option<Vec<u8>>)]) -> Outcome {
    let failures: Vec<String> = before
        .iter()
        .filter_map(|(path, data)| match data {
            Some(data) => fsx::write_atomically(path, data, None)
                .err()
                .map(|e| e.to_string()),
            None => fsx::remove_if_present(path).err(),
        })
        .collect();
    if failures.is_empty() {
        Outcome::Unchanged
    } else {
        Outcome::Failed {
            reason: failures.join("; "),
        }
    }
}

/// Whether `data` is Cuvee's library for `arch`: a thin dylib for its
/// processor whose own name is the one the load command asks for.
fn is_library(data: &[u8], arch: Arch) -> bool {
    if macho::Image::parse(data).is_err()
        || read_u32(data, 4) != Some(cpu_type(arch))
        || read_u32(data, FILETYPE) != Some(MH_DYLIB)
    {
        return false;
    }
    let count = read_u32(data, 16).unwrap_or_default();
    let mut at = HEADER_LEN;
    for _ in 0..count {
        let (Some(cmd), Some(size)) = (read_u32(data, at), read_u32(data, at + 4)) else {
            return false;
        };
        if cmd == LC_ID_DYLIB {
            return dylib_name(data, at, size as usize) == Some(library_name(arch).as_bytes());
        }
        at += size as usize;
    }
    false
}

/// The name a dylib command at `at` of `size` bytes holds.
fn dylib_name(data: &[u8], at: usize, size: usize) -> Option<&[u8]> {
    let offset = read_u32(data, at + 8)? as usize;
    let name = data.get(at + offset..at + size)?;
    let len = name.iter().position(|&b| b == 0).unwrap_or(name.len());
    name.get(..len)
}

/// Made-up libraries, for tests and the sample disk.
#[cfg(any(test, feature = "test-support"))]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test support: a panic is the test's failure"
)]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "some parts serve only core's own tests")
)]
pub(crate) mod testing {
    use super::{FILETYPE, LC_ID_DYLIB, MH_DYLIB};
    use crate::macho::{
        HEADER_LEN, read_u32,
        testing::{for_cpu, image_of},
    };
    use crate::ntdll::{cpu_type, library_name};
    use crate::runner::Arch;

    /// `arch`'s library, holding `code`.
    pub(crate) fn library(arch: Arch, code: &[u8]) -> Vec<u8> {
        for_cpu(library_named(code, library_name(arch)), cpu_type(arch))
    }

    /// An x86_64 dylib named `name`, holding `code`.
    pub(crate) fn library_named(code: &[u8], name: &str) -> Vec<u8> {
        let mut data = image_of(&[("__TEXT", "__text", code)]);
        data[FILETYPE..FILETYPE + 4].copy_from_slice(&MH_DYLIB.to_le_bytes());
        let command = crate::ntdll::dylib_command(LC_ID_DYLIB, name);
        let count = read_u32(&data, 16).unwrap();
        let sizeofcmds = read_u32(&data, 20).unwrap();
        let end = HEADER_LEN + sizeofcmds as usize;
        data[end..end + command.len()].copy_from_slice(&command);
        data[16..20].copy_from_slice(&(count + 1).to_le_bytes());
        data[20..24].copy_from_slice(&(sizeofcmds + command.len() as u32).to_le_bytes());
        data
    }

    /// Writes an ntdll.so of `arch` that takes the library into the bundle
    /// at `app`, and the app's library for it under `dir`; returns the
    /// library.
    pub(crate) fn put_in(
        app: &std::path::Path,
        dir: &std::path::Path,
        arch: Arch,
    ) -> std::path::PathBuf {
        let unix = app
            .join(crate::crossover::SHARED_SUPPORT_DIR)
            .join("lib/wine")
            .join(match arch {
                Arch::Intel => "x86_64-unix",
                Arch::Arm => "aarch64-unix",
            });
        std::fs::create_dir_all(&unix).unwrap();
        std::fs::write(
            unix.join("ntdll.so"),
            crate::ntdll::testing::shipped_for(arch),
        )
        .unwrap();
        let bundled = dir.join(crate::engine::sample_library(arch));
        std::fs::create_dir_all(bundled.parent().unwrap()).unwrap();
        std::fs::write(&bundled, current(arch)).unwrap();
        bundled
    }

    /// This app's library for `arch`, as tests bundle it.
    pub(crate) fn current(arch: Arch) -> Vec<u8> {
        library(arch, &[0x55, 0x48, 0x89, 0xe5, 0x5d, 0xc3])
    }

    /// A library an earlier version of Cuvee installed: other code.
    pub(crate) fn earlier(arch: Arch) -> Vec<u8> {
        library(arch, &[0x31, 0xc0, 0xc3])
    }
}

#[cfg(test)]
pub(crate) mod harness;
#[cfg(test)]
mod tests;

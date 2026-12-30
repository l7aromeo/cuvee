//! Cuvee's library beside Wine's `ntdll.so`, and the settings file that
//! tells it what to do, which every switch that needs either shares: filling
//! in CPU features (see `rosetta_cpu`), keeping more compiled shaders (see
//! `shader_cache`), and those with a part in a second library beside them,
//! the one D3DMetal is opened through (see `front`).
//!
//! `ntdll.so` loads the library into every Wine process (see `ntdll`), and
//! the library reads its settings as it starts (see [`settings`]). Each
//! switch is on by its own line there, so each turns on and off with the
//! others as they are. Intel and Arm bottles each have a folder with all of
//! them.
//!
//! The rules, each tested in `library::tests` or by the switches' tests:
//!
//! 1. The settings go in first, then the library, then `ntdll.so` loads
//!    it. Coming out, `ntdll.so` goes first and the settings last. A step
//!    that fails puts the ones before it back.
//! 2. The load command, the library and the settings file stay as long as
//!    any switch uses them, and go with the last one.
//! 3. A file at a library's place is Cuvee's only when it is a dylib for
//!    the processors Cuvee builds it for, under the name Cuvee gives it.
//!    Anything else is never written over or removed.
//! 4. A library of Cuvee's with other code than this app's reads as written
//!    by an earlier version; turning a switch that uses it on writes this
//!    app's.
//! 5. An installed copy is signed ad hoc, so the runner never holds
//!    Cuvee's own certificate.

pub(crate) mod settings;

use std::path::{Path, PathBuf};

use crate::fsx::{self, fs};
use crate::macho::{self, CPU_TYPE_ARM64, CPU_TYPE_X86_64, HEADER_LEN, read_u32};
use crate::ntdll::{Change, Look, NO_ROOM, Ntdll, Part, library_name};
use crate::patch::Signer;
use crate::report::{FileReport, FileState, Outcome, Report, Summary};
use crate::runner::Arch;
use settings::{Settings, Written};

/// The Intel library's file name, beside `ntdll.so` and in the app.
pub(crate) const INTEL_FILE: &str = "cuvee.dylib";
/// The Arm library's file name beside `ntdll.so`: short, as its load
/// command must be (see `ntdll`).
pub(crate) const ARM_FILE: &str = "cv";
/// The file D3DMetal is opened through, beside `ntdll.so` and in the app:
/// one for both processors.
pub(crate) const D3DMETAL_FILE: &str = "cuvee-d3dmetal.dylib";
/// The name that file gives itself.
const D3DMETAL_NAME: &str = "@loader_path/cuvee-d3dmetal.dylib";
/// The settings file's name, beside the library.
const SETTINGS_FILE: &str = "cuvee.conf";
/// The identifiers ad hoc signing gives the installed copies.
const IDENTIFIER: &str = "cuvee";
pub(crate) const D3DMETAL_IDENTIFIER: &str = "cuvee-d3dmetal";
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
/// Why a copy of Cuvee without a library covers no bottle, as a clause.
pub(crate) const NOT_BUNDLED: &str = "Cuvee's library is not in this copy of the app";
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

/// One folder of Wine's Unix side: the files the switches write there.
#[derive(Debug, Clone)]
pub(crate) struct Folder {
    pub ntdll: Ntdll,
    /// Where the library goes: beside `ntdll.so`.
    pub library: PathBuf,
    /// Where its settings go: beside the library.
    pub settings: PathBuf,
    /// The app's own copy of the library, when it has one.
    pub bundled: Option<PathBuf>,
    /// Where the file D3DMetal is opened through goes: beside the library.
    pub d3dmetal: PathBuf,
    /// The app's own copy of that file, when it has one.
    pub bundled_d3dmetal: Option<PathBuf>,
}

/// One of the app's libraries and its installed copy.
struct Dylib<'a> {
    installed: &'a Path,
    bundled: Option<&'a Path>,
    /// The processors it is built for.
    cpus: &'a [u32],
    /// The name it gives itself.
    name: &'a str,
    /// The identifier its installed copy is signed under.
    identifier: &'a str,
}

/// Why a folder cannot take the library, whatever a switch has it do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unfit {
    /// Its `ntdll.so` has no room to load the library.
    NoRoom,
    /// A file there is not one Cuvee knows, or the app has no copy of it;
    /// the reason is a clause.
    File { file: String, reason: String },
}

/// What a folder holds, read for one switch.
#[derive(Debug, Clone)]
pub(crate) struct Seen {
    /// `ntdll.so` is there at all.
    pub wine: bool,
    /// `ntdll.so`, judged for the part the switch makes.
    pub ntdll: Look,
    pub library: FileState,
    /// The file D3DMetal is opened through.
    pub d3dmetal: FileState,
    pub settings: Written,
}

/// Whether `state` is that of a library Cuvee installed.
fn installed(state: &FileState) -> bool {
    matches!(
        state,
        FileState::Patched | FileState::PatchedUnsigned | FileState::PatchedEarlierIdentity
    )
}

impl Seen {
    /// Whether the CPU switch has anything here of its own.
    pub(crate) fn cpu_claims(&self) -> bool {
        self.ntdll.cpu_sites || self.settings.settings().cpu_features
    }

    /// Whether the switches with a part in the library D3DMetal is opened
    /// through have anything here: a line of theirs, or that library.
    pub(crate) fn front_claims(&self) -> bool {
        let settings = self.settings.settings();
        settings.d3dmetal.is_some()
            || settings.ray_tracing
            || settings.frame_generation.is_some()
            || installed(&self.d3dmetal)
    }

    /// Whether the shader switch has anything here: its own line, or the
    /// shared files when no switch has a mark of its own. Every switch
    /// that loads the library leaves one, so what is left then came of the
    /// settings file going missing, and one switch must show it for it to
    /// be taken out.
    pub(crate) fn shader_claims(&self) -> bool {
        let left = self.ntdll.loads || self.settings != Written::Absent || installed(&self.library);
        self.settings.settings().shader_cache.is_some()
            || (left && !self.cpu_claims() && !self.front_claims())
    }
}

/// The folders of one CrossOver install the switches write, Intel first.
#[derive(Debug, Clone)]
pub(crate) struct Files {
    pub intel: Folder,
    pub arm: Folder,
}

impl Files {
    pub(crate) fn each(&self) -> [&Folder; 2] {
        [&self.intel, &self.arm]
    }

    /// Every file written and every kept original, for the checks that
    /// they may be: those of each kind of bottle the runner has Wine for.
    pub(crate) fn paths(&self) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let (existing, created): (Vec<_>, Vec<_>) = self
            .each()
            .into_iter()
            .filter(|f| f.arch() == Arch::Intel || f.ntdll.installed.exists())
            .map(Folder::paths)
            .unzip();
        (existing.concat(), created.concat())
    }
}

/// One folder's files in the report of a switch for both kinds of bottle.
pub(crate) struct Listed {
    pub files: Vec<FileReport>,
    /// Whether the summary is of these files too.
    pub counts: bool,
}

/// The report of `kinds` in one. A kind that does not count leaves the
/// summary to the other; where none counts, it is `left_out`, why not.
pub(crate) fn report(kinds: Vec<Listed>, left_out: Option<String>) -> Report {
    let counted: Vec<FileReport> = kinds
        .iter()
        .filter(|kind| kind.counts)
        .flat_map(|kind| kind.files.clone())
        .collect();
    let summary = match left_out {
        Some(reason) if counted.is_empty() => Summary::Unsupported { reason },
        _ => Report::new(counted).summary,
    };
    Report {
        files: kinds.into_iter().flat_map(|kind| kind.files).collect(),
        summary,
    }
}

/// What a change did to each of a folder's files.
#[derive(Debug, Clone)]
pub(crate) struct Done {
    pub ntdll: Outcome,
    /// What turning on says of `ntdll.so`, such as that it was redone from
    /// the installed file. With `None` the report has what the file reads as.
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

    /// Whether a file could not be changed.
    pub(crate) fn stopped(&self) -> bool {
        [&self.ntdll, &self.library, &self.settings]
            .into_iter()
            .any(stopped)
    }
}

/// Whether `outcome` is that of a change that was not made.
pub(crate) fn stopped(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Failed { .. } | Outcome::Refused { .. })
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
    /// The folder `ntdll` is in, whose library is installed from `bundled`
    /// and the file D3DMetal is opened through from `bundled_d3dmetal`.
    pub(crate) fn of(
        ntdll: Ntdll,
        bundled: Option<PathBuf>,
        bundled_d3dmetal: Option<PathBuf>,
    ) -> Folder {
        Folder {
            d3dmetal: ntdll.installed.with_file_name(D3DMETAL_FILE),
            bundled_d3dmetal,
            library: ntdll.installed.with_file_name(library_file(ntdll.arch)),
            settings: ntdll.installed.with_file_name(SETTINGS_FILE),
            ntdll,
            bundled,
        }
    }

    pub(crate) fn arch(&self) -> Arch {
        self.ntdll.arch
    }

    /// Cuvee's library there.
    fn library(&self) -> Dylib<'_> {
        Dylib {
            installed: &self.library,
            bundled: self.bundled.as_deref(),
            cpus: match self.arch() {
                Arch::Intel => &[CPU_TYPE_X86_64],
                Arch::Arm => &[CPU_TYPE_ARM64],
            },
            name: library_name(self.arch()),
            identifier: IDENTIFIER,
        }
    }

    /// The file D3DMetal is opened through there.
    fn d3dmetal(&self) -> Dylib<'_> {
        Dylib {
            installed: &self.d3dmetal,
            bundled: self.bundled_d3dmetal.as_deref(),
            cpus: &[CPU_TYPE_X86_64, CPU_TYPE_ARM64],
            name: D3DMETAL_NAME,
            identifier: D3DMETAL_IDENTIFIER,
        }
    }

    /// Every file written and every kept original by every switch, for the
    /// checks that they may be.
    pub(crate) fn paths(&self) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let beside = [&self.library, &self.d3dmetal, &self.settings].map(PathBuf::clone);
        (
            std::iter::once(self.ntdll.installed.clone())
                .chain(beside.clone())
                .collect(),
            std::iter::once(self.ntdll.keep.clone())
                .chain(beside)
                .collect(),
        )
    }

    /// What the folder holds now, for the switch that makes `part`.
    pub(crate) fn seen(&self, part: Part, signer: &dyn Signer) -> Seen {
        Seen {
            wine: self.ntdll.installed.exists(),
            ntdll: self.ntdll.look(part, signer),
            library: self.library().state(signer),
            d3dmetal: self.d3dmetal().state(signer),
            settings: settings::read(&self.settings, self.arch()),
        }
    }

    /// The report of the three files: `before` and `after` each hold the
    /// state of `ntdll.so`, the library and the settings, and `note` is
    /// what `ntdll.so` says of itself when `done` says nothing of it.
    pub(crate) fn reports(
        &self,
        note: Option<String>,
        before: [FileState; 3],
        after: [FileState; 3],
        done: Done,
    ) -> Vec<FileReport> {
        let note = done.ntdll_note.or(note);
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
            self.settings_label(),
        ]
    }

    /// What people are shown for the settings.
    pub(crate) fn settings_label(&self) -> String {
        self.label_here(SETTINGS_FILE)
    }

    /// What people are shown for the file D3DMetal is opened through.
    pub(crate) fn d3dmetal_label(&self) -> String {
        self.label_here(D3DMETAL_FILE)
    }

    /// `file`, which both kinds of folder have under that name, as people
    /// are shown it.
    fn label_here(&self, file: &str) -> String {
        match self.arch() {
            Arch::Intel => file.into(),
            Arch::Arm => format!("{file}{}", crate::crossover::ARM64_LABEL),
        }
    }

    /// Why the library cannot go in here, as `seen` was read for
    /// [`Part::Library`].
    pub(crate) fn unfit(&self, seen: &Seen) -> Option<Unfit> {
        let [ntdll, library, settings] = self.labels();
        let unknown = |file, reason: &str| {
            Some(Unfit::File {
                file,
                reason: reason.into(),
            })
        };
        match &seen.ntdll.state {
            FileState::Unrecognised { reason, .. } if reason == NO_ROOM => {
                return Some(Unfit::NoRoom);
            }
            FileState::Unrecognised { reason, .. } => return unknown(ntdll, reason),
            _ => {}
        }
        if let Some(why) = self.library().unfit(&seen.library) {
            return unknown(library, &why);
        }
        match &seen.settings {
            Written::Unreadable(reason) => unknown(settings, reason),
            _ => None,
        }
    }

    /// Why the file D3DMetal is opened through cannot go in here.
    pub(crate) fn d3dmetal_unfit(&self, seen: &Seen) -> Option<Unfit> {
        Some(Unfit::File {
            file: self.d3dmetal_label(),
            reason: self.d3dmetal().unfit(&seen.d3dmetal)?,
        })
    }

    /// What `ntdll.so`, `seen` for [`Part::Library`], holds of a switch that
    /// has only the library loaded, while that switch is on.
    pub(crate) fn loading_state(&self, seen: &Seen, signer: &dyn Signer) -> FileState {
        match &seen.ntdll.state {
            // It does not load the library, so there is nothing in it to
            // take out, and the files beside it still come out.
            FileState::Unrecognised { .. }
                if self
                    .ntdll
                    .refusal(&[(Part::Library, false)], signer)
                    .is_none() =>
            {
                FileState::Original
            }
            state => state.clone(),
        }
    }

    /// The refusal to change a folder with no `ntdll.so`.
    pub(crate) fn without_wine(&self) -> Refusal {
        Refusal::Ntdll(format!(
            "it was not found at {}, so nothing was changed.",
            self.ntdll.installed.display()
        ))
    }

    /// Puts the app's file D3DMetal is opened through in place, unless it
    /// is there.
    pub(crate) fn install_d3dmetal(&self, signer: &dyn Signer) -> Outcome {
        self.d3dmetal().put_in(signer)
    }

    /// Takes that file out.
    pub(crate) fn remove_d3dmetal(&self) -> Outcome {
        removed(&self.d3dmetal)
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
        if let FileState::Unrecognised { reason, .. } = self.library().state(signer) {
            return Some(Refusal::Library(format!(
                "{reason}, so nothing was changed."
            )));
        }
        if on && self.library().bundled().is_none() {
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
        let library = self.library().put_in(signer);
        if stopped(&library) {
            return Done {
                library,
                settings: put_back(&before),
                ..Done::NOTHING
            };
        }
        let report = self.ntdll.set(part, changes, signer);
        if stopped(&report.outcome) {
            return Done {
                ntdll: report.outcome,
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
            ..Done::NOTHING
        };
        if stopped(&ntdll.ntdll) {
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

    /// Turns off a switch that has only the library loaded, leaving
    /// `others`, the lines of the other switches. The library stays for
    /// them, and goes where there are none.
    pub(crate) fn leave(&self, others: &Settings, signer: &dyn Signer) -> Done {
        let kept = (*others != Settings::default()).then_some(others);
        let changes: &[Change] = match kept {
            Some(_) => &[],
            None => &[(Part::Library, false)],
        };
        if let Some(refusal) = self.refusal(changes, false, signer) {
            return refusal.done();
        }
        self.turn_off(Part::Library, changes, kept, signer)
    }

    /// Writes `settings`, unless they are there as Cuvee writes them.
    pub(crate) fn write_settings(&self, settings: &Settings) -> Outcome {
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
}

impl Dylib<'_> {
    /// The app's copy, read, when it is this library.
    fn bundled(&self) -> Option<Vec<u8>> {
        let data = fs::read(self.bundled?).ok()?;
        self.is_in(&data).then_some(data)
    }

    /// Whether `data` is this library: a dylib for its processors, and no
    /// other, that gives itself its name.
    fn is_in(&self, data: &[u8]) -> bool {
        macho::is_universal(data) == (self.cpus.len() > 1)
            && macho::slices(data).is_ok_and(|slices| {
                slices.len() == self.cpus.len()
                    && self.cpus.iter().all(|&cpu| {
                        slices.iter().any(|slice| {
                            slice.cpu == cpu && is_dylib(&data[slice.range.clone()], self.name)
                        })
                    })
            })
    }

    /// What is at its place.
    fn state(&self, signer: &dyn Signer) -> FileState {
        if !self.installed.exists() {
            return FileState::Original;
        }
        let data = match fs::read(self.installed) {
            Ok(data) => data,
            Err(e) => {
                return FileState::unrecognised(format!("it could not be read: {e}"));
            }
        };
        if !self.is_in(&data) {
            return FileState::unrecognised(NOT_OURS.into());
        }
        let Some(bundled) = self.bundled() else {
            return FileState::unrecognised(NOTHING_TO_COMPARE.into());
        };
        // Signing the installed copy may have added a signature command
        // the app's copy lacks, which the comparison sets aside.
        match macho::same_build_masked(&data, &bundled, &[], &[]) {
            Err(_) => FileState::PatchedEarlierIdentity,
            Ok(()) if signer.verify(self.installed).is_ok() => FileState::Patched,
            Ok(()) => FileState::PatchedUnsigned,
        }
    }

    /// Why it cannot go in where its place holds `state`, as a clause.
    fn unfit(&self, state: &FileState) -> Option<String> {
        match state {
            FileState::Unrecognised { reason, .. } => Some(reason.clone()),
            _ if self.bundled().is_none() => Some(NOT_BUNDLED.into()),
            _ => None,
        }
    }

    /// Puts this app's copy in place, unless it is there.
    fn put_in(&self, signer: &dyn Signer) -> Outcome {
        if self.state(signer) == FileState::Patched {
            return Outcome::Unchanged;
        }
        self.install(signer)
    }

    /// Signs a copy of the app's library and puts it in place.
    fn install(&self, signer: &dyn Signer) -> Outcome {
        let Some(bundled) = self.bundled() else {
            return Outcome::Refused {
                reason: NOT_IN_APP.into(),
            };
        };
        let copy = fsx::temp_path(self.installed);
        let done = (|| -> Result<(), String> {
            let permissions = self
                .bundled
                .map(fs::metadata)
                .transpose()
                .map_err(|e| e.to_string())?
                .map(|m| m.permissions());
            fsx::write_new(&copy, &bundled, permissions).map_err(|e| e.to_string())?;
            signer.sign(&copy, Some(self.identifier))?;
            signer.verify(&copy)?;
            fsx::rename(&copy, self.installed).map_err(|e| e.to_string())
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
pub(crate) fn put_back(before: &[(&PathBuf, Option<Vec<u8>>)]) -> Outcome {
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

/// Whether thin `data` is a dylib that gives itself `name`.
fn is_dylib(data: &[u8], name: &str) -> bool {
    if macho::Image::parse(data).is_err() || read_u32(data, FILETYPE) != Some(MH_DYLIB) {
        return false;
    }
    let count = read_u32(data, 16).unwrap_or_default();
    let mut at = HEADER_LEN;
    for _ in 0..count {
        let (Some(cmd), Some(size)) = (read_u32(data, at), read_u32(data, at + 4)) else {
            return false;
        };
        if cmd == LC_ID_DYLIB {
            return dylib_name(data, at, size as usize) == Some(name.as_bytes());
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
    use super::{D3DMETAL_NAME, FILETYPE, LC_ID_DYLIB, MH_DYLIB};
    use crate::macho::{
        CPU_TYPE_ARM64, CPU_TYPE_X86_64, HEADER_LEN, read_u32,
        testing::{for_cpu, image_of, universal},
    };
    use crate::ntdll::{cpu_type, library_name};
    use crate::runner::Arch;

    /// `arch`'s library, holding `code`.
    pub(crate) fn library(arch: Arch, code: &[u8]) -> Vec<u8> {
        for_cpu(library_named(code, library_name(arch)), cpu_type(arch))
    }

    /// An x86_64 dylib named `name`, holding `code`.
    pub(crate) fn library_named(code: &[u8], name: &str) -> Vec<u8> {
        named(image_of(&[("__TEXT", "__text", code)]), name)
    }

    /// `data`, an image built here, made a dylib named `name`.
    pub(crate) fn named(mut data: Vec<u8>, name: &str) -> Vec<u8> {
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

    /// The file D3DMetal is opened through, for both processors, holding
    /// `code`.
    pub(crate) fn d3dmetal_of(code: &[u8]) -> Vec<u8> {
        universal(
            &[CPU_TYPE_X86_64, CPU_TYPE_ARM64]
                .map(|cpu| for_cpu(library_named(code, D3DMETAL_NAME), cpu)),
        )
    }

    /// This app's file D3DMetal is opened through, as tests bundle it.
    pub(crate) fn d3dmetal() -> Vec<u8> {
        d3dmetal_of(&[0x55, 0x48, 0x89, 0xe5, 0x5d, 0xc3])
    }

    /// This app's file D3DMetal is opened through, as a release holds it: it
    /// works only beside a Cuvee signed with a certificate, here one nobody
    /// has.
    pub(crate) fn d3dmetal_asking_for_cuvee() -> Vec<u8> {
        d3dmetal_of(b"certificate leaf = H\"0123456789ABCDEF0123456789ABCDEF01234567\"")
    }

    /// The file D3DMetal is opened through as an earlier Cuvee installed it.
    pub(crate) fn earlier_d3dmetal() -> Vec<u8> {
        d3dmetal_of(&[0x31, 0xc0, 0xc3])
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

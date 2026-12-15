//! Filling in the CPU features Rosetta lacks, for a CrossOver runner's
//! Intel bottles.
//!
//! Under Rosetta CPUID announces no CLFLUSHOPT, PREFETCHW, CLWB or RDPID;
//! CLWB, RDPID and CLDEMOTE stop the program; a non-canonical address is
//! reported as itself rather than as a #GP; and hardware breakpoints never
//! fire. Cuvee's library, `cuvee.dylib`, corrects these from inside every
//! Wine process. The switch installs it beside Wine's x86_64 `ntdll.so`,
//! and edits `ntdll.so` to load it (see `ntdll`).
//!
//! The rules, each tested in `rosetta_cpu::tests`:
//!
//! 1. The library goes in before `ntdll.so` loads it, and comes out only
//!    once `ntdll.so` no longer does; a failed edit takes a library it
//!    just installed out again.
//! 2. A file at the library's place is Cuvee's only when it is an x86_64
//!    dylib named as the load command names it. Anything else is never
//!    written over or removed.
//! 3. Cuvee's library with other code than this app's reads as written by
//!    an earlier version; turning the switch on writes this app's.
//! 4. The installed copy is signed ad hoc, so the runner never holds
//!    Cuvee's own certificate.

pub(crate) mod sites;

use std::path::{Path, PathBuf};

use crate::fsx::{self, fs};
use crate::macho::{self, HEADER_LEN, read_u32};
use crate::ntdll::{LIBRARY, Ntdll, Part};
use crate::patch::Signer;
use crate::report::{FileReport, FileState, Outcome, Report};

/// The library's file name, beside `ntdll.so` and in the app.
pub(crate) const LIBRARY_FILE: &str = "cuvee.dylib";
/// The identifier ad hoc signing gives the installed copy.
const IDENTIFIER: &str = "cuvee";
/// A Mach-O header's file type for a dynamic library (MH_DYLIB).
const MH_DYLIB: u32 = 6;
/// Offset of the file type in a Mach-O header.
const FILETYPE: usize = 12;
/// The load command that names a dylib itself (LC_ID_DYLIB).
const LC_ID_DYLIB: u32 = 0xD;

/// Why a file at the library's place is left alone, as a clause.
const NOT_OURS: &str = "a file Cuvee did not write is in its place";
/// Why the switch cannot go on in a copy of Cuvee without the library.
const NOT_IN_APP: &str = "Cuvee's library is not in this copy of the app, so nothing was changed.";

/// The files of one CrossOver install the switch writes.
#[derive(Debug, Clone)]
pub(crate) struct Files {
    pub ntdll: Ntdll,
    /// Where the library goes: beside `ntdll.so`.
    pub library: PathBuf,
    /// The app's own copy of the library, when it has one.
    pub bundled: Option<PathBuf>,
}

impl Files {
    /// Every file written and every kept original, for the checks that
    /// they may be.
    pub(crate) fn paths(&self) -> (Vec<PathBuf>, Vec<PathBuf>) {
        (
            vec![self.ntdll.installed.clone(), self.library.clone()],
            vec![self.ntdll.keep.clone(), self.library.clone()],
        )
    }

    fn report(&self, before: FileState, after: FileState, outcome: Outcome) -> FileReport {
        FileReport {
            label: LIBRARY_FILE.into(),
            path: self.library.clone(),
            before,
            after,
            outcome,
            note: None,
        }
    }

    /// The app's copy, read, when it is Cuvee's library.
    fn bundled(&self) -> Option<Vec<u8>> {
        let data = fs::read(self.bundled.as_ref()?).ok()?;
        is_library(&data).then_some(data)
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
        if !is_library(&data) {
            return FileState::Unrecognised {
                reason: NOT_OURS.into(),
            };
        }
        let Some(bundled) = self.bundled() else {
            return FileState::Unrecognised {
                reason: "Cuvee's own copy of the library is not in this app to compare it with"
                    .into(),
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

    fn library_status(&self, signer: &dyn Signer) -> FileReport {
        let state = self.library_state(signer);
        self.report(state.clone(), state, Outcome::Unchanged)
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

/// Whether `data` is Cuvee's library: a thin x86_64 dylib whose own name
/// is the one the load command asks for.
fn is_library(data: &[u8]) -> bool {
    if macho::Image::parse(data).is_err()
        || read_u32(data, 4) != Some(macho::CPU_TYPE_X86_64)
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
            return dylib_name(data, at, size as usize) == Some(LIBRARY.as_bytes());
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

/// What the switch's files hold: `ntdll.so`'s edits, then the library.
pub(crate) fn status(files: &Files, signer: &dyn Signer) -> Report {
    let (ntdll, library) = states(files, signer);
    Report::new(vec![ntdll, library])
}

/// What ntdll.so and the library hold. With no ntdll.so there is no Wine
/// to put the library beside, so an absent one is missing too, and the
/// switch reads as missing as the others do.
fn states(files: &Files, signer: &dyn Signer) -> (FileReport, FileReport) {
    let ntdll = files.ntdll.status(Part::CpuFeatures, signer);
    let mut library = files.library_status(signer);
    if ntdll.after == FileState::Missing && library.after == FileState::Original {
        library.before = FileState::Missing;
        library.after = FileState::Missing;
    }
    (ntdll, library)
}

/// Turns the switch on or off. Nothing is written unless both files can
/// take the change.
pub(crate) fn set(files: &Files, on: bool, signer: &dyn Signer) -> Report {
    let (ntdll, library) = states(files, signer);
    if let Some((at, reason)) = refusal(files, &ntdll, &library, on, signer) {
        let refused = |report: FileReport, here: bool| FileReport {
            outcome: if here {
                Outcome::Refused {
                    reason: reason.clone(),
                }
            } else {
                Outcome::Unchanged
            },
            ..report
        };
        return Report::new(vec![refused(ntdll, at == 0), refused(library, at == 1)]);
    }
    if on {
        turn_on(files, &library, signer)
    } else {
        turn_off(files, &library, signer)
    }
}

/// Which file stops the change, by its index, and why.
fn refusal(
    files: &Files,
    ntdll: &FileReport,
    library: &FileReport,
    on: bool,
    signer: &dyn Signer,
) -> Option<(usize, String)> {
    if ntdll.before == FileState::Missing {
        return Some((
            0,
            format!(
                "it was not found at {}, so nothing was changed.",
                ntdll.path.display()
            ),
        ));
    }
    if let Some(reason) = files.ntdll.refusal(Part::CpuFeatures, on, signer) {
        return Some((0, reason));
    }
    if let FileState::Unrecognised { reason } = &library.before {
        return Some((1, format!("{reason}, so nothing was changed.")));
    }
    if on && files.bundled().is_none() {
        return Some((1, NOT_IN_APP.into()));
    }
    None
}

fn turn_on(files: &Files, library: &FileReport, signer: &dyn Signer) -> Report {
    let was_there = library.before != FileState::Original;
    let installed = if library.before == FileState::Patched {
        Outcome::Unchanged
    } else {
        files.install(signer)
    };
    let library_after = |outcome: Outcome| FileReport {
        after: files.library_state(signer),
        ..files.report(library.before.clone(), FileState::Missing, outcome)
    };
    if matches!(installed, Outcome::Refused { .. } | Outcome::Failed { .. }) {
        return Report::new(vec![
            files.ntdll.status(Part::CpuFeatures, signer),
            library_after(installed),
        ]);
    }
    let ntdll = files.ntdll.set(Part::CpuFeatures, true, signer);
    let library_outcome = match (&ntdll.outcome, was_there) {
        // The library goes only with the edit that loads it.
        (Outcome::Refused { .. } | Outcome::Failed { .. }, false) => {
            match fsx::remove_if_present(&files.library) {
                Ok(()) => Outcome::Unchanged,
                Err(reason) => Outcome::Failed { reason },
            }
        }
        _ => installed,
    };
    Report::new(vec![ntdll, library_after(library_outcome)])
}

fn turn_off(files: &Files, library: &FileReport, signer: &dyn Signer) -> Report {
    let ntdll = files.ntdll.set(Part::CpuFeatures, false, signer);
    let loaded = ntdll.after != FileState::Original;
    let outcome = if loaded || library.before == FileState::Original {
        Outcome::Unchanged
    } else {
        match fsx::remove_if_present(&files.library) {
            Ok(()) => Outcome::Removed,
            Err(reason) => Outcome::Failed { reason },
        }
    };
    Report::new(vec![
        ntdll,
        FileReport {
            after: files.library_state(signer),
            ..files.report(library.before.clone(), FileState::Missing, outcome)
        },
    ])
}

/// The library's place beside `ntdll`.
pub(crate) fn library_beside(ntdll: &Path) -> PathBuf {
    ntdll.with_file_name(LIBRARY_FILE)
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
    use crate::macho::{HEADER_LEN, read_u32, testing::image_of};
    use crate::ntdll::LIBRARY;

    /// Writes an x86_64 ntdll.so that takes the switch into the bundle at
    /// `app`, and the app's library under `dir`; returns the library.
    pub(crate) fn put_in(app: &std::path::Path, dir: &std::path::Path) -> std::path::PathBuf {
        let unix = app
            .join(crate::crossover::SHARED_SUPPORT_DIR)
            .join("lib/wine/x86_64-unix");
        std::fs::create_dir_all(&unix).unwrap();
        std::fs::write(unix.join("ntdll.so"), crate::ntdll::testing::shipped()).unwrap();
        let bundled = dir.join("Cuvee.app/Contents/Frameworks/cuvee.dylib");
        std::fs::create_dir_all(bundled.parent().unwrap()).unwrap();
        std::fs::write(&bundled, current()).unwrap();
        bundled
    }

    /// A dylib named as Cuvee's library, holding `code`.
    pub(crate) fn library(code: &[u8]) -> Vec<u8> {
        library_named(code, LIBRARY)
    }

    /// A dylib named `name`, holding `code`.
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

    /// This app's library, as tests bundle it.
    pub(crate) fn current() -> Vec<u8> {
        library(&[0x55, 0x48, 0x89, 0xe5, 0x5d, 0xc3])
    }

    /// A library an earlier version of Cuvee installed: other code.
    pub(crate) fn earlier() -> Vec<u8> {
        library(&[0x31, 0xc0, 0xc3])
    }
}

#[cfg(test)]
mod tests;

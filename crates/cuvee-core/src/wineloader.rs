//! Keeping `WINELOADER` out of the Windows environment games see.
//!
//! Some games turn NVIDIA features off when the variable is set: Horizon
//! Forbidden West then never loads Streamline, so DLSS Frame Generation is
//! never offered. Under CrossOver it reaches every Windows process from two
//! places, and both must go:
//!
//! - Wine's `ntdll.so` adds it in `add_dynamic_environment`, from a table
//!   of names, in every process. The entry is renamed `XINELOADER`, which
//!   is the same length, so no code moves; the file is signed ad hoc. It
//!   is shared with the switches that load Cuvee's library and written
//!   through `ntdll`, which keeps each switch's edits when another turns.
//! - CrossOver's launcher `bin/wine` sets it in the Mac environment, which
//!   Wine copies into Windows. One line deletes it just before Wine
//!   starts; `bin/wine` has read it by then, and keeps its own copy in
//!   `CX_WINELOADER` for when it runs again from inside Wine.
//!
//! `dbghelp.dll` reads the variable to find the loader for debugger
//! backtraces, so it reads `XINELOADER` instead, in every build present.
//! Its vendor's signature no longer covers it once renamed, and is taken
//! off.
//!
//! The rules, each tested in `wineloader::tests`:
//!
//! 1. Every site is found by its shape, exactly once (twice in an ARM64X
//!    `dbghelp.dll`, one copy for each half), never by version or offset.
//! 2. `ntdll.so` for x86_64 and `bin/wine` must be there; `ntdll.so` for
//!    arm64 and each `dbghelp.dll` count when present.
//! 3. Hiding changes nothing unless every file is one the engine knows;
//!    showing changes nothing unless every hidden file can be put back.

use std::path::PathBuf;

use crate::ntdll::{Ntdll, Part};
use crate::patch::{self, Copies, Locator, Signer, Site, Target};
use crate::pattern::Pattern;
use crate::reach::Reach;
use crate::report::{FileReport, FileState, Outcome, Report};
use crate::script::{self, Checker, Edit, Script, Side};

/// The variable, as `ntdll.so` names it.
pub(crate) const NAME: &[u8; 10] = b"WINELOADER";
/// The same-length name it is renamed to, which no program reads for the
/// loader's path.
const HIDDEN: &[u8; 10] = b"XINELOADER";
/// The names around it in `add_dynamic_environment`'s table (Wine's
/// `dlls/ntdll/unix/env.c`), as the linker lays C strings one after
/// another: the entry before it and the one after it, each terminated.
const NTDLL_BEFORE: &[u8] = b"WINECONFIGDIR\0";
const NTDLL_AFTER: &[u8] = b"\0WINEDLLDIR%u\0";

/// `bin/wine`'s line that starts Wine, which the delete goes before.
const LAUNCHER_ANCHOR: &str = "exec $cmd, @wine_args, @args";

/// The line `bin/wine` gets: by then it has read the variable, and the
/// Wine it starts no longer inherits it.
pub(crate) const LAUNCHER_EDIT: Edit = Edit {
    label: "WINELOADER",
    anchor: LAUNCHER_ANCHOR,
    anchor_name: "the line that starts Wine",
    side: Side::Before,
    lines: &["delete $ENV{WINELOADER};"],
    earlier: &[],
};

/// The entry in `ntdll.so`, between its neighbours in `__TEXT,__cstring`.
/// The table holds the only code reference to it (checked on CrossOver
/// 26.3 and Preview 27.0, x86_64 and arm64); `WINELOADERNOEXEC`, which
/// starts with the name, is another string the context leaves out.
pub(crate) fn ntdll() -> Vec<Site> {
    vec![Site::new(
        "WINELOADER",
        Locator::Context {
            segment: "__TEXT",
            section: "__cstring",
            before: Pattern::exact(NTDLL_BEFORE),
            after: Pattern::exact(NTDLL_AFTER),
        },
        Pattern::exact(NAME),
        HIDDEN.to_vec(),
        Vec::new(),
    )]
}

/// The name as `dbghelp.dll` keeps it: UTF-16 with its terminator.
fn wide(name: &[u8]) -> Vec<u8> {
    name.iter()
        .chain(b"\0".iter())
        .flat_map(|&b| [b, 0])
        .collect()
}

/// Section `dbghelp.dll` keeps its constant strings in.
const DBGHELP_SECTION: &str = ".rdata";

fn dbghelp_site(copies: Copies) -> Site {
    Site::new(
        "WINELOADER",
        Locator::Utf16Name {
            section: DBGHELP_SECTION,
            copies,
        },
        Pattern::exact(&wide(NAME)),
        wide(HIDDEN),
        Vec::new(),
    )
}

/// Every layout of `dbghelp.dll` the engine knows: the name once, as the
/// i386 and x86_64 builds have it, or twice in an ARM64X image, as
/// CrossOver 27's aarch64 build has it, one copy for its arm64 code and
/// one for its ARM64EC code, both renamed.
///
/// In that ARM64X build the name follows `<wine-loader` with no terminator
/// between them. That is not one string: the code copies exactly the 24
/// bytes of `<wine-loader` (one 16-byte and one 8-byte load), then writes
/// `>` and the terminator itself, and passes the name on its own (read
/// from the disassembly of Preview 27.0.0.41303's build, at 0x18002bcb8
/// and 0x18007f1f8). Renaming the name changes nothing it copies.
pub(crate) fn dbghelp_layouts() -> Vec<Vec<Site>> {
    vec![
        vec![dbghelp_site(Copies::Only)],
        vec![
            dbghelp_site(Copies::Arm64x(0)),
            dbghelp_site(Copies::Arm64x(1)),
        ],
    ]
}

/// The files of one CrossOver install that hide the variable.
#[derive(Debug, Clone)]
pub(crate) struct Files {
    /// The x86_64 `ntdll.so`, then the arm64 one when present, which other
    /// switches edit too.
    pub ntdlls: Vec<Ntdll>,
    /// The `dbghelp.dll` of each build present.
    pub binaries: Vec<Target>,
    pub script: Script,
}

impl Files {
    /// Every file written and every kept original, for the checks that
    /// they may be.
    pub(crate) fn paths(&self) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let mut existing: Vec<PathBuf> = self
            .ntdlls
            .iter()
            .map(|n| n.installed.clone())
            .chain(self.binaries.iter().map(|t| t.installed.binary.clone()))
            .collect();
        existing.push(self.script.installed.clone());
        let mut created: Vec<PathBuf> = self
            .ntdlls
            .iter()
            .map(|n| n.keep.clone())
            .chain(self.binaries.iter().map(|t| t.keep.binary.clone()))
            .collect();
        created.push(self.script.keep.clone());
        (existing, created)
    }
}

/// What each file holds now: each `ntdll.so`, the other binaries, then the
/// launcher.
pub(crate) fn status(files: &Files, signer: &dyn Signer) -> Report {
    let mut reports: Vec<FileReport> = files
        .ntdlls
        .iter()
        .map(|n| n.status(Part::Wineloader, signer))
        .chain(files.binaries.iter().map(|t| patch::status(t, signer)))
        .collect();
    reports.push(script::status(
        &files.script,
        script::EDITS,
        script::LAUNCHER_EDIT_INDEX,
    ));
    Report::new(reports)
}

/// What the switch reaches: each kind of bottle whose `ntdll.so` it renames
/// the variable in, as every process of that kind's Wine reads it there.
/// `dbghelp.dll` changes only what debuggers read, and the launcher is the
/// same for every kind.
pub(crate) fn reach(files: &Files, report: &Report) -> Reach {
    Reach::of(&report.summary, files.ntdlls.iter().map(|n| n.arch), None)
}

/// Hides the variable in every file, or shows it again by putting each
/// file's kept original back; nothing is written unless every file can
/// take the change.
pub(crate) fn set(
    files: &Files,
    hidden: bool,
    signer: &dyn Signer,
    checker: &dyn Checker,
) -> Report {
    let now = status(files, signer);
    let refusals = if hidden {
        let mut refusals = unknown(&now.files);
        refusals.extend(cannot_keep(files, signer));
        refusals
    } else {
        cannot_put_back(files, &now.files, signer)
    };
    if !refusals.is_empty() {
        return refused(now.files, &refusals);
    }
    let mut reports: Vec<FileReport> = files
        .ntdlls
        .iter()
        .map(|n| n.set(Part::Wineloader, &[(Part::Wineloader, hidden)], signer))
        .chain(files.binaries.iter().map(|t| {
            if hidden {
                patch::apply(t, signer)
            } else {
                patch::restore(t, signer)
            }
        }))
        .collect();
    reports.push(script::set(
        &files.script,
        script::EDITS,
        script::LAUNCHER_EDIT_INDEX,
        hidden,
        checker,
    ));
    Report::new(reports)
}

/// Why each file that is no build the engine knows, or is missing, stops
/// the hide, by its index.
fn unknown(files: &[FileReport]) -> Vec<(usize, String)> {
    files
        .iter()
        .enumerate()
        .filter_map(|(i, f)| match &f.before {
            state @ (FileState::Unrecognised { .. } | FileState::AnotherVersion { .. }) => {
                script::unread_refusal(state).map(|reason| (i, reason))
            }
            FileState::Missing => Some((
                i,
                format!(
                    "it was not found at {}, so nothing was changed.",
                    f.path.display()
                ),
            )),
            _ => None,
        })
        .collect()
}

/// Why each file whose original cannot be kept stops the hide, by its
/// index: a kept file that must not be lost is in the way. `ntdll.so`
/// says why in a whole sentence of its own.
fn cannot_keep(files: &Files, signer: &dyn Signer) -> Vec<(usize, String)> {
    let binaries = files.ntdlls.len();
    let script = binaries + files.binaries.len();
    let ntdlls = files.ntdlls.iter().enumerate().filter_map(|(i, ntdll)| {
        let reason = ntdll.refusal(&[(Part::Wineloader, true)], signer)?;
        Some((i, reason))
    });
    let others = files.binaries.iter().enumerate().filter_map(|(i, target)| {
        let data = crate::fsx::fs::read(&target.installed.binary).ok()?;
        patch::keep_refusal(target, data).map(|reason| (binaries + i, reason))
    });
    let launcher = script::keep_refusal(&files.script, script::EDITS, script::LAUNCHER_EDIT_INDEX)
        .map(|reason| (script, reason));
    ntdlls
        .chain(
            others
                .chain(launcher)
                .map(|(i, reason)| (i, format!("{reason} Nothing was changed."))),
        )
        .collect()
}

/// Why each hidden file that cannot be put back stops the undo, by its
/// index: it has no kept original of its build.
fn cannot_put_back(files: &Files, now: &[FileReport], signer: &dyn Signer) -> Vec<(usize, String)> {
    let binaries = files.ntdlls.len();
    let script = binaries + files.binaries.len();
    let hidden = |i: usize| {
        now.get(i).is_some_and(|r| {
            !matches!(
                r.before,
                FileState::Original
                    | FileState::Missing
                    | FileState::Unrecognised { .. }
                    | FileState::AnotherVersion { .. }
            )
        })
    };
    let ntdlls = files.ntdlls.iter().enumerate().filter_map(|(i, ntdll)| {
        let reason = ntdll.refusal(&[(Part::Wineloader, false)], signer);
        reason.filter(|_| hidden(i)).map(|reason| (i, reason))
    });
    let others = files
        .binaries
        .iter()
        .enumerate()
        .map(|(i, target)| (binaries + i, target))
        .filter(|(i, _)| hidden(*i))
        .filter_map(|(i, target)| {
            let data = crate::fsx::fs::read(&target.installed.binary).unwrap_or_default();
            patch::original_of(target, data)
                .err()
                .map(|reason| (i, reason))
        });
    let launcher = now
        .get(script)
        .filter(|report| report.before == FileState::Patched)
        .and_then(|_| script::restorable(&files.script, script::EDITS).err())
        .map(|reason| (script, reason));
    ntdlls
        .chain(
            others
                .chain(launcher)
                .map(|(i, reason)| (i, format!("{reason} Nothing was changed."))),
        )
        .collect()
}

/// `files` as they are, each refusal on its file and the rest unchanged.
fn refused(files: Vec<FileReport>, refusals: &[(usize, String)]) -> Report {
    Report::new(
        files
            .into_iter()
            .enumerate()
            .map(|(i, f)| FileReport {
                outcome: refusals.iter().find(|(at, _)| *at == i).map_or(
                    Outcome::Unchanged,
                    |(_, reason)| Outcome::Refused {
                        reason: reason.clone(),
                    },
                ),
                ..f
            })
            .collect(),
    )
}

/// Made-up files of the shape the engine reads, for tests and the sample
/// disk. Each is synthetic: only the names around the site are real.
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
    use std::path::Path;

    use crate::fsx::fs;
    use crate::macho::testing::{for_cpu, image_of};

    use super::{NAME, NTDLL_AFTER, NTDLL_BEFORE};

    /// The entry a shipped ntdll.so holds.
    pub(crate) const SHIPPED: &[u8] = NAME;

    /// A launcher with the line the edit goes before.
    pub(crate) const LAUNCHER: &str =
        "#!/usr/bin/perl\nmy $cmd = \"wine\";\nexec $cmd, @wine_args, @args\n";

    /// `add_dynamic_environment`'s names as the linker lays them out, with
    /// `name` as the entry, and a longer name that starts with it after.
    pub(crate) fn cstrings(name: &[u8]) -> Vec<u8> {
        [
            b"WINEDATADIR\0".as_slice(),
            NTDLL_BEFORE,
            name,
            NTDLL_AFTER,
            b"WINELOADERNOEXEC\0",
        ]
        .concat()
    }

    /// An ntdll.so for `cpu` holding `cstring` as its C strings.
    pub(crate) fn ntdll_of(cstring: &[u8], cpu: u32) -> Vec<u8> {
        for_cpu(
            image_of(&[
                ("__TEXT", "__text", &[0xc3; 16]),
                ("__TEXT", "__cstring", cstring),
            ]),
            cpu,
        )
    }

    /// The x86_64 ntdll.so with `name` as its entry.
    pub(crate) fn ntdll(name: &[u8]) -> Vec<u8> {
        ntdll_of(&cstrings(name), crate::macho::CPU_TYPE_X86_64)
    }

    /// Writes the files every CrossOver has, as shipped, into the bundle
    /// at `app`: the x86_64 ntdll.so and the launcher.
    pub(crate) fn put_in(app: &Path) {
        let shared = app.join(crate::crossover::SHARED_SUPPORT_DIR);
        let unix = shared.join("lib/wine/x86_64-unix");
        fs::create_dir_all(&unix).unwrap();
        fs::write(unix.join("ntdll.so"), ntdll(NAME)).unwrap();
        put_launcher(app);
    }

    /// Writes the launcher as shipped into the bundle at `app`.
    pub(crate) fn put_launcher(app: &Path) {
        let launcher = app
            .join(crate::crossover::SHARED_SUPPORT_DIR)
            .join(crate::crossover::LAUNCHER_FILE);
        fs::create_dir_all(launcher.parent().unwrap()).unwrap();
        fs::write(launcher, LAUNCHER).unwrap();
    }
}

#[cfg(test)]
mod tests;

//! Fixing black in-game videos, for a CrossOver runner's games that give
//! H.264 video to the Windows decoder themselves.
//!
//! Such a game's player, as Unreal Engine's Electra is, reads the MP4 on
//! its own and gives its video to Media Foundation's H.264 decoder, which
//! CrossOver has in `winegstreamer.dll`. Two things then go wrong:
//!
//! - On a Mac the decoder leaves NV12 out of the output formats it lists.
//!   A player that takes only NV12 reads the list to its end and gives up.
//! - The decoder says it takes a Direct3D device and puts NV12 frames in
//!   its textures, which D3DMetal and DXMT cannot make, so no frame comes
//!   out.
//!
//! The switch has the decoder list NV12 and turn Direct3D down, so frames
//! come in system memory, under any graphics backend. Microsoft documents
//! both ways of turning it down, and players differ in which they heed: the
//! `MF_SA_D3D_AWARE` and `MF_SA_D3D11_AWARE` attributes are 0, and
//! `MFT_MESSAGE_SET_D3D_MANAGER` is answered `E_NOTIMPL`. The places
//! changed are in [`sites`].
//!
//! The rules, each tested in `video_decoder::tests`:
//!
//! 1. Every site is found by its shape, exactly once, never by version or
//!    offset.
//! 2. The x86_64 DLL decides: missing or of an unknown build, nothing is
//!    changed. Each other build is changed when present and known, and one
//!    the engine does not know, as the arm64 one, is left as shipped and
//!    reads so without making the rest unsupported.
//! 3. Turning it on changes nothing unless the original of every file can
//!    be kept; turning it off changes nothing unless every changed file can
//!    be put back.

pub(crate) mod sites;

use std::path::PathBuf;

use crate::fsx::fs;
use crate::patch::{self, Signer, Target};
use crate::report::{FileReport, FileState, Outcome, Report};

/// The DLL that holds Media Foundation's decoders in CrossOver's Wine.
pub(crate) const DLL: &str = "winegstreamer.dll";

/// The note on a build the switch leaves alone while it changes the rest.
const LEFT_AS_SHIPPED: &str = "Not supported yet, left as shipped.";

/// The builds of the DLL in one CrossOver install.
#[derive(Debug, Clone)]
pub(crate) struct Files {
    pub x86_64: Target,
    /// The other builds present: i386, and arm64, which has no layout yet.
    pub others: Vec<Target>,
}

impl Files {
    fn targets(&self) -> impl Iterator<Item = &Target> {
        std::iter::once(&self.x86_64).chain(&self.others)
    }

    /// Every file written and every kept original, for the checks that
    /// they may be. A build without a layout is never written.
    pub(crate) fn paths(&self) -> (Vec<PathBuf>, Vec<PathBuf>) {
        self.targets()
            .filter(|t| !t.layouts.is_empty())
            .map(|t| (t.installed.binary.clone(), t.keep.binary.clone()))
            .unzip()
    }
}

/// Whether the file at `index` of a report is a build the switch leaves
/// alone: one other than the x86_64 DLL that the engine did not know
/// before it changed anything.
fn left_alone(index: usize, file: &FileReport) -> bool {
    index > 0 && matches!(file.before, FileState::Unrecognised { .. })
}

/// The report of `files`, the x86_64 DLL first, summed up from the builds
/// the switch is for.
fn report(files: Vec<FileReport>) -> Report {
    let counted = files
        .iter()
        .enumerate()
        .filter(|(i, f)| !left_alone(*i, f))
        .map(|(_, f)| f.clone())
        .collect();
    Report {
        summary: Report::new(counted).summary,
        files,
    }
}

/// What each build of the DLL holds now, the x86_64 one first.
pub(crate) fn status(files: &Files, signer: &dyn Signer) -> Report {
    report(
        files
            .targets()
            .enumerate()
            .map(|(i, target)| {
                let file = patch::status(target, signer);
                let note = left_alone(i, &file).then(|| LEFT_AS_SHIPPED.to_owned());
                FileReport { note, ..file }
            })
            .collect(),
    )
}

/// Turns the switch on or off. Nothing is written unless every build it is
/// for can take the change.
pub(crate) fn set(files: &Files, on: bool, signer: &dyn Signer) -> Report {
    let now = status(files, signer);
    let refusals: Vec<Option<String>> = files
        .targets()
        .zip(&now.files)
        .enumerate()
        .map(|(i, (target, file))| {
            if left_alone(i, file) {
                None
            } else {
                refusal(target, file, on)
            }
        })
        .collect();
    let stopped = refusals.iter().any(Option::is_some);
    let changed = files
        .targets()
        .zip(now.files)
        .zip(refusals)
        .enumerate()
        .map(|(i, ((target, file), refusal))| {
            if left_alone(i, &file) {
                file
            } else if stopped {
                FileReport {
                    outcome: refusal
                        .map_or(Outcome::Unchanged, |reason| Outcome::Refused { reason }),
                    ..file
                }
            } else if on {
                patch::apply(target, signer)
            } else {
                patch::restore(target, signer)
            }
        })
        .collect();
    report(changed)
}

/// Why `target`, which reads as `file`, cannot take the change; `None`
/// when it can.
fn refusal(target: &Target, file: &FileReport, on: bool) -> Option<String> {
    let path = &target.installed.binary;
    match &file.before {
        FileState::Missing => {
            return Some(format!(
                "it was not found at {}, so nothing was changed.",
                path.display()
            ));
        }
        FileState::Unrecognised { reason } => {
            return Some(format!(
                "{reason}. This build is not supported, so nothing was changed."
            ));
        }
        _ => {}
    }
    // It was read just now; were it gone since, the change itself says so.
    let data = fs::read(path).unwrap_or_default();
    if on {
        patch::keep_refusal(target, data)
    } else {
        patch::original_of(target, data).err()
    }
    .map(|reason| format!("{reason} Nothing was changed."))
}

/// Made-up DLLs of the shape the engine reads, for tests and the sample
/// disk. Each is synthetic: only the code around the sites is real, with
/// every free byte made up.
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

    use super::DLL;
    use super::sites::{self, Build, SECTION};
    use crate::authenticode::sign_pe;
    use crate::fsx::fs;
    use crate::patch::Inspection;
    use crate::pe::testing::{AMD64, ARM64, I386, dll};
    use crate::signing::testing::foreign_identity;

    /// What a byte that may be anything holds in a made-up DLL.
    const FREE: u8 = 0x5A;
    /// The filler between blocks, as compilers leave (`int3`).
    const FILLER: [u8; 16] = [0xcc; 16];

    /// The code of `build`, its blocks apart, each free byte `free`.
    pub(crate) fn code(build: &Build, free: u8) -> Vec<u8> {
        build
            .iter()
            .flat_map(|block| {
                block
                    .code
                    .iter()
                    .map(|&b| u8::try_from(b).unwrap_or(free))
                    .chain(FILLER)
                    .collect::<Vec<u8>>()
            })
            .collect()
    }

    /// A DLL for `machine` holding `code`, signed as CodeWeavers signs its.
    pub(crate) fn signed(machine: u16, code: &[u8]) -> Vec<u8> {
        sign_pe(&dll(machine, &[(SECTION, code)]), foreign_identity()).unwrap()
    }

    /// The x86_64 DLL as shipped.
    pub(crate) fn x86_64() -> Vec<u8> {
        signed(AMD64, &code(&sites::X86_64_27, FREE))
    }

    /// The x86_64 DLL with the changes made in place, as by hand: still
    /// under the signature it shipped with, which no longer fits.
    pub(crate) fn x86_64_changed_in_place() -> Vec<u8> {
        let mut data = x86_64();
        let layouts = sites::x86_64();
        let found = Inspection::of_layouts(data.clone(), &layouts);
        let ranges = found.site_ranges();
        assert_eq!(ranges.len(), layouts[found.layout].len());
        for (range, site) in ranges.into_iter().zip(&layouts[found.layout]) {
            data[range].copy_from_slice(&site.current);
        }
        data
    }

    /// The i386 DLL as shipped.
    pub(crate) fn i386() -> Vec<u8> {
        signed(I386, &code(&sites::I386_27, FREE))
    }

    /// A DLL for `machine` whose code the engine has no shape of.
    pub(crate) fn unknown(machine: u16) -> Vec<u8> {
        signed(machine, &FILLER)
    }

    /// Writes `data` as the DLL of the `arch` build, such as
    /// `x86_64-windows`, into the bundle at `app`.
    pub(crate) fn put(app: &Path, arch: &str, data: &[u8]) {
        let dir = app
            .join(crate::crossover::SHARED_SUPPORT_DIR)
            .join("lib/wine")
            .join(arch);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(DLL), data).unwrap();
    }

    /// Writes the builds CrossOver 27 ships into the bundle at `app`, the
    /// arm64 one only when `arm64`.
    pub(crate) fn put_in(app: &Path, arm64: bool) {
        put(app, "x86_64-windows", &x86_64());
        put(app, "i386-windows", &i386());
        if arm64 {
            put(app, "aarch64-windows", &unknown(ARM64));
        }
    }
}

#[cfg(test)]
mod tests;

//! Fixing in-game videos, for a CrossOver runner's games that give H.264
//! video to the Windows decoder themselves, and for those whose videos or
//! sound are WMV or WMA, which CrossOver has no decoder for.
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
//!    changed. Each other build, i386 and arm64, is changed when present
//!    and known, and one the engine does not know is left as shipped and
//!    reads so without making the rest unsupported.
//! 3. Turning it on changes nothing unless the original of every file can
//!    be kept; turning it off changes nothing unless every changed file can
//!    be put back.
//!
//! For WMV and WMA the switch adds Cuvee's decoder plugin for Wine's
//! GStreamer, which every runner shares, and a line in the runner's
//! `bin/wine` that has GStreamer look in its folder ([`crate::gst_plugin`]).
//!
//! 4. The plugin goes in before the line, and the line comes out before the
//!    plugin, so no launcher names a plugin that is not there.
//! 5. A launcher with no place for the line, a plugin Cuvee did not write,
//!    or an app without its plugin leaves this part as it is, with the
//!    reason, and the DLLs are changed alone.
//! 6. Turning it off takes the plugin out only when no other CrossOver's
//!    launcher, read from disk then, holds the line; one that cannot be
//!    read keeps it.
//! 7. Where the DLLs are changed and the plugin part is not, an earlier
//!    version turned the switch on: it reads as such until turned on again.

pub(crate) mod sites;

use std::path::PathBuf;

use crate::fsx::fs;
use crate::gst_plugin::Plugin;
use crate::patch::{self, Signer, Target};
use crate::reach::Reach;
use crate::report::{FileReport, FileState, Outcome, Report};
use crate::runner::Arch;
use crate::script::{self, Checker, EDITS, GST_PLUGIN_EDIT_INDEX, Script};

/// The DLL that holds Media Foundation's decoders in CrossOver's Wine.
pub(crate) const DLL: &str = "winegstreamer.dll";

/// The note on a build the switch leaves alone while it changes the rest.
const LEFT_AS_SHIPPED: &str = "Not supported yet, left as shipped.";
/// The plugin row's label.
const PLUGIN_LABEL: &str = "WMV and WMA decoder";
/// The note on the plugin when turning off leaves it for other runners.
const KEPT_FOR_OTHERS: &str = "Another CrossOver still uses it, so it stays.";

/// The builds of the DLL in one CrossOver install, and what the switch
/// adds for WMV and WMA.
#[derive(Debug, Clone)]
pub(crate) struct Files {
    pub x86_64: Target,
    /// The other builds present: i386, and arm64, which has no layout yet.
    pub others: Vec<OtherDll>,
    /// The runner's launcher, which gets the plugin's line.
    pub script: Script,
    /// The WMV and WMA decoder plugin, which every runner shares.
    pub plugin: Plugin,
    /// The kinds of bottle the runner has Wine for. The plugin is one
    /// universal file, so each of them loads it.
    pub wines: Vec<Arch>,
}

/// A build of the DLL other than the x86_64 one, with the kind of bottle
/// whose games load it.
#[derive(Debug, Clone)]
pub(crate) struct OtherDll {
    pub kind: Arch,
    pub target: Target,
}

impl Files {
    fn targets(&self) -> impl Iterator<Item = &Target> {
        std::iter::once(&self.x86_64).chain(self.others.iter().map(|b| &b.target))
    }

    /// The kind of bottle each build is for, in the order of `targets`:
    /// the x86_64 one for Intel bottles.
    fn kinds(&self) -> impl Iterator<Item = Arch> {
        std::iter::once(Arch::Intel).chain(self.others.iter().map(|b| b.kind))
    }

    /// Every file written and every kept original or new file, for the
    /// checks that they may be. A build without a layout is never written.
    pub(crate) fn paths(&self) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let (mut existing, mut created): (Vec<PathBuf>, Vec<PathBuf>) = self
            .targets()
            .filter(|t| !t.layouts.is_empty())
            .map(|t| (t.installed.binary.clone(), t.keep.binary.clone()))
            .unzip();
        existing.push(self.script.installed.clone());
        created.push(self.script.keep.clone());
        created.push(self.plugin.installed.clone());
        (existing, created)
    }
}

/// Whether the file at `index` of the DLLs' reports is a build the switch
/// leaves alone: one other than the x86_64 DLL that the engine did not
/// know before it changed anything.
fn left_alone(index: usize, file: &FileReport) -> bool {
    index > 0 && matches!(file.before, FileState::Unrecognised { .. })
}

/// What the runner holds of the plugin: its line, the shared file as this
/// runner sees it, and why either is left alone.
struct PluginPart {
    line: FileState,
    file: FileState,
    /// Why the launcher is not written: a build whose line has no place.
    script_alone: Option<String>,
    /// Why the shared file is not written: not Cuvee's, or no copy of it
    /// in the app.
    file_alone: Option<String>,
}

impl PluginPart {
    fn read(files: &Files, signer: &dyn Signer) -> PluginPart {
        let line = script::status(&files.script, EDITS, GST_PLUGIN_EDIT_INDEX).after;
        let raw = files.plugin.state(signer);
        let script_alone = match &line {
            FileState::Unrecognised { reason, .. } | FileState::AnotherVersion { reason } => {
                Some(reason.clone())
            }
            FileState::Missing => Some(format!(
                "it was not found at {}",
                files.script.installed.display()
            )),
            _ => None,
        };
        let file_alone = match &raw {
            FileState::Unrecognised { reason, .. } => Some(reason.clone()),
            _ if !files.plugin.in_app() => Some(crate::gst_plugin::NOT_IN_APP.to_owned()),
            _ => None,
        };
        // Without the line this runner loads no plugin, whatever another
        // runner put in the shared folder.
        let file = if holds(&line) || file_alone.is_some() {
            raw
        } else {
            FileState::Original
        };
        PluginPart {
            line,
            file,
            script_alone,
            file_alone,
        }
    }

    /// Why the part is not counted in the switch's state; none when it is.
    fn alone(&self) -> Option<&str> {
        self.script_alone.as_deref().or(self.file_alone.as_deref())
    }

    /// The plugin's row and its line's. Where the part is left alone, the
    /// row of what is in the way says why, and only that one.
    fn rows(&self, files: &Files) -> [FileReport; 2] {
        let left = |reason: &String| format!("Left as it is, as {reason}.");
        let line_note = self.script_alone.as_ref().map(left);
        let file_note = match &self.script_alone {
            Some(_) => None,
            None => self.file_alone.as_ref().map(left),
        };
        [
            FileReport {
                label: PLUGIN_LABEL.to_owned(),
                path: files.plugin.installed.clone(),
                before: self.file.clone(),
                after: self.file.clone(),
                outcome: Outcome::Unchanged,
                note: file_note,
            },
            FileReport {
                note: line_note,
                ..script::status(&files.script, EDITS, GST_PLUGIN_EDIT_INDEX)
            },
        ]
    }
}

/// Whether a launcher in `state` holds the plugin's line, in any form.
fn holds(state: &FileState) -> bool {
    matches!(
        state,
        FileState::Patched | FileState::PatchedEarlierIdentity
    )
}

/// Whether a state counts as turned on.
fn on_state(state: &FileState) -> bool {
    matches!(
        state,
        FileState::Patched | FileState::PatchedUnsigned | FileState::PatchedEarlierIdentity
    )
}

/// The report of `dlls`, the x86_64 DLL first, then the plugin's `rows`,
/// summed up from the builds the switch is for and the plugin unless
/// `part` leaves it alone. A plugin part missing where every DLL is
/// changed was turned on by a version without it: an earlier version.
fn report(dlls: Vec<FileReport>, rows: [FileReport; 2], part: &PluginPart) -> Report {
    let mut counted: Vec<FileReport> = dlls
        .iter()
        .enumerate()
        .filter(|(i, f)| !left_alone(*i, f))
        .map(|(_, f)| f.clone())
        .collect();
    if part.alone().is_none() {
        let dlls_on = counted.iter().all(|f| on_state(&f.after));
        counted.extend(rows.iter().map(|row| match row.after {
            FileState::Original if dlls_on => FileReport {
                after: FileState::PatchedEarlierIdentity,
                ..row.clone()
            },
            _ => row.clone(),
        }));
    }
    Report {
        summary: Report::new(counted).summary,
        files: dlls.into_iter().chain(rows).collect(),
    }
}

/// What each build of the DLL holds now, the x86_64 one first, then the
/// plugin and its line.
pub(crate) fn status(files: &Files, signer: &dyn Signer) -> Report {
    view(files, signer).0
}

/// The switch's status, as [`status`] reads it, and what it reaches.
pub(crate) fn view(files: &Files, signer: &dyn Signer) -> (Report, Reach) {
    let dlls = dll_status(files, signer);
    let part = PluginPart::read(files, signer);
    let rows = part.rows(files);
    let report = report(dlls, rows, &part);
    let reach = reach(files, &report, &part);
    (report, reach)
}

fn dll_status(files: &Files, signer: &dyn Signer) -> Vec<FileReport> {
    files
        .targets()
        .enumerate()
        .map(|(i, target)| {
            let file = patch::status(target, signer);
            let note = left_alone(i, &file).then(|| LEFT_AS_SHIPPED.to_owned());
            FileReport { note, ..file }
        })
        .collect()
}

/// What the switch reaches: each kind of bottle a build it changes is for,
/// from `report`, its status, and every kind the runner has Wine for when
/// it counts the plugin `part`. A build or plugin it leaves as it is
/// reaches nothing.
fn reach(files: &Files, report: &Report, part: &PluginPart) -> Reach {
    let changed = files
        .kinds()
        .zip(&report.files)
        .enumerate()
        .filter(|(i, (_, file))| !left_alone(*i, file))
        .map(|(_, (kind, _))| kind);
    let plugin = match part.alone() {
        None => files.wines.as_slice(),
        Some(_) => &[],
    };
    Reach::of(&report.summary, changed.chain(plugin.iter().copied()), None)
}

/// Turns the switch on or off. Nothing is written unless every build it is
/// for, and the launcher, can take the change. `others_hold` says whether
/// another CrossOver's launcher holds the plugin's line, read when the
/// plugin would go; an error keeps it.
pub(crate) fn set(
    files: &Files,
    on: bool,
    signer: &dyn Signer,
    checker: &dyn Checker,
    others_hold: &dyn Fn() -> Result<bool, String>,
) -> Report {
    let dlls = dll_status(files, signer);
    let part = PluginPart::read(files, signer);
    let mut refusals: Vec<Option<String>> = files
        .targets()
        .zip(&dlls)
        .enumerate()
        .map(|(i, (target, file))| {
            if left_alone(i, file) {
                None
            } else {
                refusal(target, file, on)
            }
        })
        .collect();
    let line_refusal = line_refusal(files, &part, on);
    refusals.push(line_refusal.clone());
    let stopped = refusals.iter().any(Option::is_some);
    let changed: Vec<FileReport> = files
        .targets()
        .zip(dlls)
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
    let (file_outcome, line_outcome, file_note) = if stopped {
        (
            Outcome::Unchanged,
            line_refusal.map_or(Outcome::Unchanged, |reason| Outcome::Refused { reason }),
            None,
        )
    } else {
        change_plugin(files, &part, on, signer, checker, others_hold)
    };
    let after = PluginPart::read(files, signer);
    let [mut file_row, mut line_row] = after.rows(files);
    // A run's rows say only what the run did: why a part is left alone is
    // the status's to say, under the switch, and a refusal gives it already.
    file_row.before = part.file.clone();
    file_row.outcome = file_outcome;
    file_row.note = file_note;
    line_row.before = part.line.clone();
    line_row.outcome = line_outcome;
    line_row.note = None;
    report(changed, [file_row, line_row], &after)
}

/// Why the launcher cannot take the change; `None` when it can, or when
/// the switch leaves it alone.
fn line_refusal(files: &Files, part: &PluginPart, on: bool) -> Option<String> {
    if part.script_alone.is_some() {
        return None;
    }
    if on {
        if part.file_alone.is_some() {
            return None;
        }
        script::keep_refusal(&files.script, EDITS, GST_PLUGIN_EDIT_INDEX)
    } else if holds(&part.line) {
        script::restorable(&files.script, EDITS).err()
    } else {
        None
    }
    .map(|reason| format!("{reason} Nothing was changed."))
}

/// Adds the plugin and then its line, or takes the line out and then the
/// plugin when no other runner uses it. What came of the file, of the
/// line, and a note on the file.
fn change_plugin(
    files: &Files,
    part: &PluginPart,
    on: bool,
    signer: &dyn Signer,
    checker: &dyn Checker,
    others_hold: &dyn Fn() -> Result<bool, String>,
) -> (Outcome, Outcome, Option<String>) {
    // Turning on, a part left alone is one the person asked for and did not
    // get, so it reads as refused; turning off, there is nothing to undo.
    let left = |reason: &str| Outcome::Refused {
        reason: format!("{reason}. It was left as it is."),
    };
    if let Some(reason) = &part.script_alone {
        let line = if on { left(reason) } else { Outcome::Unchanged };
        return (Outcome::Unchanged, line, None);
    }
    let set_line =
        |on| script::set(&files.script, EDITS, GST_PLUGIN_EDIT_INDEX, on, checker).outcome;
    if on {
        if let Some(reason) = &part.file_alone {
            return (left(reason), Outcome::Unchanged, None);
        }
        let file = if files.plugin.state(signer) == FileState::Patched {
            Outcome::Unchanged
        } else {
            files.plugin.install(signer)
        };
        // A launcher naming a plugin that is not there would read as on.
        let line = match file {
            Outcome::Patched | Outcome::Unchanged => set_line(true),
            _ => Outcome::Unchanged,
        };
        return (file, line, None);
    }
    let line = set_line(false);
    if !matches!(line, Outcome::Removed | Outcome::Unchanged) || part.file_alone.is_some() {
        return (Outcome::Unchanged, line, None);
    }
    match others_hold() {
        Ok(false) => (files.plugin.remove(), line, None),
        Ok(true) => (Outcome::Unchanged, line, Some(KEPT_FOR_OTHERS.to_owned())),
        Err(why) => (Outcome::Unchanged, line, Some(format!("Kept, as {why}."))),
    }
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
        FileState::Unrecognised { reason, .. } => {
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
    use super::sites::{self, Arm64Block, Arm64Build, Build, SECTION};
    use crate::authenticode::sign_pe;
    use crate::fsx::fs;
    use crate::patch::Inspection;
    use crate::pe::ARM64X_SECTION;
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

    /// The code of one arm64 block, the bits a build may change in each
    /// word all `free`.
    pub(crate) fn arm64_block(block: &Arm64Block, free: u8) -> Vec<u8> {
        let free = u32::from_ne_bytes([free; 4]);
        block
            .code
            .iter()
            .flat_map(|&(word, keep)| ((word & keep) | (free & !keep)).to_le_bytes())
            .collect()
    }

    /// The code of the arm64 `build`, its blocks apart, as [`arm64_block`].
    pub(crate) fn arm64_code(build: &Arm64Build, free: u8) -> Vec<u8> {
        build
            .iter()
            .flat_map(|block| [arm64_block(block, free), FILLER.to_vec()].concat())
            .collect()
    }

    /// A DLL for `machine` holding `code`; an arm64 one is ARM64X, as
    /// CodeWeavers builds its.
    pub(crate) fn image(machine: u16, code: &[u8]) -> Vec<u8> {
        if machine == ARM64 {
            dll(machine, &[(SECTION, code), (ARM64X_SECTION, &FILLER)])
        } else {
            dll(machine, &[(SECTION, code)])
        }
    }

    /// A DLL for `machine` holding `code`, signed as CodeWeavers signs its.
    pub(crate) fn signed(machine: u16, code: &[u8]) -> Vec<u8> {
        sign_pe(&image(machine, code), foreign_identity()).unwrap()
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

    /// The arm64 DLL as shipped.
    pub(crate) fn arm64() -> Vec<u8> {
        signed(ARM64, &arm64_code(&sites::ARM64_27, FREE))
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
            put(app, "aarch64-windows", &self::arm64());
        }
    }
}

#[cfg(test)]
mod tests;

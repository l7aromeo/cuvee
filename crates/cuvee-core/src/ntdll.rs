//! Wine's `ntdll.so` in CrossOver, the x86_64 one Intel bottles run and the
//! arm64 one Arm bottles run, which four switches edit. Hiding WINELOADER
//! renames one string (see `wineloader`). Filling in CPU features (see
//! `rosetta_cpu`), keeping more compiled shaders (see `shader_cache`) and
//! fixing ray tracing crashes (see `ray_tracing`) share a load command for
//! Cuvee's library, and the first also rewrites two places in the x86_64
//! file's `NtGetContextThread`.
//!
//! As with the launcher script (see `script`), the file is read as its
//! original plus the edits found, and every write builds it again from one
//! kept original with each wanted edit, so turning one switch on or off
//! never touches the other's bytes.
//!
//! The rules, each tested in `ntdll::tests`:
//!
//! 1. Each edit is judged on its own. One the engine cannot place in this
//!    build is unsupported there, and the others are read and written as
//!    usual. The load command alone is whole: which switch asked for it is
//!    in the settings file beside the library, not here.
//! 2. The original is the file with every edit found undone. It is kept
//!    only from a file holding no edit, and a kept file is used only when
//!    it is that original, its signature aside.
//! 3. Turning an edit off needs the kept original. With no edit left, the
//!    kept file goes back as it is, the vendor's signature with it.
//! 4. Any other write is signed ad hoc as a copy beside the file, checked
//!    and renamed over it, so the file is never in place unsigned.
//! 5. The load command goes only into the zeroed room after the load
//!    commands, which must hold it whole, and only into a file that is
//!    signed already, so signing it again needs no room of its own.

use std::path::{Path, PathBuf};

use crate::fsx::{self, fs};
use crate::macho::{self, HEADER_LEN, Image, LC_CODE_SIGNATURE, read_u32};
use crate::patch::{Inspection, REDONE_FROM_INSTALLED, Signer};
use crate::report::{FileReport, FileState, Outcome};
use crate::rosetta_cpu::sites::{self, Found, Layout};
use crate::runner::Arch;

/// The library's name in the x86_64 file's load command: beside `ntdll.so`,
/// wherever the runner is.
const INTEL_LIBRARY: &str = "@loader_path/cuvee.dylib";
/// The library's name in the arm64 file's. CrossOver 27.0.0.41428 leaves
/// 40 bytes after that file's load commands, which a name of more than 15
/// characters would not fit.
const ARM_LIBRARY: &str = "@loader_path/cv";

/// The name `ntdll.so` of `arch` loads Cuvee's library by, which is also
/// the library's own.
pub(crate) fn library_name(arch: Arch) -> &'static str {
    match arch {
        Arch::Intel => INTEL_LIBRARY,
        Arch::Arm => ARM_LIBRARY,
    }
}

/// The processor a Mach-O header names for `arch`.
pub(crate) fn cpu_type(arch: Arch) -> u32 {
    match arch {
        Arch::Intel => macho::CPU_TYPE_X86_64,
        Arch::Arm => macho::CPU_TYPE_ARM64,
    }
}

/// A weak load: dyld starts Wine without the library when it is missing,
/// so a removed `cuvee.dylib` costs its features, never every bottle.
const LC_LOAD_WEAK_DYLIB: u32 = 0x8000_0018;
/// A strong load, which Cuvee never writes; one naming the library is
/// read as someone else's edit.
const LC_LOAD_DYLIB: u32 = 0xC;
/// A dylib_command before its name: cmd, cmdsize, name offset, timestamp,
/// current and compatibility version.
const DYLIB_COMMAND_LEN: usize = 24;
/// Load commands of a 64-bit image are 8-byte aligned.
const COMMAND_ALIGN: usize = 8;
/// The timestamp ld writes into the dylib commands it makes.
const LINKER_TIMESTAMP: u32 = 2;
/// No version is asked of the library: it is Cuvee's own, matched by the
/// engine, not by dyld.
const ANY_VERSION: u32 = 0;
/// Offsets of `ncmds` and `sizeofcmds` in a Mach-O header.
const NCMDS: usize = 16;
const SIZEOFCMDS: usize = 20;
/// The identifier ad hoc signing gives the file, as CrossOver's has it.
const IDENTIFIER: &str = "ntdll";

/// The reason a build without room for the load command is unsupported,
/// as a clause the app makes a sentence of.
pub(crate) const NO_ROOM: &str = "it has no room for the library's load command";
/// The reason a build whose `NtGetContextThread` holds no known shape is
/// unsupported, as a clause.
pub(crate) const UNKNOWN_CONTEXT_CODE: &str = "its NtGetContextThread is not one Cuvee knows";
/// The reason an arm64 file has no CPU part, as a clause.
const NOT_UNDER_ROSETTA: &str = "only Intel bottles run under Rosetta";
/// The reason a switch cannot turn on in a file that holds another's
/// edit with no original kept: it could never turn off again, since that
/// needs the original. Cuvee keeps one before any edit of its own, so such
/// a file was changed some other way.
pub(crate) const NOT_KEPT: &str =
    "it was changed without its original being kept, so this switch could not be turned off again";
/// The reason a build that is not signed is unsupported: signing it after
/// the load command would need room for one more.
const NOT_SIGNED: &str = "it is not signed, so signing it again would need room it lacks";

/// The edits a switch makes in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    /// `WINELOADER` renamed `XINELOADER`.
    Wineloader,
    /// The load command for Cuvee's library.
    Library,
    /// The two `NtGetContextThread` sites, which need the library loaded.
    CpuFeatures,
}

/// One part to have on or off.
pub(crate) type Change = (Part, bool);

/// Which parts a file is to hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Edits {
    wineloader: bool,
    library: bool,
    cpu: bool,
}

impl Edits {
    fn with(mut self, (part, on): Change) -> Edits {
        match part {
            Part::Wineloader => self.wineloader = on,
            Part::Library => self.library = on,
            Part::CpuFeatures => self.cpu = on,
        }
        self
    }
}

/// The file in one install, with where its original is kept: one place
/// for every switch, where a WINELOADER switch of any version keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ntdll {
    /// The bottles whose Wine it is part of.
    pub arch: Arch,
    pub label: String,
    pub installed: PathBuf,
    pub keep: PathBuf,
}

/// What one part holds in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Held {
    Absent,
    Present,
    /// Some of the part's edits and not others.
    Mixed,
    /// The part cannot be placed in this build: the reason as a clause,
    /// what was found, for the Log, and the patch site no known build was
    /// found at, where that is why.
    Unknown {
        reason: String,
        detail: String,
        site: Option<String>,
    },
}

/// A file read against every part.
#[derive(Debug, Clone)]
struct Reading {
    arch: Arch,
    data: Vec<u8>,
    /// `data` with every edit found undone.
    original: Vec<u8>,
    wineloader: Held,
    /// Where the WINELOADER entry is, when found.
    wineloader_at: Option<usize>,
    /// Whether it loads Cuvee's library.
    loads: bool,
    /// Whether it can take the load command, or holds it.
    library: Held,
    /// The CPU sites alone, whether or not the library is loaded.
    sites: Held,
    /// The CPU sites, when one layout holds them, with that layout.
    cpu_sites: Option<(Layout, Vec<Found>)>,
}

impl Reading {
    fn of(data: Vec<u8>, arch: Arch) -> Result<Reading, String> {
        Image::parse(&data)?;
        if read_u32(&data, 4) != Some(cpu_type(arch)) {
            return Err(format!(
                "it is not an {} binary",
                macho::cpu_name(cpu_type(arch))
            ));
        }
        let commands = commands(&data)?;
        let name = library_name(arch);
        let ours: Vec<&Command> = commands
            .iter()
            .filter(|c| matches!(c.cmd, LC_LOAD_DYLIB | LC_LOAD_WEAK_DYLIB) && c.names(&data, name))
            .collect();
        let command = library_command(arch);
        let (mut original, loads) = match ours.as_slice() {
            [] => (data.clone(), false),
            [one]
                if commands.last().is_some_and(|last| last.at == one.at)
                    && data.get(one.at..one.at + one.size) == Some(command.as_slice()) =>
            {
                (without_last_command(&data, one), true)
            }
            _ => return Err("it loads Cuvee's library in a way Cuvee never writes".into()),
        };

        let wineloader_sites = crate::wineloader::ntdll();
        let inspection = Inspection::of(original.clone(), &wineloader_sites);
        let (wineloader, wineloader_at) = match &inspection.state {
            FileState::Unrecognised { reason, site } => (
                Held::Unknown {
                    reason: reason.clone(),
                    detail: String::new(),
                    site: site.clone(),
                },
                None,
            ),
            state => (
                if *state == FileState::Patched {
                    Held::Present
                } else {
                    Held::Absent
                },
                inspection.site_ranges().first().map(|r| r.start),
            ),
        };
        if let (Held::Present, Some(at), Some(site)) =
            (&wineloader, wineloader_at, wineloader_sites.first())
        {
            undo_rename(&mut original, at, site);
        }

        let (sites, cpu_sites) = match arch {
            Arch::Intel => read_cpu_sites(&mut original),
            Arch::Arm => (
                Held::Unknown {
                    reason: NOT_UNDER_ROSETTA.into(),
                    detail: String::new(),
                    site: None,
                },
                None,
            ),
        };
        let library = if loads {
            Held::Present
        } else {
            match room_refusal(&original, arch) {
                Some((reason, detail)) => Held::Unknown {
                    reason,
                    detail,
                    site: None,
                },
                None => Held::Absent,
            }
        };
        Ok(Reading {
            arch,
            data,
            original,
            wineloader,
            wineloader_at,
            loads,
            library,
            sites,
            cpu_sites,
        })
    }

    /// What the file holds of `part`. The CPU part is its sites with the
    /// library loaded: without it they are only some of the edits, and a
    /// build that cannot take the load command does not support the part,
    /// though its code is known.
    fn held(&self, part: Part) -> Held {
        match part {
            Part::Wineloader => self.wineloader.clone(),
            Part::Library => self.library.clone(),
            Part::CpuFeatures => match (&self.sites, &self.library) {
                (Held::Present, library) if *library != Held::Present => Held::Mixed,
                (Held::Absent, Held::Unknown { .. }) => self.library.clone(),
                (sites, _) => sites.clone(),
            },
        }
    }

    /// Whether the file holds any edit.
    fn edited(&self) -> bool {
        self.data != self.original
    }

    /// The parts the file holds; `None` with only one of the CPU sites
    /// rewritten, which no choice of parts writes.
    fn edits(&self) -> Option<Edits> {
        (self.sites != Held::Mixed).then(|| Edits {
            wineloader: self.wineloader == Held::Present,
            library: self.loads,
            cpu: self.sites == Held::Present,
        })
    }

    /// `base`, this build's original, with the parts `edits` names.
    fn render(&self, base: &[u8], edits: Edits) -> Result<Vec<u8>, String> {
        let mut out = base.to_vec();
        if edits.wineloader {
            let site = crate::wineloader::ntdll();
            let (Some(at), Some(site)) = (self.wineloader_at, site.first()) else {
                return Err("the WINELOADER entry was not found".into());
            };
            out[at..at + site.current.len()].copy_from_slice(&site.current);
        }
        if edits.cpu {
            let Some((layout, found)) = &self.cpu_sites else {
                return Err(UNKNOWN_CONTEXT_CODE.into());
            };
            for (site, f) in layout.sites.iter().zip(found) {
                let range = f.offset..f.offset + site.len();
                let patched = out
                    .get(range.clone())
                    .and_then(|bytes| site.form.patch(bytes))
                    .ok_or("a site no longer holds its original bytes")?;
                out[range].copy_from_slice(&patched);
            }
        }
        if edits.library {
            out = with_library(&out, self.arch)?;
        }
        Ok(out)
    }
}

/// What `original`, a file with no load of the library, holds of the CPU
/// sites, each rewritten one put back in it.
fn read_cpu_sites(original: &mut [u8]) -> (Held, Option<(Layout, Vec<Found>)>) {
    let (layout, found) = match find_cpu_sites(original) {
        Ok(found) => found,
        Err(detail) => {
            return (
                Held::Unknown {
                    reason: UNKNOWN_CONTEXT_CODE.into(),
                    detail,
                    site: None,
                },
                None,
            );
        }
    };
    let patched = found.iter().filter(|f| f.patched).count();
    let held = if patched == 0 {
        Held::Absent
    } else if patched == found.len() {
        Held::Present
    } else {
        Held::Mixed
    };
    for (site, f) in layout.sites.iter().zip(&found) {
        let range = f.offset..f.offset + site.len();
        if let Some(bytes) = original.get(range.clone())
            && f.patched
            && let Some(back) = site.form.unpatch(bytes)
        {
            original[range].copy_from_slice(&back);
        }
    }
    (held, Some((layout, found)))
}

/// Puts the vendor's name back where the WINELOADER switch renamed it.
fn undo_rename(data: &mut [u8], at: usize, site: &crate::patch::Site) {
    let len = site.current.len();
    if let Some(bytes) = data.get_mut(at..at + len) {
        bytes.copy_from_slice(crate::wineloader::NAME);
    }
}

/// The one layout whose sites `data` holds, in either form, with them.
fn find_cpu_sites(data: &[u8]) -> Result<(Layout, Vec<Found>), String> {
    let image = Image::parse(data)?;
    let code = image
        .section("__TEXT", "__text")
        .ok_or("the file has no __TEXT,__text section")?;
    let text = code.file_range();
    let start = text.start;
    let text_bytes = data.get(text).unwrap_or_default();
    let mut known = Vec::new();
    let mut misses = Vec::new();
    for layout in sites::layouts() {
        let found = layout
            .find(text_bytes, start)
            .and_then(|found| calls_land(data, code, &layout, &found).map(|()| found));
        match found {
            Ok(found) => known.push((layout, found)),
            Err(why) => misses.push(format!("{}: {why}", layout.name)),
        }
    }
    match known.len() {
        1 => Ok(known.remove(0)),
        0 => Err(misses.join("; ")),
        _ => Err("its code fits more than one build Cuvee knows".into()),
    }
}

/// The function the copied debug registers come from, which every call a
/// site makes must reach.
const NT_CURRENT_TEB: &str = "_NtCurrentTeb";

/// Whether every call in `layout`'s sites, `found` in `data`, reaches
/// `NtCurrentTeb`; says which does not.
fn calls_land(
    data: &[u8],
    code: &macho::Section,
    layout: &Layout,
    found: &[Found],
) -> Result<(), String> {
    for (site, at) in layout.sites.iter().zip(found) {
        let bytes = data
            .get(at.offset..at.offset + site.len())
            .unwrap_or_default();
        let Some(reach) = site.form.reach(bytes) else {
            continue;
        };
        let teb = macho::symbol_address(data, NT_CURRENT_TEB)?
            .ok_or("the file defines no NtCurrentTeb for its calls to reach")?;
        // Addresses and file offsets differ by the same amount throughout
        // the section that holds the code.
        let target =
            i128::from(code.addr) + at.offset as i128 - i128::from(code.offset) + i128::from(reach);
        if target != i128::from(teb) {
            return Err(format!(
                "{} calls something other than NtCurrentTeb",
                site.label
            ));
        }
    }
    Ok(())
}

/// One load command: where it is, its type and size.
#[derive(Debug, Clone)]
struct Command {
    at: usize,
    cmd: u32,
    size: usize,
}

impl Command {
    /// Whether this dylib command names `library`.
    fn names(&self, data: &[u8], library: &str) -> bool {
        let Some(offset) = read_u32(data, self.at + 8) else {
            return false;
        };
        let start = self.at + offset as usize;
        let end = self.at + self.size;
        data.get(start..end).is_some_and(|name| {
            let len = name.iter().position(|&b| b == 0).unwrap_or(name.len());
            &name[..len] == library.as_bytes()
        })
    }
}

/// Every load command of `data`, a thin image [`Image::parse`] read.
fn commands(data: &[u8]) -> Result<Vec<Command>, String> {
    let truncated = || "the Mach-O load commands are truncated".to_owned();
    let count = read_u32(data, NCMDS).ok_or_else(truncated)?;
    let mut at = HEADER_LEN;
    let mut out = Vec::new();
    for _ in 0..count {
        let cmd = read_u32(data, at).ok_or_else(truncated)?;
        let size = read_u32(data, at + 4).ok_or_else(truncated)? as usize;
        out.push(Command { at, cmd, size });
        at += size;
    }
    Ok(out)
}

/// The weak load of `arch`'s library, padded to its alignment.
fn library_command(arch: Arch) -> Vec<u8> {
    dylib_command(LC_LOAD_WEAK_DYLIB, library_name(arch))
}

/// A dylib command of type `cmd` naming `name`, as ld writes them: the
/// name after the fixed fields, ended and padded with zeros.
pub(crate) fn dylib_command(cmd: u32, name: &str) -> Vec<u8> {
    let size = (DYLIB_COMMAND_LEN + name.len() + 1).next_multiple_of(COMMAND_ALIGN);
    let mut command = Vec::with_capacity(size);
    for value in [
        cmd,
        u32::try_from(size).unwrap_or(u32::MAX),
        u32::try_from(DYLIB_COMMAND_LEN).unwrap_or(u32::MAX),
        LINKER_TIMESTAMP,
        ANY_VERSION,
        ANY_VERSION,
    ] {
        command.extend(value.to_le_bytes());
    }
    command.extend(name.as_bytes());
    command.resize(size, 0);
    command
}

/// The header's command count and size, written back.
fn set_counts(data: &mut [u8], count: u32, size: u32) {
    data[NCMDS..NCMDS + 4].copy_from_slice(&count.to_le_bytes());
    data[SIZEOFCMDS..SIZEOFCMDS + 4].copy_from_slice(&size.to_le_bytes());
}

fn counts(data: &[u8]) -> (u32, u32) {
    (
        read_u32(data, NCMDS).unwrap_or_default(),
        read_u32(data, SIZEOFCMDS).unwrap_or_default(),
    )
}

/// `data` without its last command, `last`, which is zeroed: the room it
/// took as the linker left it.
fn without_last_command(data: &[u8], last: &Command) -> Vec<u8> {
    let mut out = data.to_vec();
    out[last.at..last.at + last.size].fill(0);
    let (count, size) = counts(data);
    let taken = u32::try_from(last.size).unwrap_or(u32::MAX);
    set_counts(
        &mut out,
        count.saturating_sub(1),
        size.saturating_sub(taken),
    );
    out
}

/// `data`, which does not load it yet, with the load command of `arch`'s
/// library after its last.
fn with_library(data: &[u8], arch: Arch) -> Result<Vec<u8>, String> {
    if let Some((reason, detail)) = room_refusal(data, arch) {
        return Err(format!("{reason} ({detail})"));
    }
    let command = library_command(arch);
    let (count, size) = counts(data);
    let end = HEADER_LEN + size as usize;
    let mut out = data.to_vec();
    out[end..end + command.len()].copy_from_slice(&command);
    let added = u32::try_from(command.len()).unwrap_or(u32::MAX);
    set_counts(&mut out, count + 1, size + added);
    Ok(out)
}

/// Why `data`, an original, cannot take the load command of `arch`'s
/// library, as a clause and what was found; `None` when it can.
fn room_refusal(data: &[u8], arch: Arch) -> Option<(String, String)> {
    let image = Image::parse(data).ok()?;
    let commands = commands(data).ok()?;
    if !commands.iter().any(|c| c.cmd == LC_CODE_SIGNATURE) {
        return Some((NOT_SIGNED.into(), "it has no code signature command".into()));
    }
    let end = HEADER_LEN + counts(data).1 as usize;
    // The room ends at the first byte of any section in the file.
    let first = image
        .sections
        .iter()
        .map(|s| s.file_range())
        .filter(|r| !r.is_empty())
        .map(|r| r.start)
        .min()
        .unwrap_or(data.len());
    let need = library_command(arch).len();
    let room = first.saturating_sub(end);
    let zero = data
        .get(end..first)
        .is_some_and(|r| r.iter().all(|&b| b == 0));
    if room < need {
        Some((
            NO_ROOM.into(),
            format!("the command needs {need} bytes after the load commands, and there are {room}"),
        ))
    } else if !zero {
        Some((
            NO_ROOM.into(),
            format!("the {room} bytes after the load commands are not all zero"),
        ))
    } else {
        None
    }
}

/// What the kept file is, against the installed file's original.
enum Kept {
    Nothing,
    /// Edited bytes: no original, so this build's replaces it.
    Edited,
    /// This build's original.
    Original(Vec<u8>),
    /// A file that is not this build's original and must not be lost:
    /// why, as a sentence.
    InTheWay(String),
}

impl Ntdll {
    fn read(&self, path: &Path) -> Result<Option<Reading>, String> {
        if !path.exists() {
            return Ok(None);
        }
        let data =
            fs::read(path).map_err(|e| format!("{} could not be read: {e}", path.display()))?;
        Reading::of(data, self.arch).map(Some)
    }

    fn kept(&self, installed: &Reading) -> Result<Kept, String> {
        let path = self.keep.display();
        let in_the_way = |what: &str| {
            Kept::InTheWay(format!(
                "{path} {what}, which must not be lost. Move it elsewhere, then try again."
            ))
        };
        if !self.keep.exists() {
            return Ok(Kept::Nothing);
        }
        let data = fs::read(&self.keep).map_err(|e| format!("{path} could not be read: {e}"))?;
        let kept = match Reading::of(data, self.arch) {
            Ok(kept) => kept,
            Err(reason) => {
                return Ok(in_the_way(&format!(
                    "is no build Cuvee knows ({reason}) and may be another build's original"
                )));
            }
        };
        if kept.edited() {
            return Ok(Kept::Edited);
        }
        // A file whose signature was removed is still this build: the
        // comparison sets the signature command aside.
        Ok(
            match macho::same_build_masked(&kept.data, &installed.original, &[], &[]) {
                Ok(()) => Kept::Original(kept.data),
                Err(_) => in_the_way("holds the original of another build"),
            },
        )
    }

    fn report(&self, before: FileState, after: FileState, outcome: Outcome) -> FileReport {
        FileReport {
            label: self.label.clone(),
            path: self.installed.clone(),
            before,
            after,
            outcome,
            note: None,
        }
    }

    fn state(&self, part: Part, signer: &dyn Signer) -> (FileState, Option<String>) {
        let look = self.look(part, signer);
        (look.state, look.note)
    }

    /// What the file holds of `part`, and of the library and the CPU sites
    /// whatever `part` is: all of it from one read, as the file is large.
    pub(crate) fn look(&self, part: Part, signer: &dyn Signer) -> Look {
        let reading = self.read(&self.installed);
        let (loads, cpu_sites) = match &reading {
            Ok(Some(reading)) => (
                reading.loads,
                matches!(reading.sites, Held::Present | Held::Mixed),
            ),
            _ => (false, false),
        };
        let (state, note) = match reading {
            Ok(None) => (FileState::Missing, None),
            Ok(Some(reading)) => match reading.held(part) {
                Held::Absent if reading.edited() && !self.has_original(&reading) => {
                    (FileState::unrecognised(NOT_KEPT.into()), None)
                }
                Held::Absent => (FileState::Original, None),
                Held::Present => (
                    if signer.verify(&self.installed).is_ok() {
                        FileState::Patched
                    } else {
                        FileState::PatchedUnsigned
                    },
                    None,
                ),
                Held::Mixed => (FileState::PartlyPatched, None),
                Held::Unknown {
                    reason,
                    detail,
                    site,
                } => (
                    FileState::Unrecognised {
                        reason: reason.clone(),
                        site: site.clone(),
                    },
                    (!detail.is_empty()).then(|| detail.clone()),
                ),
            },
            Err(reason) => (FileState::unrecognised(reason), None),
        };
        Look {
            state,
            note,
            loads,
            cpu_sites,
        }
    }

    /// Whether this build's original is kept, for `installed` to go back to.
    fn has_original(&self, installed: &Reading) -> bool {
        matches!(self.kept(installed), Ok(Kept::Original(_)))
    }

    /// What the file holds of `part`.
    pub(crate) fn status(&self, part: Part, signer: &dyn Signer) -> FileReport {
        let (state, note) = self.state(part, signer);
        FileReport {
            note,
            ..self.report(state.clone(), state, Outcome::Unchanged)
        }
    }

    /// Why making `changes` would be refused, as a sentence; `None` when
    /// it would go ahead or has nothing to do.
    pub(crate) fn refusal(&self, changes: &[Change], signer: &dyn Signer) -> Option<String> {
        match self.plan(changes, signer) {
            Plan::Refuse(reason) => Some(reason),
            Plan::Nothing | Plan::Write { .. } | Plan::Failed(_) => None,
        }
    }

    fn plan(&self, changes: &[Change], signer: &dyn Signer) -> Plan {
        let installed = match self.read(&self.installed) {
            Ok(Some(reading)) => reading,
            Ok(None) => return Plan::Nothing,
            Err(reason) => return Plan::unsupported(&reason),
        };
        // A part that cannot be placed here is off already.
        let unplaced = changes
            .iter()
            .find_map(|&(part, on)| match installed.held(part) {
                Held::Unknown { reason, .. } if on => Some(reason),
                _ => None,
            });
        if let Some(reason) = unplaced {
            return Plan::unsupported(&reason);
        }
        let due = |&(part, on): &Change| match installed.held(part) {
            Held::Present => !on || signer.verify(&self.installed).is_err(),
            Held::Absent => on,
            Held::Mixed => true,
            Held::Unknown { .. } => false,
        };
        if !changes.iter().any(due) {
            return Plan::Nothing;
        }
        let now = match installed.edits() {
            Some(edits) => edits,
            // Setting the CPU part itself makes it whole either way.
            None if changes.iter().any(|(part, _)| *part == Part::CpuFeatures) => Edits {
                wineloader: installed.wineloader == Held::Present,
                library: installed.loads,
                cpu: false,
            },
            None => {
                return Plan::Refuse(format!(
                    "{} holds only part of filling in CPU features. Turn that switch on or off first; nothing was changed.",
                    self.label
                ));
            }
        };
        let edits = changes.iter().copied().fold(now, Edits::with);
        let kept = match self.kept(&installed) {
            Ok(kept) => kept,
            Err(reason) => return Plan::Failed(reason),
        };
        let removes = changes
            .iter()
            .any(|&(part, on)| !on && matches!(installed.held(part), Held::Present | Held::Mixed));
        let adds = changes
            .iter()
            .any(|&(part, on)| on && installed.held(part) == Held::Absent);
        let (base, keep, note) = match kept {
            Kept::Original(data) => (data, false, None),
            Kept::InTheWay(reason) => {
                return Plan::Refuse(format!("{reason} Nothing was changed."));
            }
            Kept::Nothing | Kept::Edited if !installed.edited() => {
                (installed.data.clone(), true, None)
            }
            Kept::Nothing | Kept::Edited if removes => {
                return Plan::Refuse(
                    "No original of this file was kept. Reinstalling the app brings it back. Nothing was changed."
                        .into(),
                );
            }
            // Adding an edit to a file whose original is lost could never be
            // undone; signing the same edits again changes nothing of that.
            Kept::Nothing | Kept::Edited if adds => return Plan::unsupported(NOT_KEPT),
            Kept::Nothing | Kept::Edited => (
                installed.original.clone(),
                false,
                Some(REDONE_FROM_INSTALLED.to_owned()),
            ),
        };
        let bytes = if edits == Edits::default() {
            None
        } else {
            match installed.render(&base, edits) {
                Ok(bytes) => Some(bytes),
                Err(reason) => return Plan::Refuse(format!("{reason}; nothing was changed.")),
            }
        };
        Plan::Write {
            installed: Box::new(installed),
            base,
            keep,
            bytes,
            note,
        }
    }

    /// Makes `changes` in one write, building the file again from its
    /// original with every other part as it is. The report is about
    /// `part`.
    pub(crate) fn set(&self, part: Part, changes: &[Change], signer: &dyn Signer) -> FileReport {
        let (before, _) = self.state(part, signer);
        let mut note = None;
        let outcome = match self.plan(changes, signer) {
            Plan::Nothing => Outcome::Unchanged,
            Plan::Refuse(reason) => Outcome::Refused { reason },
            Plan::Failed(reason) => Outcome::Failed { reason },
            Plan::Write {
                installed,
                base,
                keep,
                bytes,
                note: written,
            } => {
                let on = changes.iter().any(|&(_, on)| on);
                let outcome = self.write(&installed, &base, keep, bytes, on, signer);
                // It says how the file was made, so only of one written.
                if outcome == Outcome::Patched {
                    note = written;
                }
                outcome
            }
        };
        let (after, detail) = self.state(part, signer);
        FileReport {
            note: note.or(detail),
            ..self.report(before, after, outcome)
        }
    }

    fn write(
        &self,
        installed: &Reading,
        base: &[u8],
        keep: bool,
        bytes: Option<Vec<u8>>,
        on: bool,
        signer: &dyn Signer,
    ) -> Outcome {
        let failed = |reason: String| Outcome::Failed { reason };
        if keep && let Err(reason) = self.keep_original(&installed.data) {
            return failed(reason);
        }
        let Some(bytes) = bytes else {
            // No edit left: the kept original goes back as it is.
            return match fsx::write_atomically(&self.installed, base, None) {
                Ok(()) => Outcome::Restored {
                    signature_verified: signer.verify(&self.installed).is_ok(),
                },
                Err(e) => failed(format!("{e}; nothing was changed")),
            };
        };
        let copy = fsx::temp_path(&self.installed);
        let signed = (|| -> Result<(), String> {
            let permissions = fs::metadata(&self.installed)
                .map_err(|e| e.to_string())?
                .permissions();
            fsx::write_new(&copy, &bytes, Some(permissions)).map_err(|e| e.to_string())?;
            signer.sign(&copy, Some(IDENTIFIER))?;
            signer.verify(&copy)?;
            fsx::rename(&copy, &self.installed).map_err(|e| e.to_string())
        })();
        match signed {
            Ok(()) if on => Outcome::Patched,
            Ok(()) => Outcome::Restored {
                signature_verified: true,
            },
            Err(why) => {
                let _ = fs::remove_file(&copy);
                failed(format!(
                    "it could not be signed ({why}), so it was left as it was"
                ))
            }
        }
    }

    fn keep_original(&self, data: &[u8]) -> Result<(), String> {
        let permissions = fs::metadata(&self.installed)
            .map_err(|e| e.to_string())?
            .permissions();
        if let Some(dir) = self.keep.parent() {
            fs::create_dir_all(dir)
                .map_err(|e| format!("{} could not be created: {e}", dir.display()))?;
        }
        fsx::write_atomically(&self.keep, data, Some(permissions)).map_err(|e| e.to_string())
    }
}

/// What one read of the file says of it.
#[derive(Debug, Clone)]
pub(crate) struct Look {
    /// What it holds of the part asked about.
    pub state: FileState,
    /// What was found where it cannot take that part.
    pub note: Option<String>,
    /// Whether it loads Cuvee's library.
    pub loads: bool,
    /// Whether either CPU site is rewritten.
    pub cpu_sites: bool,
}

/// What a change comes to before anything is written.
enum Plan {
    Nothing,
    Refuse(String),
    Failed(String),
    Write {
        installed: Box<Reading>,
        /// This build's original: the kept one, or the installed one.
        base: Vec<u8>,
        /// Whether `installed`, holding no edit, is kept first.
        keep: bool,
        /// What to sign and install; `None` puts `base` back as it is.
        bytes: Option<Vec<u8>>,
        note: Option<String>,
    },
}

impl Plan {
    /// The refusal to change a build for `reason`, a clause.
    fn unsupported(reason: &str) -> Plan {
        Plan::Refuse(format!(
            "{reason}. This build is not supported, so it was left untouched."
        ))
    }
}

/// Made-up ntdll.so files, for tests and the sample disk: synthetic but
/// for the strings and code the sites need.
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
    use crate::macho::testing::{for_cpu, image_of, other};
    use crate::rosetta_cpu::sites::{Layout, layouts, testing::text};
    use crate::runner::Arch;
    use crate::wineloader::testing::cstrings;

    /// An x86_64 ntdll.so with `name` as its WINELOADER entry and `text`
    /// as its code.
    pub(crate) fn ntdll_with(name: &[u8], text: &[u8]) -> Vec<u8> {
        image_of(&[
            ("__TEXT", "__text", text),
            ("__TEXT", "__cstring", &cstrings(name)),
        ])
    }

    /// CrossOver 27's layout.
    pub(crate) fn layout_27() -> Layout {
        layouts().remove(0)
    }

    /// CrossOver 26's layout.
    pub(crate) fn layout_26() -> Layout {
        layouts().remove(1)
    }

    /// An x86_64 ntdll.so as CrossOver 26 ships it, as far as both
    /// switches read it, with NtCurrentTeb at `teb`.
    pub(crate) fn shipped_26_with_teb(teb: u64) -> Vec<u8> {
        let data = ntdll_with(crate::wineloader::NAME, &text(&layout_26()));
        crate::macho::testing::with_symbols(&data, &[(super::NT_CURRENT_TEB, teb)])
    }

    /// Where the debug register copies of [`shipped_26_with_teb`] call: the
    /// first call's end plus its displacement. The made-up image's
    /// addresses are its file offsets.
    pub(crate) fn copies_26_call() -> u64 {
        let data = ntdll_with(crate::wineloader::NAME, &text(&layout_26()));
        let image = crate::macho::Image::parse(&data).unwrap();
        let code = image.section("__TEXT", "__text").unwrap();
        let found = layout_26()
            .find(&data[code.file_range()], code.offset as usize)
            .unwrap();
        let rel = crate::rosetta_cpu::sites::testing::MADE_UP_REL;
        // The first call ends nine bytes into the block.
        found[1].offset as u64 + 9 + rel as u64
    }

    /// An x86_64 ntdll.so as CrossOver 26 ships it, its calls reaching
    /// NtCurrentTeb.
    pub(crate) fn shipped_26() -> Vec<u8> {
        shipped_26_with_teb(copies_26_call())
    }

    /// An x86_64 ntdll.so as CrossOver 27 ships it, as far as the switches
    /// read it.
    pub(crate) fn shipped() -> Vec<u8> {
        ntdll_with(crate::wineloader::NAME, &text(&layout_27()))
    }

    /// `data` with every edit of the switches undone, for tests that start
    /// from a copy of a file they may have edited already. A signature it
    /// carries no longer fits where there was one.
    pub(crate) fn undone(data: Vec<u8>, arch: Arch) -> Vec<u8> {
        super::Reading::of(data, arch).unwrap().original
    }

    /// Code with nothing in it the switches look for: arm64 no-ops.
    const ARM_CODE: [u8; 32] = [0xd5; 32];

    /// An arm64 ntdll.so as CrossOver 27 ships it, as far as the switches
    /// read it.
    pub(crate) fn shipped_arm() -> Vec<u8> {
        for_cpu(
            ntdll_with(crate::wineloader::NAME, &ARM_CODE),
            super::cpu_type(Arch::Arm),
        )
    }

    /// Hides WINELOADER in `ntdll` the way Cuvee 0.3.0 and 0.4.0 did each
    /// file: as a binary no other switch edits, its original kept where it
    /// still is.
    #[cfg(test)]
    pub(crate) fn hide_as_released(
        ntdll: &super::Ntdll,
        signer: &dyn crate::patch::Signer,
    ) -> crate::FileReport {
        let files = |binary: &std::path::Path| crate::patch::Files {
            binary: binary.to_path_buf(),
            companions: vec![],
        };
        let target = crate::patch::Target {
            label: ntdll.label.clone(),
            installed: files(&ntdll.installed),
            sign_path: ntdll.installed.clone(),
            layouts: vec![crate::wineloader::ntdll()],
            keep: files(&ntdll.keep),
            legacy: vec![],
        };
        crate::patch::apply(&target, signer)
    }

    /// The ntdll.so CrossOver 27 ships for `arch`.
    pub(crate) fn shipped_for(arch: Arch) -> Vec<u8> {
        match arch {
            Arch::Intel => shipped(),
            Arch::Arm => shipped_arm(),
        }
    }

    /// A load command type the engine never reads, to fill header room.
    const LC_FILLER: u32 = 0x99;

    /// `data` with a filler command after its last load command, so `room`
    /// bytes are left before the first section.
    pub(crate) fn with_room(data: &[u8], room: usize) -> Vec<u8> {
        let (count, size) = super::counts(data);
        let end = crate::macho::HEADER_LEN + size as usize;
        let first = crate::macho::Image::parse(data)
            .unwrap()
            .sections
            .iter()
            .map(|s| s.offset as usize)
            .min()
            .unwrap();
        let filler = first - end - room;
        let mut out = data.to_vec();
        out[end..end + filler].copy_from_slice(&other(LC_FILLER, filler as u32));
        super::set_counts(&mut out, count + 1, size + filler as u32);
        out
    }
}

#[cfg(test)]
mod tests;

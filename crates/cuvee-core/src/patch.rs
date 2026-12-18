//! The patch engine: finds each site in a Mach-O binary or a Windows DLL,
//! tells original from patched from anything else, replaces bytes
//! atomically, keeps the untouched file once, re-signs a Mach-O (a DLL is
//! left unsigned, as its vendor's signature no longer covers it), and
//! restores.
//!
//! The engine prefers refusing to guessing. A site must be found exactly
//! once and must hold bytes it knows; a kept file goes back only onto the
//! build it came from; a file with patched sites is never kept as an
//! original.

use crate::fsx::fs;
use std::collections::BTreeSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::authenticode;
use crate::fsx;
use crate::macho::{self, Image};
use crate::pattern::Pattern;
use crate::pe;
use crate::report::{FileReport, FileState, Outcome, WRITTEN_AGAIN_UNCHANGED};

/// Signs and checks binaries. The engine signs after every change because
/// macOS refuses to load a Mach-O whose code no longer matches its
/// signature.
pub(crate) trait Signer: Send + Sync {
    /// Signs `path` ad hoc, replacing any signature, under `identifier`
    /// when given.
    fn sign(&self, path: &Path, identifier: Option<&str>) -> Result<(), String>;
    /// Checks the signature of `path`.
    fn verify(&self, path: &Path) -> Result<(), String>;
}

/// [`Signer`] backed by `/usr/bin/codesign`.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Codesign;

impl Signer for Codesign {
    fn sign(&self, path: &Path, identifier: Option<&str>) -> Result<(), String> {
        run_codesign(crate::fsx::codesign_sign(path, identifier))
    }

    fn verify(&self, path: &Path) -> Result<(), String> {
        run_codesign(crate::fsx::codesign_verify(path))
    }
}

/// Runs `codesign` as fsx set it up; a failure is what it printed.
pub(crate) fn run_codesign(codesign: std::io::Result<crate::fsx::Program>) -> Result<(), String> {
    let output = codesign
        .map_err(|e| e.to_string())?
        .output()
        .map_err(|e| format!("codesign could not be started: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

/// How a site is found in a binary.
#[derive(Debug, Clone)]
pub(crate) enum Locator {
    /// Wherever its bytes (original or any patched form) occur, which must
    /// be exactly once in the file.
    Unique,
    /// Between `before` and `after` in one section, found exactly once.
    /// The context is code the patch never touches, with build-specific
    /// displacements masked, so it survives rebuilds that keep the layout.
    Context {
        segment: &'static str,
        section: &'static str,
        before: Pattern,
        after: Pattern,
    },
    /// As [`Locator::Context`], in `section` of a Windows DLL.
    DllContext {
        section: &'static str,
        before: Pattern,
        after: Pattern,
    },
    /// A UTF-16 string of a Windows DLL, terminator included, in `section`:
    /// a whole name, not the end of a longer one (the unit before it is no
    /// capital, digit or underscore) and at an even offset, as wide
    /// strings are kept.
    Utf16Name {
        section: &'static str,
        copies: Copies,
    },
    /// As `within`, in the thin binary built for `cpu`: the file itself
    /// when it is that binary, else that slice of the universal file.
    /// A site found this way is at its offset in the whole file.
    InSlice { cpu: u32, within: Box<Locator> },
}

/// How many times a [`Locator::Utf16Name`] is in its file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Copies {
    /// Exactly once, in an image that is not ARM64X.
    Only,
    /// Exactly twice in an ARM64X image, which keeps a constant once for
    /// its arm64 code and once for its ARM64EC code; both hold the same
    /// form, and the site is the copy at this index, in file order.
    Arm64x(usize),
}

/// Bytes the engine replaces, and every form it accepts there.
#[derive(Debug, Clone)]
pub(crate) struct Site {
    pub label: &'static str,
    pub locator: Locator,
    /// What the vendor shipped, displacements masked.
    pub original: Pattern,
    /// The identity asked for.
    pub current: Vec<u8>,
    /// One entry per earlier identity, in the order of that list; `None`
    /// where that tool left the site as the vendor shipped it.
    pub earlier: Vec<Option<Vec<u8>>>,
}

impl Site {
    pub(crate) fn new(
        label: &'static str,
        locator: Locator,
        original: Pattern,
        current: Vec<u8>,
        earlier: Vec<Option<Vec<u8>>>,
    ) -> Site {
        // A patch never moves code: every form of a site has one length.
        assert!(
            current.len() == original.len()
                && earlier.iter().flatten().all(|e| e.len() == original.len()),
            "site {label}: all forms must have the same length"
        );
        Site {
            label,
            locator,
            original,
            current,
            earlier,
        }
    }

    fn len(&self) -> usize {
        self.original.len()
    }
}

#[derive(Debug, Clone)]
struct Located {
    offset: usize,
    original: bool,
    current: bool,
    earlier: Vec<bool>,
}

/// Why a file whose bytes fit more than one known build is left alone.
const MORE_THAN_ONE_BUILD: &str = "its bytes fit more than one build the engine knows";

/// Why a kept file judged by another layout is no original of this one.
const OTHER_LAYOUT: &str = "it is another build of the file";

/// A binary read and judged against its sites.
#[derive(Debug, Clone)]
pub(crate) struct Inspection {
    pub data: Vec<u8>,
    pub state: FileState,
    located: Vec<Located>,
    lengths: Vec<usize>,
    /// Which of the target's layouts the sites were judged by.
    pub layout: usize,
}

impl Inspection {
    pub(crate) fn of(data: Vec<u8>, sites: &[Site]) -> Inspection {
        let image = match Parsed::of(&data) {
            Ok(image) => image,
            Err(reason) => return Inspection::unrecognised(data, reason),
        };
        if let Err(reason) = image.covered_by(sites) {
            return Inspection::unrecognised(data, reason);
        }
        let mut located = Vec::with_capacity(sites.len());
        for site in sites {
            match locate(&data, &image, site) {
                Ok(found) => located.push(found),
                Err(reason) => {
                    let place = match &site.locator {
                        Locator::InSlice { cpu, .. } => {
                            format!("{} in its {} slice", site.label, macho::cpu_name(*cpu))
                        }
                        _ => site.label.to_owned(),
                    };
                    return Inspection::missed(data, format!("{place}: {reason}"), site.label);
                }
            }
        }
        let earlier_count = sites.first().map_or(0, |s| s.earlier.len());
        let state = judge(&located, earlier_count);
        Inspection {
            data,
            state,
            located,
            lengths: sites.iter().map(Site::len).collect(),
            layout: 0,
        }
    }

    /// Judges `data` against each of `layouts`, the site sets of the
    /// builds of one file the engine knows, and keeps the one layout whose
    /// sites the file holds forms of. None, or more than one, leaves the
    /// file unrecognised: which build it is would be a guess.
    pub(crate) fn of_layouts(data: Vec<u8>, layouts: &[Vec<Site>]) -> Inspection {
        let mut known = Vec::new();
        let mut reasons = Vec::new();
        let mut sites_missed = Vec::new();
        for (index, sites) in layouts.iter().enumerate() {
            let inspection = Inspection::of(data.clone(), sites);
            match &inspection.state {
                // Layouts that miss the same way say so once.
                FileState::Unrecognised { reason, site } => {
                    if !reasons.contains(reason) {
                        reasons.push(reason.clone());
                    }
                    sites_missed.push(site.clone());
                }
                _ => known.push(Inspection {
                    layout: index,
                    ..inspection
                }),
            }
        }
        match known.len() {
            1 => known.remove(0),
            0 if reasons.is_empty() => {
                Inspection::unrecognised(data, "the engine knows no build of this file".into())
            }
            0 => {
                // A site is named only where every layout missed at it.
                let site = sites_missed
                    .first()
                    .cloned()
                    .flatten()
                    .filter(|first| sites_missed.iter().all(|s| s.as_ref() == Some(first)));
                Inspection::with_state(
                    data,
                    FileState::Unrecognised {
                        reason: reasons.join("; "),
                        site,
                    },
                )
            }
            _ => Inspection::unrecognised(data, MORE_THAN_ONE_BUILD.into()),
        }
    }

    fn unrecognised(data: Vec<u8>, reason: String) -> Inspection {
        Inspection::with_state(data, FileState::unrecognised(reason))
    }

    /// A file none of whose known builds holds `site` where it is looked
    /// for.
    fn missed(data: Vec<u8>, reason: String, site: &str) -> Inspection {
        Inspection::with_state(
            data,
            FileState::Unrecognised {
                reason,
                site: Some(site.to_owned()),
            },
        )
    }

    fn with_state(data: Vec<u8>, state: FileState) -> Inspection {
        Inspection {
            data,
            state,
            located: Vec::new(),
            lengths: Vec::new(),
            layout: 0,
        }
    }

    /// File ranges of the sites.
    pub(crate) fn site_ranges(&self) -> Vec<Range<usize>> {
        self.located
            .iter()
            .zip(&self.lengths)
            .map(|(l, len)| l.offset..l.offset + len)
            .collect()
    }
}

/// The one form every site of a recognised binary holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Held {
    Original,
    Current,
    /// The earlier identity at this index, where a site it left alone
    /// counts when it holds the original.
    Earlier(usize),
    /// No one form at every site.
    Mixed,
}

impl Inspection {
    /// The form every site holds, checked in the order of [`Held`], or why
    /// the binary is unrecognised.
    pub(crate) fn held(&self) -> Result<Held, &str> {
        if let FileState::Unrecognised { reason, .. } = &self.state {
            return Err(reason);
        }
        let all = |holds: &dyn Fn(&Located) -> bool| self.located.iter().all(holds);
        let earlier_count = self.located.first().map_or(0, |l| l.earlier.len());
        Ok(if all(&|l| l.original) {
            Held::Original
        } else if all(&|l| l.current) {
            Held::Current
        } else if let Some(e) = (0..earlier_count).find(|&e| all(&|l| l.earlier[e])) {
            Held::Earlier(e)
        } else {
            Held::Mixed
        })
    }
}

fn judge(located: &[Located], earlier_count: usize) -> FileState {
    if located.iter().all(|l| l.current) {
        FileState::Patched
    } else if located.iter().all(|l| l.original) {
        FileState::Original
    } else if (0..earlier_count).any(|e| {
        // Every site holds that identity or the current one, and at least
        // one holds bytes only that earlier identity explains.
        located.iter().all(|l| l.current || l.earlier[e])
            && located
                .iter()
                .any(|l| l.earlier[e] && !l.current && !l.original)
    }) {
        FileState::PatchedEarlierIdentity
    } else {
        FileState::PartlyPatched
    }
}

/// A binary's layout, by its format.
enum Parsed {
    MachO(Image),
    /// A universal file's thin binaries, each with where it is.
    Universal(Vec<(macho::Slice, Image)>),
    Pe(pe::Image),
}

impl Parsed {
    fn of(data: &[u8]) -> Result<Parsed, String> {
        if pe::looks_like_pe(data) {
            return pe::Image::parse(data).map(Parsed::Pe);
        }
        if !macho::is_universal(data) {
            return Image::parse(data).map(Parsed::MachO);
        }
        macho::slices(data)?
            .into_iter()
            .map(|slice| Ok((slice.clone(), Image::parse(&data[slice.range])?)))
            .collect::<Result<_, String>>()
            .map(Parsed::Universal)
    }

    /// Why `sites` cannot be a universal file's whole set: each slice the
    /// file holds needs sites of its own, so that a set made for some of
    /// its slices never judges the file by those alone.
    fn covered_by(&self, sites: &[Site]) -> Result<(), String> {
        let Parsed::Universal(slices) = self else {
            return Ok(());
        };
        let named = |cpu: u32| {
            sites
                .iter()
                .any(|s| matches!(s.locator, Locator::InSlice { cpu: c, .. } if c == cpu))
        };
        match slices.iter().find(|(slice, _)| !named(slice.cpu)) {
            Some((slice, _)) => Err(format!(
                "its {} slice has no sites in this build",
                macho::cpu_name(slice.cpu)
            )),
            None => Ok(()),
        }
    }

    /// The thin binary built for `cpu`, with where it is in the file.
    fn slice(&self, data: &[u8], cpu: u32) -> Result<(Range<usize>, Parsed), String> {
        let missing = || format!("the file has no {} binary", macho::cpu_name(cpu));
        match self {
            Parsed::MachO(image) => {
                if macho::slices(data)?.first().map(|s| s.cpu) == Some(cpu) {
                    Ok((0..data.len(), Parsed::MachO(image.clone())))
                } else {
                    Err(missing())
                }
            }
            Parsed::Universal(slices) => slices
                .iter()
                .find(|(slice, _)| slice.cpu == cpu)
                .map(|(slice, image)| (slice.range.clone(), Parsed::MachO(image.clone())))
                .ok_or_else(missing),
            Parsed::Pe(_) => Err("the file is not a Mach-O binary".into()),
        }
    }
}

/// Whether the UTF-16 string at `at` in `haystack` starts a name rather
/// than ending a longer one, such as `CX_WINELOADER` for `WINELOADER`.
fn whole_name(haystack: &[u8], at: usize) -> bool {
    let Some(before) = at.checked_sub(2).and_then(|b| haystack.get(b..at)) else {
        return true;
    };
    let unit = u16::from_le_bytes([before[0], before[1]]);
    !char::from_u32(u32::from(unit))
        .is_some_and(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// Every form a site may hold, as patterns.
fn forms(site: &Site) -> impl Iterator<Item = Pattern> + '_ {
    std::iter::once(site.original.clone()).chain(
        std::iter::once(&site.current)
            .chain(site.earlier.iter().flatten())
            .map(|form| Pattern::exact(form)),
    )
}

fn locate(data: &[u8], image: &Parsed, site: &Site) -> Result<Located, String> {
    let len = site.len();
    let offset = find(data, image, &site.locator, site)?;
    let bytes = data.get(offset..offset + len).unwrap_or_default();
    let original = site.original.matches_at(data, offset);
    let found = Located {
        offset,
        original,
        current: bytes == site.current.as_slice(),
        earlier: site
            .earlier
            .iter()
            .map(|form| form.as_ref().map_or(original, |e| bytes == e.as_slice()))
            .collect(),
    };
    if found.original || found.current || found.earlier.iter().any(|&e| e) {
        Ok(found)
    } else {
        Err(format!(
            "the bytes at {offset:#x} are neither the original nor a known patch"
        ))
    }
}

/// Where `locator` finds `site` in `data`, as an offset into it.
fn find(data: &[u8], image: &Parsed, locator: &Locator, site: &Site) -> Result<usize, String> {
    let len = site.len();
    Ok(match locator {
        Locator::Unique => {
            let hits: BTreeSet<usize> = forms(site).flat_map(|f| f.find_all(data)).collect();
            match hits.len() {
                1 => hits.into_iter().next().unwrap_or_default(),
                0 => return Err("not found in the file".into()),
                n => return Err(format!("found {n} times, so which one to patch is unknown")),
            }
        }
        Locator::Context {
            segment,
            section,
            before,
            after,
        } => {
            let image = match image {
                Parsed::MachO(image) => image,
                Parsed::Universal(_) => {
                    return Err(
                        "the file is a universal binary, which this build does not have".into(),
                    );
                }
                Parsed::Pe(_) => return Err("the file is not a Mach-O binary".into()),
            };
            let range = image
                .section(segment, section)
                .ok_or_else(|| format!("the file has no {segment},{section} section"))?
                .file_range();
            between(data, range, before, after, len)?
        }
        Locator::DllContext {
            section,
            before,
            after,
        } => {
            let Parsed::Pe(image) = image else {
                return Err(NOT_A_DLL.into());
            };
            between(data, dll_section(image, section)?, before, after, len)?
        }
        Locator::Utf16Name { section, copies } => locate_name(data, image, site, section, *copies)?,
        Locator::InSlice { cpu, within } => {
            let (range, thin) = image.slice(data, *cpu)?;
            let slice = data.get(range.clone()).unwrap_or_default();
            range.start + find(slice, &thin, within, site)?
        }
    })
}

/// Why a file that is no DLL has no site of one.
const NOT_A_DLL: &str = "the file is not a Windows DLL";

/// Where the one section of `image` called `section` is in the file.
fn dll_section(image: &pe::Image, section: &str) -> Result<Range<usize>, String> {
    image
        .section(section)
        .map(|s| s.file.clone())
        .ok_or_else(|| format!("the file has no one {section} section"))
}

/// Where the one site of `len` bytes between `before` and `after` in the
/// part `range` of `data` is, as an offset into `data`.
fn between(
    data: &[u8],
    range: Range<usize>,
    before: &Pattern,
    after: &Pattern,
    len: usize,
) -> Result<usize, String> {
    let haystack = data.get(range.clone()).unwrap_or_default();
    let hits: Vec<usize> = before
        .find_all(haystack)
        .into_iter()
        .filter(|&at| after.matches_at(haystack, at + before.len() + len))
        .collect();
    match hits.as_slice() {
        [at] => Ok(range.start + at + before.len()),
        [] => Err("the code around it was not found".into()),
        many => Err(format!(
            "the code around it was found {} times, so which one to patch is unknown",
            many.len()
        )),
    }
}

/// Where a [`Locator::Utf16Name`] site is, or why it cannot be told.
fn locate_name(
    data: &[u8],
    image: &Parsed,
    site: &Site,
    section: &str,
    copies: Copies,
) -> Result<usize, String> {
    let Parsed::Pe(image) = image else {
        return Err(NOT_A_DLL.into());
    };
    let range = dll_section(image, section)?;
    let haystack = data.get(range.clone()).unwrap_or_default();
    let hits: Vec<usize> = forms(site)
        .flat_map(|f| f.find_all(haystack))
        // Wide strings are 2-byte aligned within their section.
        .filter(|&at| at % 2 == 0 && whole_name(haystack, at))
        .collect::<BTreeSet<usize>>()
        .into_iter()
        .map(|at| range.start + at)
        .collect();
    let index = match copies {
        Copies::Only if image.is_arm64x() => {
            return Err("an ARM64X image holds it twice, once for each half".into());
        }
        Copies::Arm64x(_) if !image.is_arm64x() => {
            return Err("found twice only in an ARM64X image, which this is not".into());
        }
        Copies::Only => 0,
        Copies::Arm64x(index) => index,
    };
    image.one_per_view(data, &hits, site.len())?;
    hits.get(index)
        .copied()
        .ok_or_else(|| format!("an ARM64X image has no copy {index} of two"))
}

/// A binary and the files codesign rewrites beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Files {
    pub binary: PathBuf,
    pub companions: Vec<PathBuf>,
}

/// One binary to patch, with where its original is kept.
#[derive(Debug, Clone)]
pub(crate) struct Target {
    pub label: String,
    pub installed: Files,
    /// What codesign signs after a change: the file, or the bundle around it.
    pub sign_path: PathBuf,
    /// The site set of each build of the file the engine knows; a file is
    /// judged by the one layout it holds forms of.
    pub layouts: Vec<Vec<Site>>,
    /// Where the engine keeps the untouched file.
    pub keep: Files,
    /// Folders earlier tools kept originals in. Read only, used by restore
    /// when `keep` holds nothing usable.
    pub legacy: Vec<Files>,
}

impl Target {
    /// The same target with its installed files and what is signed under
    /// `to` instead of `from`, keeping its originals where they are kept
    /// for `from`: a tree being built beside the one it replaces.
    pub(crate) fn moved(&self, from: &Path, to: &Path) -> Target {
        let at = |path: &Path| match path.strip_prefix(from) {
            Ok(rest) => to.join(rest),
            Err(_) => path.to_path_buf(),
        };
        let mut moved = self.clone();
        moved.installed.binary = at(&self.installed.binary);
        moved.installed.companions = self.installed.companions.iter().map(|c| at(c)).collect();
        moved.sign_path = at(&self.sign_path);
        moved
    }

    fn report(&self, before: FileState, after: FileState, outcome: Outcome) -> FileReport {
        FileReport {
            label: self.label.clone(),
            path: self.installed.binary.clone(),
            before,
            after,
            outcome,
            note: None,
        }
    }

    /// Reads and judges a binary of this target; `None` when it does not
    /// exist.
    fn load(&self, path: &Path) -> Result<Option<Inspection>, String> {
        if !path.exists() {
            return Ok(None);
        }
        let data =
            fs::read(path).map_err(|e| format!("{} could not be read: {e}", path.display()))?;
        Ok(Some(Inspection::of_layouts(data, &self.layouts)))
    }

    /// The installed file's state. A patched file whose signature does not
    /// verify (the process stopped between writing and signing) is told
    /// apart, since macOS refuses to load it.
    fn judge(&self, installed: &Inspection, signer: &dyn Signer) -> FileState {
        if installed.state == FileState::Patched && !self.signature_holds(&installed.data, signer) {
            FileState::PatchedUnsigned
        } else {
            installed.state.clone()
        }
    }

    fn state_now(&self, signer: &dyn Signer) -> FileState {
        match self.load(&self.installed.binary) {
            Ok(Some(i)) => self.judge(&i, signer),
            Ok(None) => FileState::Missing,
            Err(reason) => FileState::unrecognised(reason),
        }
    }

    /// Whether the installed file, holding `data`, may load: a Mach-O
    /// whose signature verifies, or a DLL without a signature or with one
    /// that still covers it.
    fn signature_holds(&self, data: &[u8], signer: &dyn Signer) -> bool {
        if pe::looks_like_pe(data) {
            !authenticode::is_signed(data) || authenticode::digest_holds(data)
        } else {
            signer.verify(&self.sign_path).is_ok()
        }
    }

    /// A plain file signed on its own, rather than a bundle around it.
    fn signs_itself(&self) -> bool {
        self.sign_path == self.installed.binary
    }

    /// Loads the installed binary, or the report to return when there is
    /// nothing to work on.
    fn load_installed(&self) -> Result<Inspection, Box<FileReport>> {
        match self.load(&self.installed.binary) {
            Ok(Some(i)) => Ok(i),
            Ok(None) => Err(Box::new(self.report(
                FileState::Missing,
                FileState::Missing,
                Outcome::Unchanged,
            ))),
            Err(reason) => {
                let state = FileState::unrecognised(reason.clone());
                Err(Box::new(self.report(
                    state.clone(),
                    state,
                    Outcome::Failed { reason },
                )))
            }
        }
    }
}

/// The note on a patch redone from the installed file, which happens when
/// no original of its build is kept to redo it from.
pub(crate) const REDONE_FROM_INSTALLED: &str =
    "Redone from the installed file, because no original of this build is kept.";

pub(crate) fn status(target: &Target, signer: &dyn Signer) -> FileReport {
    let state = target.state_now(signer);
    target.report(state.clone(), state, Outcome::Unchanged)
}

pub(crate) fn apply(target: &Target, signer: &dyn Signer) -> FileReport {
    let installed = match target.load_installed() {
        Ok(i) => i,
        Err(report) => return *report,
    };
    let before = target.judge(&installed, signer);
    let mut note = None;
    let outcome = match &before {
        // Only a script holds another version's lines; either way it is
        // never written.
        FileState::Unrecognised { reason, .. } | FileState::AnotherVersion { reason } => {
            Outcome::Refused {
                reason: format!("{reason}. This build is not supported, so it was left untouched."),
            }
        }
        // Binaries never hold own values or read as reverted; only setting
        // files and mirrored DLLs do.
        FileState::Missing | FileState::OwnValues { .. } | FileState::Reverted => {
            Outcome::Unchanged
        }
        // Applied again, the patch is redone from scratch: from this build's
        // kept original when there is one, else from the installed file,
        // and signed again either way. A redo that ends byte for byte as
        // the file was changed nothing, and says so.
        FileState::Patched => {
            let (outcome, from_installed) = match find_kept(target, &installed) {
                Ok((_, kept)) => (patch(target, &installed, &kept, signer), false),
                Err(_) => (patch(target, &installed, &installed, signer), true),
            };
            let same = || fs::read(&target.installed.binary).is_ok_and(|now| now == installed.data);
            if outcome != Outcome::Patched {
                outcome
            } else if same() {
                note = Some(WRITTEN_AGAIN_UNCHANGED.to_owned());
                Outcome::Unchanged
            } else {
                if from_installed {
                    note = Some(REDONE_FROM_INSTALLED.to_owned());
                }
                outcome
            }
        }
        FileState::PatchedUnsigned => install(
            target,
            &installed,
            installed.data.clone(),
            signer,
            Outcome::Resigned,
        ),
        FileState::Original => match keep_original(target, &installed) {
            Ok(()) => patch(target, &installed, &installed, signer),
            Err(outcome) => outcome,
        },
        // Only an untouched file is worth keeping: one with patched sites
        // must never replace an original kept earlier.
        FileState::PartlyPatched | FileState::PatchedEarlierIdentity => {
            patch(target, &installed, &installed, signer)
        }
    };
    FileReport {
        note,
        ..target.report(before, target.state_now(signer), outcome)
    }
}

/// Writes `from` with every site patched in place of `installed`, the file
/// put back if signing fails. `from` is the installed file itself or the
/// kept original of its build.
fn patch(
    target: &Target,
    installed: &Inspection,
    from: &Inspection,
    signer: &dyn Signer,
) -> Outcome {
    let mut patched = from.data.clone();
    let sites = target
        .layouts
        .get(from.layout)
        .map_or(&[][..], Vec::as_slice);
    for (site, found) in sites.iter().zip(&from.located) {
        if !found.current {
            patched[found.offset..found.offset + site.len()].copy_from_slice(&site.current);
        }
    }
    install(target, installed, patched, signer, Outcome::Patched)
}

/// Puts `bytes` in place, signed. A plain file is written and signed as a
/// copy beside it, then renamed over it, so it is never in place unsigned.
/// A framework can only be signed where it is: the binary is written, the
/// bundle signed, and on failure the binary and the files codesign
/// rewrites are put back.
fn install(
    target: &Target,
    installed: &Inspection,
    bytes: Vec<u8>,
    signer: &dyn Signer,
    done: Outcome,
) -> Outcome {
    let binary = &target.installed.binary;
    if pe::looks_like_pe(&bytes) {
        return install_unsigned_dll(binary, &bytes, done);
    }
    if target.signs_itself() {
        let copy = fsx::temp_path(binary);
        // codesign names an ad hoc signature after the file unless told;
        // the copy's name is temporary, so the binary's own stem is given.
        let identifier = binary
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let signed = (|| -> Result<(), String> {
            let permissions = fs::metadata(binary)
                .map_err(|e| e.to_string())?
                .permissions();
            fsx::write_new(&copy, &bytes, Some(permissions)).map_err(|e| e.to_string())?;
            signer.sign(&copy, Some(&identifier))?;
            signer.verify(&copy)?;
            fsx::rename(&copy, binary).map_err(|e| e.to_string())
        })();
        return match signed {
            Ok(()) => done,
            Err(why) => {
                let _ = fs::remove_file(&copy);
                Outcome::Failed {
                    reason: format!("it could not be signed ({why}), so it was left as it was"),
                }
            }
        };
    }
    let companions = Snapshot::take(&target.installed.companions);
    if let Err(e) = fsx::write_atomically(binary, &bytes, None) {
        return Outcome::Failed {
            reason: e.to_string(),
        };
    }
    let signed = signer
        .sign(&target.sign_path, None)
        .and_then(|()| signer.verify(&target.sign_path));
    match signed {
        Ok(()) => done,
        Err(why) => {
            let put_back = fsx::write_atomically(binary, &installed.data, None)
                .map_err(|e| e.to_string())
                .and_then(|()| companions.put_back());
            Outcome::Failed {
                reason: match put_back {
                    Ok(()) => {
                        format!("it could not be re-signed ({why}), so it was put back as it was")
                    }
                    Err(e) => format!(
                        "it could not be re-signed ({why}), and putting it back failed too: {e}"
                    ),
                },
            }
        }
    }
}

/// Puts `bytes`, a Windows DLL, in place without the signature it carries,
/// which no longer covers it: written as a copy beside it, checked, then
/// renamed over it.
fn install_unsigned_dll(binary: &Path, bytes: &[u8], done: Outcome) -> Outcome {
    let copy = fsx::temp_path(binary);
    let written = (|| -> Result<(), String> {
        let unsigned = authenticode::unsigned(bytes)
            .map_err(|e| format!("its signature could not be taken off: {e}"))?;
        let permissions = fs::metadata(binary)
            .map_err(|e| e.to_string())?
            .permissions();
        fsx::write_new(&copy, &unsigned, Some(permissions)).map_err(|e| e.to_string())?;
        let check = fs::read(&copy).map_err(|e| e.to_string())?;
        pe::Image::parse(&check)?;
        if check != unsigned {
            return Err("the copy written does not read back as written".into());
        }
        fsx::rename(&copy, binary).map_err(|e| e.to_string())
    })();
    match written {
        Ok(()) => done,
        Err(why) => {
            let _ = fs::remove_file(&copy);
            Outcome::Failed {
                reason: format!("it could not be written ({why}), so it was left as it was"),
            }
        }
    }
}

/// Why `installed`, an original, could not be kept: the kept file may be
/// another build's original (`Refused`), being one or a file the engine
/// does not recognise, or it cannot be read (`Failed`). `Ok(true)` when
/// this build's original is kept already, `Ok(false)` when nothing is kept
/// or only patched bytes, which this build's original replaces.
fn kept_already(target: &Target, installed: &Inspection) -> Result<bool, Outcome> {
    let path = target.keep.binary.display();
    let refused = |what: String| {
        Err(Outcome::Refused {
            reason: format!(
                "{path} {what}, which must not be lost. Move it elsewhere, then try again."
            ),
        })
    };
    match target.load(&target.keep.binary) {
        Ok(Some(kept)) => match kept.state {
            FileState::Original => match same_build(&kept, installed) {
                Ok(()) => Ok(true),
                Err(_) => refused("holds the original of another build".to_owned()),
            },
            FileState::Unrecognised { reason, .. } | FileState::AnotherVersion { reason } => {
                refused(format!(
                    "is no build Cuvee knows ({reason}) and may be another build's original"
                ))
            }
            // Patched bytes, in part or with an earlier identity: no
            // original, so this build's replaces it. An inspection never
            // reads as PatchedUnsigned, which only the installed file's
            // signature check tells; were it to, it is patched bytes too.
            FileState::Patched
            | FileState::PatchedUnsigned
            | FileState::PatchedEarlierIdentity
            | FileState::PartlyPatched => Ok(false),
            // States of setting files and mirrored DLLs, never of an
            // inspected binary: were one to come, it is not known to hold
            // no original, so it stays.
            FileState::Missing | FileState::OwnValues { .. } | FileState::Reverted => refused(
                "is no binary Cuvee can judge and may be another build's original".to_owned(),
            ),
        },
        Ok(None) => Ok(false),
        Err(reason) => Err(Outcome::Failed { reason }),
    }
}

/// Why applying the identity to a binary holding `data`, once it is
/// installed at the target's place, would be refused or fail for want of
/// a place to keep its original; `None` when it would not.
pub(crate) fn keep_refusal(target: &Target, data: Vec<u8>) -> Option<String> {
    let inspection = Inspection::of_layouts(data, &target.layouts);
    if inspection.state != FileState::Original {
        return None;
    }
    match kept_already(target, &inspection) {
        Err(Outcome::Refused { reason } | Outcome::Failed { reason }) => Some(reason),
        _ => None,
    }
}

/// Where the original of a binary holding `data` is: `None` when `data` is
/// itself one (an original, or a build the engine has no sites for), else
/// the kept files of the same build. `Err` names why none was found.
pub(crate) fn original_of(target: &Target, data: Vec<u8>) -> Result<Option<Files>, String> {
    let inspection = Inspection::of_layouts(data, &target.layouts);
    match inspection.state {
        FileState::Original | FileState::Unrecognised { .. } => Ok(None),
        _ => find_kept(target, &inspection).map(|(files, _)| Some(files)),
    }
}

/// Keeps the installed original unless the same build's original is kept
/// already. A kept file that may be another build's original is never
/// replaced: patching is refused instead. Companions are written first and
/// the binary last, so a kept binary always comes with its companions.
fn keep_original(target: &Target, installed: &Inspection) -> Result<(), Outcome> {
    if kept_already(target, installed)? {
        return Ok(());
    }
    let failed = |reason: String| Outcome::Failed { reason };
    for (from, to) in target
        .installed
        .companions
        .iter()
        .zip(&target.keep.companions)
    {
        if from.exists() {
            fsx::copy_atomically(from, to).map_err(|e| failed(e.to_string()))?;
        } else if to.exists() {
            fs::remove_file(to)
                .map_err(|e| failed(format!("{} could not be removed: {e}", to.display())))?;
        }
    }
    let permissions = fs::metadata(&target.installed.binary)
        .map_err(|e| failed(e.to_string()))?
        .permissions();
    if let Some(dir) = target.keep.binary.parent() {
        fs::create_dir_all(dir)
            .map_err(|e| failed(format!("{} could not be created: {e}", dir.display())))?;
    }
    fsx::write_atomically(&target.keep.binary, &installed.data, Some(permissions))
        .map_err(|e| failed(e.to_string()))
}

/// Whether `a` and `b` are one build: judged by the same layout, and equal
/// outside the sites of both.
fn same_build(a: &Inspection, b: &Inspection) -> Result<(), String> {
    if a.layout != b.layout {
        return Err(OTHER_LAYOUT.into());
    }
    if pe::looks_like_pe(&a.data) {
        let mut masked = a.site_ranges();
        masked.extend(b.site_ranges());
        pe::same_build(&a.data, &b.data, &masked)
    } else {
        // Signing may move a universal file's slices, and the sites with
        // them, so each file's sites are masked where that file has them.
        macho::same_build_masked(&a.data, &b.data, &a.site_ranges(), &b.site_ranges())
    }
}

pub(crate) fn restore(target: &Target, signer: &dyn Signer) -> FileReport {
    let installed = match target.load_installed() {
        Ok(i) => i,
        Err(report) => return *report,
    };
    let before = target.judge(&installed, signer);
    let outcome = match &before {
        FileState::Unrecognised { reason, .. } | FileState::AnotherVersion { reason } => {
            Outcome::Refused {
                reason: format!(
                    "{reason}. The installed file is a build this engine does not know, so it was left untouched."
                ),
            }
        }
        FileState::Original
        | FileState::Missing
        | FileState::OwnValues { .. }
        | FileState::Reverted => Outcome::Unchanged,
        FileState::Patched
        | FileState::PatchedUnsigned
        | FileState::PatchedEarlierIdentity
        | FileState::PartlyPatched => match find_kept(target, &installed) {
            Ok((files, kept)) => put_back(target, &files, &kept, signer),
            Err(reason) => Outcome::Refused { reason },
        },
    };
    target.report(before, target.state_now(signer), outcome)
}

/// The first kept copy that is an original of the installed build.
fn find_kept(target: &Target, installed: &Inspection) -> Result<(Files, Inspection), String> {
    let mut rejected = Vec::new();
    for files in std::iter::once(&target.keep).chain(&target.legacy) {
        let kept = match target.load(&files.binary) {
            Ok(Some(kept)) => kept,
            Ok(None) => continue,
            Err(reason) => {
                rejected.push(reason);
                continue;
            }
        };
        if kept.state != FileState::Original {
            rejected.push(format!(
                "the kept file {} is not an original",
                files.binary.display()
            ));
            continue;
        }
        match same_build(&kept, installed) {
            Ok(()) => return Ok((files.clone(), kept)),
            Err(why) => rejected.push(format!(
                "the kept file {} is not this build's original ({why})",
                files.binary.display()
            )),
        }
    }
    if rejected.is_empty() {
        Err("no original of this file was kept. Reinstalling the app brings it back.".into())
    } else {
        Err(format!(
            "{}. The installed file was left untouched.",
            rejected.join("; ")
        ))
    }
}

fn put_back(
    target: &Target,
    kept_files: &Files,
    kept: &Inspection,
    signer: &dyn Signer,
) -> Outcome {
    let companions = Snapshot::take(&target.installed.companions);
    let written = (|| -> Result<(), String> {
        for (from, to) in kept_files
            .companions
            .iter()
            .zip(&target.installed.companions)
        {
            if from.exists() {
                fsx::copy_atomically(from, to).map_err(|e| e.to_string())?;
            }
        }
        fsx::write_atomically(&target.installed.binary, &kept.data, None).map_err(|e| e.to_string())
    })();
    match written {
        Ok(()) => Outcome::Restored {
            signature_verified: target.signature_holds(&kept.data, signer),
        },
        Err(reason) => {
            let reason = match companions.put_back() {
                Ok(()) => format!("{reason}; nothing was changed"),
                Err(e) => format!("{reason}; putting the companion files back failed too: {e}"),
            };
            Outcome::Failed { reason }
        }
    }
}

/// Contents of files before an operation, to put back if it fails.
struct Snapshot(Vec<(PathBuf, Option<Vec<u8>>)>);

impl Snapshot {
    fn take(paths: &[PathBuf]) -> Snapshot {
        Snapshot(
            paths
                .iter()
                .map(|p| (p.clone(), fs::read(p).ok()))
                .collect(),
        )
    }

    fn put_back(&self) -> Result<(), String> {
        for (path, data) in &self.0 {
            match data {
                Some(data) => fsx::write_atomically(path, data, None).map_err(|e| e.to_string())?,
                None if path.exists() => {
                    fs::remove_file(path)
                        .map_err(|e| format!("{} could not be removed: {e}", path.display()))?;
                }
                None => {}
            }
        }
        Ok(())
    }
}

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
pub(crate) mod testing;
#[cfg(test)]
mod tests;

//! Apple's GPTK put into one CrossOver's `apple_gptk` (in `lib`, or `lib64`
//! before CrossOver 27), and CrossOver's own put back. A release that
//! carries the Arm half (4.0 beta 4 on) brings CrossArchitecture too, which
//! goes to `apple_crossarchitecture` beside it, the folder CrossOver reads
//! it from, and only on a CrossOver that has that folder already. The two
//! folders change together, as one set, or neither does.
//!
//! The rules, each tested in `install::tests`:
//!
//! 1. Before anything else, what an interrupted run left beside
//!    `apple_gptk` and `apple_crossarchitecture` is repaired
//!    ([`tree::repair_all`]).
//! 2. Every check that can refuse runs before the first change: an
//!    original that cannot be kept, and D3DMetal's identity original of
//!    another build kept already. A refusal changes nothing. A tree that
//!    already holds the release gets it again from scratch, as any other.
//! 3. CodeWeavers' own trees are kept once each, under the keep root, before
//!    they are first replaced, GPTK's with its true original D3DMetal even
//!    when D3DMetal carries the identity now. A kept tree is never
//!    overwritten: where another tree of theirs is in place under the same
//!    version number, the install is refused.
//! 4. The new trees are built beside the old ones: copied from the image,
//!    DLSS under its own name, every unsigned DLL signed with Cuvee's chain,
//!    the frameworks checked for Apple's signature again, and D3DMetal given
//!    the identity. Only whole, checked trees take the old ones' place, in
//!    one swap of the set; anything that fails before, or during it, leaves
//!    both folders as they were.
//! 5. A release without the Arm half puts back CrossOver's own
//!    CrossArchitecture where Cuvee's is in place, so the two folders are
//!    never of different releases.
//! 6. Restore puts back the kept trees of this CrossOver's version, checked
//!    against what was recorded when they were kept, in one swap.

use crate::fsx::fs;
use std::path::{Path, PathBuf};

use x509_cert::Certificate;

use super::payload::{
    ARM_UNIX_DIR, ARM_WINDOWS_DIR, CROSS_FRAMEWORK, EXTERNAL, FRAMEWORK, NVNGX, NVNGX_ON_METALFX,
    Payload, UNIX_DIR, WINDOWS_DIR, WINE,
};
use super::tree::{self, Manifest};
use super::{GptkVersion, Verifier};
use crate::authenticode::{self, SignatureState};
use crate::crossover::{CrossOverInstall, GptkDir};
use crate::fsx;
use crate::identity::GpuIdentity;
use crate::patch::{self, Files, Signer, Target};
use crate::paths::Paths;
use crate::report::{FileState, Outcome};
use crate::signing::SigningIdentity;

/// The GPTK folder Cuvee installs into. `apple_gptk3`, CodeWeavers'
/// D3DMetal 3 fallback, is only shown.
pub(crate) const CURRENT_DIR: &str = "apple_gptk";
/// The file an earlier tool (`gptk-patch`) leaves in a GPTK folder it
/// installed, holding the release's name.
const STAMP: &str = ".gptk-patch-version";
/// Extensions of the two sides of a Wine module.
const DLL: &str = "dll";
const SO: &str = "so";
/// D3DMetal's binary and the file codesign rewrites beside it, relative to
/// a GPTK folder: what the identity patch changes, so Cuvee's record of
/// what it installed leaves them out and holds whatever the identity is.
pub(crate) const IDENTITY_FILES: [&str; 2] = [
    "external/D3DMetal.framework/Versions/A/D3DMetal",
    "external/D3DMetal.framework/Versions/A/_CodeSignature/CodeResources",
];
/// Names of the kept original tree and of its record, beside the other
/// originals of the bundle version.
const KEPT_DIR: &str = "apple_gptk";
const KEPT_MANIFEST: &str = "apple_gptk.json";
/// The folder beside `apple_gptk` CrossOver 27 reads CrossArchitecture
/// from, which Arm bottles run x86_64 code through.
pub(crate) const CROSS_DIR: &str = "apple_crossarchitecture";
/// Names of its kept original tree and of that tree's record.
const KEPT_CROSS_DIR: &str = "apple_crossarchitecture";
const KEPT_CROSS_MANIFEST: &str = "apple_crossarchitecture.json";

/// Which GPTK folder of a CrossOver a view is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GptkKind {
    /// `apple_gptk`, which CrossOver uses and Cuvee installs into.
    Current,
    /// Another, such as `apple_gptk3`; shown, never changed.
    Fallback,
}

/// Where the GPTK in a folder came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GptkSource {
    /// As CrossOver shipped it: every DLL signed by someone else.
    CodeWeavers,
    /// Installed by Cuvee, and unchanged since but for the identity.
    /// `release` is the version of Apple's release as the listing writes
    /// it, such as `4.0 beta 3`.
    Cuvee { release: String },
    /// Installed by an earlier tool, which left its stamp.
    EarlierTool { stamp: String },
    /// None of these; the reason says what is unlike them.
    Unrecognised { reason: String },
}

/// Whose signature one of a GPTK folder's Windows DLLs carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DllSignature {
    /// The file's name, such as `dxgi.dll`.
    pub label: String,
    pub path: PathBuf,
    pub state: SignatureState,
}

pub(crate) fn kind(dir: &Path) -> GptkKind {
    if dir.file_name().is_some_and(|name| name == CURRENT_DIR) {
        GptkKind::Current
    } else {
        GptkKind::Fallback
    }
}

/// The `apple_gptk` folder of `install`, whether or not it exists: beside
/// the GPTK folders found, or in the library folder of Wine.
pub(crate) fn current_dir(install: &CrossOverInstall) -> Option<PathBuf> {
    let lib = install
        .gptk
        .first()
        .and_then(|gptk| gptk.dir.parent())
        .or_else(|| install.wine_unix_dir.as_deref()?.parent()?.parent())?;
    Some(lib.join(CURRENT_DIR))
}

/// The `apple_crossarchitecture` folder beside the GPTK folder `dir`.
pub(crate) fn cross_dir(dir: &Path) -> PathBuf {
    dir.with_file_name(CROSS_DIR)
}

/// The Windows DLLs of the GPTK or CrossArchitecture folder `dir`, by name
/// (an Arm one's under its folder, as `aarch64-windows/dxgi.dll`), with
/// whose signature each carries; `root` tells Cuvee's apart.
pub(crate) fn dlls(dir: &Path, root: Option<&Certificate>) -> Vec<DllSignature> {
    let mut found = Vec::new();
    for (folder, prefix) in [
        (WINDOWS_DIR, None),
        (ARM_WINDOWS_DIR, Some(ARM_WINDOWS_DIR)),
    ] {
        let Ok(entries) = fs::read_dir(dir.join(WINE).join(folder)) else {
            continue;
        };
        found.extend(
            entries
                .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                .filter(|path| path.extension().is_some_and(|ext| ext == DLL))
                .map(|path| {
                    let name = path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    DllSignature {
                        label: prefix.map_or_else(|| name.clone(), |p| format!("{p}/{name}")),
                        state: signature_of(&path, root),
                        path,
                    }
                }),
        );
    }
    found.sort_by(|a, b| a.label.cmp(&b.label));
    found
}

fn signature_of(path: &Path, root: Option<&Certificate>) -> SignatureState {
    match fs::read(path) {
        Ok(data) => authenticode::signature_state(&data, root)
            .unwrap_or_else(|e| SignatureState::Invalid { why: e.to_string() }),
        Err(e) => SignatureState::Invalid {
            why: format!("it could not be read: {e}"),
        },
    }
}

/// Where the GPTK folder `dir` of `install` came from, judged from what is
/// on disk.
pub(crate) fn source(
    paths: &Paths,
    install: &CrossOverInstall,
    dir: &Path,
    dlls: &[DllSignature],
) -> GptkSource {
    let record = (kind(dir) == GptkKind::Current)
        .then(|| paths.installed_gptk(&install.name, &install.version));
    judged(record.as_deref(), || ours(dir), dir, dlls)
}

/// Where the CrossArchitecture folder `cross` of `install` came from,
/// judged as a GPTK folder is; `root` tells Cuvee's signature apart.
pub(crate) fn cross_source(
    paths: &Paths,
    install: &CrossOverInstall,
    cross: &Path,
    root: Option<&Certificate>,
) -> GptkSource {
    let record = paths.installed_cross_architecture(&install.name, &install.version);
    judged(
        Some(&record),
        || Manifest::of_tree(cross, None),
        cross,
        &dlls(cross, root),
    )
}

/// Where the folder `dir` came from: Cuvee's when `record` holds what
/// `now` reads, an earlier tool's by its stamp, else by whose signature
/// its DLLs carry.
fn judged(
    record: Option<&Path>,
    now: impl FnOnce() -> Result<Manifest, String>,
    dir: &Path,
    dlls: &[DllSignature],
) -> GptkSource {
    if let Some(record) = record
        && let Ok(Some(manifest)) = Manifest::read(record)
        && manifest.files == now().map(|m| m.files).unwrap_or_default()
    {
        return GptkSource::Cuvee {
            release: manifest.release.unwrap_or_default(),
        };
    }
    if let Ok(stamp) = fs::read_to_string(dir.join(STAMP)) {
        return GptkSource::EarlierTool {
            stamp: stamp.trim().to_owned(),
        };
    }
    if dlls.is_empty() {
        return GptkSource::Unrecognised {
            reason: format!("it holds no Windows DLLs in {WINE}"),
        };
    }
    match dlls.iter().find(|dll| dll.state != SignatureState::Others) {
        None => GptkSource::CodeWeavers,
        Some(dll) => GptkSource::Unrecognised {
            reason: match &dll.state {
                SignatureState::Unsigned => format!("{} is not signed", dll.label),
                SignatureState::Ours => format!(
                    "{} is signed by Cuvee, but Cuvee has no record of installing this folder",
                    dll.label
                ),
                SignatureState::Invalid { why } => {
                    format!("{}'s signature is broken: {why}", dll.label)
                }
                SignatureState::Others => String::new(),
            },
        },
    }
}

/// Whether CrossOver's own tree is kept for `install`'s version.
pub(crate) fn original_kept(paths: &Paths, install: &CrossOverInstall) -> bool {
    kept_dir(paths, install).is_dir()
}

fn kept_dir(paths: &Paths, install: &CrossOverInstall) -> PathBuf {
    paths
        .originals(&install.name, &install.version)
        .join(KEPT_DIR)
}

fn kept_manifest(paths: &Paths, install: &CrossOverInstall) -> PathBuf {
    paths
        .originals(&install.name, &install.version)
        .join(KEPT_MANIFEST)
}

/// Whether CrossOver's own CrossArchitecture is kept for `install`'s
/// version.
pub(crate) fn cross_kept(paths: &Paths, install: &CrossOverInstall) -> bool {
    kept_cross_dir(paths, install).is_dir()
}

fn kept_cross_dir(paths: &Paths, install: &CrossOverInstall) -> PathBuf {
    paths
        .originals(&install.name, &install.version)
        .join(KEPT_CROSS_DIR)
}

fn kept_cross_manifest(paths: &Paths, install: &CrossOverInstall) -> PathBuf {
    paths
        .originals(&install.name, &install.version)
        .join(KEPT_CROSS_MANIFEST)
}

/// The record of a tree Cuvee installed: every file but those the identity
/// patch changes.
fn ours(dir: &Path) -> Result<Manifest, String> {
    let mut manifest = Manifest::of_tree(dir, None)?;
    for file in IDENTITY_FILES {
        manifest.files.remove(file);
    }
    Ok(manifest)
}

/// D3DMetal of the GPTK folder `dir` of `install`, with the sites of
/// `identity`.
pub(crate) fn d3dmetal_of(
    paths: &Paths,
    install: &CrossOverInstall,
    identity: &GpuIdentity,
    dir: &Path,
) -> Result<Target, String> {
    let gptk = GptkDir {
        dir: dir.to_path_buf(),
        d3dmetal_version: None,
    };
    install
        .d3dmetal_target(paths, &gptk, identity)
        .map_err(|e| e.to_string())
}

/// What one install or restore needs besides what it puts in.
pub(crate) struct Work<'a> {
    pub paths: &'a Paths,
    pub install: &'a CrossOverInstall,
    /// D3DMetal of a GPTK folder of the install, as the identity patch
    /// sees it ([`d3dmetal_of`] outside tests).
    pub d3dmetal: &'a dyn Fn(&Path) -> Result<Target, String>,
    pub signer: &'a dyn Signer,
    /// Hears a line for the log.
    pub log: &'a dyn Fn(&str),
}

/// How an install or restore ended without failing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Done {
    Changed,
    /// Nothing needed doing; the reason says why.
    Unchanged(String),
}

/// Why an install or restore stopped. A refusal changed nothing; a failure
/// says what was put back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stop {
    Refused(String),
    Failed(String),
}

impl Work<'_> {
    fn dir(&self) -> Result<PathBuf, Stop> {
        current_dir(self.install).ok_or_else(|| {
            Stop::Refused(format!(
                "{} has no library folder to install GPTK into.",
                self.install.name
            ))
        })
    }

    fn d3dmetal(&self, dir: &Path) -> Result<Target, Stop> {
        (self.d3dmetal)(dir).map_err(Stop::Failed)
    }

    fn repair(&self, dir: &Path) -> Result<(), Stop> {
        for line in tree::repair_all(&[dir, &cross_dir(dir)]).map_err(Stop::Failed)? {
            (self.log)(&line);
        }
        Ok(())
    }
}

/// What an install does to the `apple_crossarchitecture` beside
/// `apple_gptk`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cross {
    /// Leaves it as it is.
    Leave,
    /// Puts in the payload's CrossArchitecture, first keeping CrossOver's
    /// own when `keep`.
    Payload { keep: bool },
    /// Puts back CrossOver's own, kept when Cuvee's went in, since the
    /// release being installed carries none.
    Kept,
}

/// What installing `payload` does to `cross`, logging why when it leaves
/// a folder it might have changed. Refused where CrossOver's own is another
/// than the one kept for its version.
fn cross_plan(
    work: &Work,
    payload: &Payload,
    cross: &Path,
    root: &Certificate,
) -> Result<Cross, Stop> {
    let kept = cross_kept(work.paths, work.install);
    if payload.arm {
        if !cross.is_dir() {
            (work.log)(&format!(
                "CrossArchitecture: not installed, since {} has no lib/{CROSS_DIR} to read it from",
                work.install.name
            ));
            return Ok(Cross::Leave);
        }
        let source = cross_source(work.paths, work.install, cross, Some(root));
        let kept_dir = kept_cross_dir(work.paths, work.install);
        let record = kept_cross_manifest(work.paths, work.install);
        if kept
            && source == GptkSource::CodeWeavers
            && !tree::is_kept(cross, &kept_dir, &record, &[]).map_err(Stop::Failed)?
        {
            return Err(Stop::Refused(tree::another_is_kept(
                &format!("{}'s own CrossArchitecture", work.install.name),
                &kept_dir,
            )));
        }
        if let GptkSource::Unrecognised { reason } = &source {
            (work.log)(&format!(
                "{}: replaced without being kept, since it is not CrossOver's own: {reason}",
                cross.display()
            ));
        }
        return Ok(Cross::Payload {
            keep: source == GptkSource::CodeWeavers && !kept,
        });
    }
    if !cross.is_dir()
        || !matches!(
            cross_source(work.paths, work.install, cross, Some(root)),
            GptkSource::Cuvee { .. }
        )
    {
        return Ok(Cross::Leave);
    }
    if kept {
        return Ok(Cross::Kept);
    }
    (work.log)(&format!(
        "{}: Cuvee's CrossArchitecture stays, since CrossOver's own was never kept",
        cross.display()
    ));
    Ok(Cross::Leave)
}

/// Installs `payload`, Apple's release `version`, into the `apple_gptk` of
/// `work.install`, and its CrossArchitecture into `apple_crossarchitecture`
/// as [`cross_plan`] decides, signing their DLLs with `chain`. The record
/// names the release by its version as the listing writes it, such as
/// `4.0 beta 3`, which is what the app compares with the listing.
pub(crate) fn install(
    work: &Work,
    payload: &Payload,
    version: &GptkVersion,
    verifier: &dyn Verifier,
    chain: &SigningIdentity,
) -> Result<Done, Stop> {
    let release = version.to_string();
    let release = release.as_str();
    let dir = work.dir()?;
    work.repair(&dir)?;
    let cross = cross_dir(&dir);
    let cross_plan = cross_plan(work, payload, &cross, chain.root())?;
    let before = dlls(&dir, Some(chain.root()));
    let source = source(work.paths, work.install, &dir, &before);
    let target = work.d3dmetal(&dir)?;
    let kept = kept_dir(work.paths, work.install);
    let own = source == GptkSource::CodeWeavers;
    let keep = own && !kept.exists();
    // D3DMetal and its signature may carry the identity, so they say
    // nothing of the build here.
    let record = kept_manifest(work.paths, work.install);
    if own
        && !keep
        && !tree::is_kept(&dir, &kept, &record, &IDENTITY_FILES).map_err(Stop::Failed)?
    {
        return Err(Stop::Refused(tree::another_is_kept(
            &format!("{}'s own GPTK", work.install.name),
            &kept,
        )));
    }
    let current = current_original(&target, &dir);
    let original = if keep {
        current.clone().map_err(|reason| {
            Stop::Refused(format!(
                "CrossOver's own GPTK cannot be kept, because its D3DMetal carries the identity and {reason}"
            ))
        })?
    } else {
        fs::read(kept.join(IDENTITY_FILES[0])).ok()
    };
    // D3DMetal's identity original is redundant where the kept GPTK tree
    // holds it for good, or where it is the original of a tree Cuvee
    // installed: Apple's file, which comes again with its download.
    let cuvee = matches!(source, GptkSource::Cuvee { .. });
    let kept_holds_it = redundant_keep(&target, original.as_ref());
    let retire = kept_holds_it || cuvee && redundant_keep(&target, current.ok().flatten().as_ref());
    let incoming_d3dmetal = payload
        .external()
        .join(FRAMEWORK)
        .join("Versions/A/D3DMetal");
    let new_d3dmetal = fs::read(&incoming_d3dmetal).map_err(|e| {
        Stop::Failed(format!(
            "{} could not be read: {e}",
            incoming_d3dmetal.display()
        ))
    })?;
    if let Some(reason) = patch::keep_refusal(&target, new_d3dmetal)
        && !retire
    {
        return Err(Stop::Refused(reason));
    }
    if keep {
        keep_tree(work, &dir, &kept, original.as_ref())?;
    }
    if cross_plan == (Cross::Payload { keep: true }) {
        keep_cross(work, &cross)?;
    }
    if retire {
        let why = if kept_holds_it {
            KEPT_TREE_HOLDS_IT
        } else {
            DOWNLOAD_BRINGS_IT
        };
        retire_keep(work, &target, why)?;
    }
    let keep_existed = target.keep.binary.exists();
    let incoming = tree::incoming(&dir);
    let incoming_cross = tree::incoming(&cross);
    let incomings = [incoming.as_path(), incoming_cross.as_path()];
    let staged = stage(
        work,
        payload,
        &incoming,
        verifier,
        chain,
        &target.moved(&dir, &incoming),
    )
    .and_then(|()| match cross_plan {
        Cross::Leave => Ok(()),
        Cross::Payload { .. } => stage_cross(work, payload, &incoming_cross, verifier, chain),
        Cross::Kept => stage_kept_cross(work, &incoming_cross),
    })
    .and_then(|()| ours(&incoming).map_err(Stop::Failed));
    let manifest = match staged {
        Ok(mut manifest) => {
            manifest.release = Some(release.to_owned());
            manifest
        }
        Err(stop) => {
            return Err(abandon(
                &incomings,
                &target,
                keep_existed,
                &work.paths.keep_root,
                stop,
            ));
        }
    };
    let swapped = match cross_plan {
        Cross::Leave => tree::swap(&dir),
        Cross::Payload { .. } | Cross::Kept => tree::swap_all(&[&dir, &cross]),
    };
    match swapped {
        Ok(note) => {
            if let Some(note) = note {
                (work.log)(&note);
            }
        }
        Err(why) => {
            let stop = Stop::Failed(why);
            return Err(abandon(
                &incomings,
                &target,
                keep_existed,
                &work.paths.keep_root,
                stop,
            ));
        }
    }
    let record = work
        .paths
        .installed_gptk(&work.install.name, &work.install.version);
    if let Err(why) = manifest.write(&record) {
        (work.log)(&format!(
            "the record of what was installed could not be written ({why}); the folder will read as unrecognised"
        ));
    }
    let cross_record = work
        .paths
        .installed_cross_architecture(&work.install.name, &work.install.version);
    let recorded = match cross_plan {
        Cross::Leave => Ok(()),
        Cross::Payload { .. } => Manifest::of_tree(&cross, Some(release.to_owned()))
            .and_then(|manifest| manifest.write(&cross_record)),
        Cross::Kept => fsx::remove_if_present(&cross_record),
    };
    if let Err(why) = recorded {
        (work.log)(&format!(
            "the record of the CrossArchitecture installed could not be written ({why}); {} will read as unrecognised",
            cross.display()
        ));
    }
    Ok(Done::Changed)
}

/// The bytes of the original of the D3DMetal in the tree at `dir`: the file
/// itself, or the identity original kept for it. `None` when there is no
/// D3DMetal; `Err` names why its original cannot be found.
fn current_original(target: &Target, dir: &Path) -> Result<Option<Vec<u8>>, String> {
    let Ok(current) = fs::read(dir.join(IDENTITY_FILES[0])) else {
        return Ok(None);
    };
    match patch::original_of(target, current.clone())? {
        None => Ok(Some(current)),
        Some(files) => fs::read(&files.binary)
            .map(Some)
            .map_err(|e| format!("{} could not be read: {e}", files.binary.display())),
    }
}

/// Whether the identity original kept for D3DMetal is the same file as the
/// original GPTK tree's D3DMetal, so it need not stay kept apart.
fn redundant_keep(target: &Target, original: Option<&Vec<u8>>) -> bool {
    match (fs::read(&target.keep.binary), original) {
        (Ok(kept), Some(original)) => &kept == original,
        _ => false,
    }
}

/// Keeps CrossOver's tree at `dir` under `kept`, whole or not at all, with
/// D3DMetal's original files in place of identity-patched ones.
fn keep_tree(work: &Work, dir: &Path, kept: &Path, original: Option<&Vec<u8>>) -> Result<(), Stop> {
    let building = tree::incoming(kept);
    let _ = fs::remove_dir_all(&building);
    let result = (|| {
        if let Some(parent) = kept.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("{} could not be created: {e}", parent.display()))?;
        }
        tree::copy(dir, &building)?;
        let target = (work.d3dmetal)(dir)?;
        let current = fs::read(&target.installed.binary).unwrap_or_default();
        if let Some(files) = patch::original_of(&target, current)? {
            put_original(&target, &files, dir, &building)?;
        }
        let d3dmetal = fs::read(building.join(IDENTITY_FILES[0])).ok();
        if d3dmetal.as_ref() != original {
            return Err("the copy's D3DMetal is not the original".to_owned());
        }
        Manifest::of_tree(&building, None)?.write(&kept_manifest(work.paths, work.install))?;
        fs::rename(&building, kept)
            .map_err(|e| format!("{} could not be created: {e}", kept.display()))
    })();
    match result {
        Ok(()) => {
            (work.log)(&format!("kept CrossOver's own GPTK in {}", kept.display()));
            Ok(())
        }
        Err(why) => {
            let _ = fs::remove_dir_all(&building);
            let _ = fs::remove_file(kept_manifest(work.paths, work.install));
            Err(Stop::Failed(format!(
                "CrossOver's own GPTK could not be kept: {why}"
            )))
        }
    }
}

/// Keeps CrossOver's own CrossArchitecture at `cross`, whole or not at
/// all, with a record of what it holds.
fn keep_cross(work: &Work, cross: &Path) -> Result<(), Stop> {
    let kept = kept_cross_dir(work.paths, work.install);
    let record = kept_cross_manifest(work.paths, work.install);
    let building = tree::incoming(&kept);
    let _ = fs::remove_dir_all(&building);
    let result = (|| {
        if let Some(parent) = kept.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("{} could not be created: {e}", parent.display()))?;
        }
        tree::copy(cross, &building)?;
        let manifest = Manifest::of_tree(&building, None)?;
        if !manifest.matches(cross)? {
            return Err("the copy differs from the folder".to_owned());
        }
        manifest.write(&record)?;
        fs::rename(&building, &kept)
            .map_err(|e| format!("{} could not be created: {e}", kept.display()))
    })();
    match result {
        Ok(()) => {
            (work.log)(&format!(
                "kept CrossOver's own CrossArchitecture in {}",
                kept.display()
            ));
            Ok(())
        }
        Err(why) => {
            let _ = fs::remove_dir_all(&building);
            let _ = fs::remove_file(&record);
            Err(Stop::Failed(format!(
                "CrossOver's own CrossArchitecture could not be kept: {why}"
            )))
        }
    }
}

/// Copies the kept CrossArchitecture to `incoming`, refusing a kept copy
/// that changed since it was kept.
fn stage_kept_cross(work: &Work, incoming: &Path) -> Result<(), Stop> {
    let kept = kept_cross_dir(work.paths, work.install);
    let manifest = match Manifest::read(&kept_cross_manifest(work.paths, work.install)) {
        Ok(Some(manifest)) => manifest,
        Ok(None) => {
            return Err(Stop::Refused(format!(
                "The kept copy of CrossOver's own CrossArchitecture in {} has no record, so neither folder was changed.",
                kept.display()
            )));
        }
        Err(why) => return Err(Stop::Failed(why)),
    };
    if !manifest.matches(&kept).map_err(Stop::Failed)? {
        return Err(Stop::Refused(format!(
            "The kept copy of CrossOver's own CrossArchitecture in {} has changed since it was kept, so neither folder was changed.",
            kept.display()
        )));
    }
    tree::copy(&kept, incoming)
        .and_then(|()| {
            if manifest.matches(incoming)? {
                Ok(())
            } else {
                Err("the copy differs from the kept tree".into())
            }
        })
        .map_err(|why| {
            Stop::Failed(format!(
                "CrossOver's own CrossArchitecture could not be copied: {why}"
            ))
        })
}

/// Builds the new CrossArchitecture at `incoming` from `payload`: its
/// DLL signed with Cuvee's chain, the framework checked for Apple's
/// signature again.
fn stage_cross(
    work: &Work,
    payload: &Payload,
    incoming: &Path,
    verifier: &dyn Verifier,
    chain: &SigningIdentity,
) -> Result<(), Stop> {
    payload
        .copy_cross_to(incoming)
        .map_err(|e| Stop::Failed(e.to_string()))?;
    sign_dlls(work, incoming, chain)?;
    verifier
        .verify_apple(&incoming.join(EXTERNAL).join(CROSS_FRAMEWORK))
        .map_err(|why| {
            Stop::Refused(format!(
                "CrossArchitecture does not carry Apple's signature after the copy ({why}), so it was not installed."
            ))
        })
}

/// Copies the kept original files of D3DMetal over their patched copies in
/// `copy`, a copy of `dir`.
fn put_original(target: &Target, files: &Files, dir: &Path, copy: &Path) -> Result<(), String> {
    let installed = std::iter::once(&target.installed.binary).chain(&target.installed.companions);
    let originals = std::iter::once(&files.binary).chain(&files.companions);
    for (installed, original) in installed.zip(originals) {
        let at = copy.join(
            installed
                .strip_prefix(dir)
                .map_err(|_| format!("{} is outside {}", installed.display(), dir.display()))?,
        );
        if original.exists() {
            fsx::copy_atomically(original, &at).map_err(|e| e.to_string())?;
        } else {
            fsx::remove_if_present(&at)?;
        }
    }
    Ok(())
}

/// Why D3DMetal's identity original need not stay kept: the kept GPTK
/// tree holds the same file.
const KEPT_TREE_HOLDS_IT: &str = "since the kept GPTK holds the same file";
/// Why D3DMetal's identity original need not stay kept: it is the original
/// of Apple's GPTK, which its download brings again.
const DOWNLOAD_BRINGS_IT: &str = "since it is the original of the Apple GPTK being replaced, which comes again with its download";

/// Removes D3DMetal's kept identity original, which is redundant for the
/// reason `why` gives, so another build's original can be kept.
fn retire_keep(work: &Work, target: &Target, why: &str) -> Result<(), Stop> {
    for file in std::iter::once(&target.keep.binary).chain(&target.keep.companions) {
        fsx::remove_if_present(file).map_err(Stop::Failed)?;
    }
    (work.log)(&format!(
        "{}: no longer kept apart, {why}",
        target.keep.binary.display()
    ));
    Ok(())
}

/// Builds the new tree at `incoming` from `payload`, `staged` being its
/// D3DMetal as the identity patch sees it there.
fn stage(
    work: &Work,
    payload: &Payload,
    incoming: &Path,
    verifier: &dyn Verifier,
    chain: &SigningIdentity,
    staged: &Target,
) -> Result<(), Stop> {
    payload
        .copy_to(incoming)
        .map_err(|e| Stop::Failed(e.to_string()))?;
    for (folder, extension) in [
        (WINDOWS_DIR, DLL),
        (UNIX_DIR, SO),
        (ARM_WINDOWS_DIR, DLL),
        (ARM_UNIX_DIR, SO),
    ] {
        let folder = incoming.join(WINE).join(folder);
        let from = folder.join(format!("{NVNGX_ON_METALFX}.{extension}"));
        if from.exists() {
            fsx::rename(&from, &folder.join(format!("{NVNGX}.{extension}")))
                .map_err(|e| Stop::Failed(e.to_string()))?;
        }
    }
    sign_dlls(work, incoming, chain)?;
    verifier
        .verify_apple(&incoming.join(EXTERNAL).join(FRAMEWORK))
        .map_err(|why| {
            Stop::Refused(format!(
                "D3DMetal does not carry Apple's signature after the copy ({why}), so it was not installed."
            ))
        })?;
    let report = patch::apply(staged, work.signer);
    match (&report.before, &report.outcome) {
        (_, Outcome::Patched | Outcome::Unchanged | Outcome::Resigned) => Ok(()),
        (FileState::Unrecognised { reason, .. }, Outcome::Refused { .. }) => {
            (work.log)(&format!(
                "D3DMetal: installed without the identity, since {reason}"
            ));
            Ok(())
        }
        (_, Outcome::Refused { reason }) => Err(Stop::Refused(reason.clone())),
        (_, Outcome::Failed { reason }) => Err(Stop::Failed(reason.clone())),
        (_, other) => Err(Stop::Failed(format!("D3DMetal: unexpected {other:?}"))),
    }
}

/// Signs every unsigned Windows DLL of the new tree at `incoming` with
/// Cuvee's chain, refusing one whose signature is broken.
fn sign_dlls(work: &Work, incoming: &Path, chain: &SigningIdentity) -> Result<(), Stop> {
    for dll in dlls(incoming, Some(chain.root())) {
        match dll.state {
            SignatureState::Unsigned => {
                let data = fsx::read(&dll.path).map_err(|e| Stop::Failed(e.to_string()))?;
                let signed = authenticode::sign_pe(&data, chain)
                    .map_err(|e| Stop::Failed(format!("{} could not be signed: {e}", dll.label)))?;
                fsx::write_atomically(&dll.path, &signed, None)
                    .map_err(|e| Stop::Failed(e.to_string()))?;
                (work.log)(&format!("{}: signed", dll.label));
            }
            SignatureState::Ours | SignatureState::Others => {}
            SignatureState::Invalid { why } => {
                return Err(Stop::Refused(format!(
                    "The image's {} carries a broken signature ({why}), so it was not installed.",
                    dll.label
                )));
            }
        }
    }
    if let Some(dll) = dlls(incoming, Some(chain.root()))
        .into_iter()
        .find(|dll| !matches!(dll.state, SignatureState::Ours | SignatureState::Others))
    {
        return Err(Stop::Failed(format!(
            "{} does not carry a signature after signing ({:?})",
            dll.label, dll.state
        )));
    }
    Ok(())
}

/// Undoes what building the new trees left: the trees, and D3DMetal's
/// identity original if this install kept it, with the folders made for
/// it under `keep_root` once empty.
fn abandon(
    incomings: &[&Path],
    target: &Target,
    keep_existed: bool,
    keep_root: &Path,
    stop: Stop,
) -> Stop {
    for incoming in incomings {
        let _ = fs::remove_dir_all(incoming);
    }
    if !keep_existed {
        for file in std::iter::once(&target.keep.binary).chain(&target.keep.companions) {
            let _ = fsx::remove_if_present(file);
            // Each removal stops at the first folder that is not empty.
            for dir in file.ancestors().skip(1) {
                if !dir.starts_with(keep_root) || fs::remove_dir(dir).is_err() {
                    break;
                }
            }
        }
    }
    stop
}

/// Puts back CrossOver's own trees kept for this version: its GPTK, and
/// its CrossArchitecture where that was kept, in one swap.
pub(crate) fn restore(work: &Work) -> Result<Done, Stop> {
    let dir = work.dir()?;
    work.repair(&dir)?;
    let kept = kept_dir(work.paths, work.install);
    let manifest = match Manifest::read(&kept_manifest(work.paths, work.install)) {
        Ok(Some(manifest)) if kept.is_dir() => manifest,
        Ok(_) => {
            return Err(Stop::Refused(format!(
                "{} {}'s own GPTK was never kept, so there is nothing to put back. Reinstalling CrossOver brings it back.",
                work.install.name, work.install.version
            )));
        }
        Err(why) => return Err(Stop::Failed(why)),
    };
    if !manifest.matches(&kept).map_err(Stop::Failed)? {
        return Err(Stop::Refused(format!(
            "The kept copy of CrossOver's own GPTK in {} has changed since it was kept, so it was not put back.",
            kept.display()
        )));
    }
    let cross = cross_dir(&dir);
    let cross_manifest = if cross_kept(work.paths, work.install) {
        Manifest::read(&kept_cross_manifest(work.paths, work.install)).map_err(Stop::Failed)?
    } else {
        None
    };
    let gptk_back = !manifest.matches(&dir).unwrap_or(false);
    let cross_back = cross_manifest
        .as_ref()
        .is_some_and(|manifest| !manifest.matches(&cross).unwrap_or(false));
    if !gptk_back && !cross_back {
        return Ok(Done::Unchanged(
            "it already holds CrossOver's own GPTK".into(),
        ));
    }
    let target = work.d3dmetal(&dir)?;
    let replaced = current_original(&target, &dir).ok().flatten();
    let incoming = tree::incoming(&dir);
    let incoming_cross = tree::incoming(&cross);
    let discard = || {
        let _ = fs::remove_dir_all(&incoming);
        let _ = fs::remove_dir_all(&incoming_cross);
    };
    if gptk_back {
        let staged = tree::copy(&kept, &incoming).and_then(|()| {
            if manifest.matches(&incoming)? {
                Ok(())
            } else {
                Err("the copy differs from the kept tree".into())
            }
        });
        if let Err(why) = staged {
            discard();
            return Err(Stop::Failed(format!(
                "CrossOver's own GPTK could not be copied: {why}"
            )));
        }
    }
    if cross_back && let Err(stop) = stage_kept_cross(work, &incoming_cross) {
        discard();
        return Err(stop);
    }
    let changed: Vec<&Path> = [(gptk_back, dir.as_path()), (cross_back, cross.as_path())]
        .into_iter()
        .filter_map(|(back, dir)| back.then_some(dir))
        .collect();
    if let Some(note) = tree::swap_all(&changed).map_err(|why| {
        discard();
        Stop::Failed(why)
    })? {
        (work.log)(&note);
    }
    let records = [
        (
            true,
            work.paths
                .installed_gptk(&work.install.name, &work.install.version),
        ),
        (
            cross_back,
            work.paths
                .installed_cross_architecture(&work.install.name, &work.install.version),
        ),
    ];
    for (_, record) in records.iter().filter(|(back, _)| *back) {
        if let Err(why) = fsx::remove_if_present(record) {
            (work.log)(&why);
        }
    }
    // D3DMetal's identity original kept for the build just removed would
    // stop the identity from being applied to the build put back; that
    // build is Apple's and comes again with its download.
    if redundant_keep(&target, replaced.as_ref()) {
        let restored = fs::read(&target.installed.binary).ok();
        if restored != replaced {
            retire_keep(work, &target, DOWNLOAD_BRINGS_IT).map_err(|stop| match stop {
                Stop::Refused(why) | Stop::Failed(why) => {
                    Stop::Failed(format!("CrossOver's own GPTK is back, but {why}"))
                }
            })?;
        }
    }
    Ok(Done::Changed)
}

/// Made-up GPTK trees for tests: DLLs built byte by byte, signed by a
/// made-up vendor or not at all, and a D3DMetal that is a small Mach-O
/// with one identity site found by its bytes.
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
    use crate::fsx::fs;
    use std::os::unix::fs::symlink;
    use std::path::Path;

    use super::{DLL, SO};
    use crate::authenticode::{self, testing::dll};
    use crate::gptk::payload::{
        ARM_UNIX_DIR, ARM_WINDOWS_DIR, CROSS_FRAMEWORK, CROSS_MODULE, EXTERNAL, FRAMEWORK,
        UNIX_DIR, WINDOWS_DIR, WINE,
    };
    use crate::macho::testing::image;
    use crate::ray_tracing::d3dmetal::testing::shared;
    use crate::signing::SigningIdentity;
    use crate::signing::testing::foreign_identity;

    /// D3DMetal's made-up identity site: as the vendor ships it, and patched.
    pub(crate) const ORIGINAL_SITE: &[u8; 4] = b"ORIG";
    pub(crate) const IDENTITY_SITE: &[u8; 4] = b"CURR";
    /// Bytes where no site is found: a build the engine has no sites for.
    pub(crate) const UNKNOWN_SITE: &[u8; 4] = b"XXXX";
    /// The Wine modules a GPTK tree holds besides DLSS.
    pub(crate) const MODULES: [&str; 6] =
        ["d3d10", "d3d11", "d3d12", "d3d12core", "dxgi", "nvapi64"];
    pub(crate) const DLSS_IN_IMAGE: &str = "nvngx-on-metalfx";
    /// Tells an Arm DLL from its x86_64 twin in a made-up tree.
    const ARM_VARIANT: u8 = 0x40;
    pub(crate) const DLSS: &str = "nvngx";

    /// D3DMetal with `site` at its identity site; `build` changes a byte
    /// outside it, making another build.
    pub(crate) fn d3dmetal(site: &[u8; 4], build: u8) -> Vec<u8> {
        let mut text = vec![0u8; 64];
        text[32..36].copy_from_slice(site);
        text[60] = build;
        image(&text, b"made-up signature")
    }

    /// A DLL signed by `by`, or unsigned.
    pub(crate) fn signed_dll(by: Option<&SigningIdentity>, variant: u8) -> Vec<u8> {
        let mut data = dll();
        let last = data.len() - 1;
        data[last] = variant;
        match by {
            Some(chain) => authenticode::sign_pe(&data, chain).unwrap(),
            None => data,
        }
    }

    /// How a made-up GPTK tree is made.
    pub(crate) struct Gptk<'a> {
        /// Signs every DLL but DLSS; `None` leaves them unsigned.
        pub(crate) modules: Option<&'a SigningIdentity>,
        pub(crate) d3dmetal: Vec<u8>,
        /// Whether its `libd3dshared.dylib` opens the file a variable names
        /// in D3DMetal's place, as GPTK 4's do.
        pub(crate) opens_another: bool,
        pub(crate) dlss: &'a str,
        /// Changes every DLL's content, telling trees apart.
        pub(crate) variant: u8,
    }

    impl Gptk<'_> {
        /// CrossOver's own: everything signed by the vendor.
        pub(crate) fn crossover(site: &[u8; 4], build: u8) -> Gptk<'static> {
            Gptk {
                modules: Some(foreign_identity()),
                d3dmetal: d3dmetal(site, build),
                opens_another: false,
                dlss: DLSS,
                variant: 1,
            }
        }

        /// Apple's image: DLLs unsigned but DLSS, under its MetalFX name.
        pub(crate) fn image(site: &[u8; 4], build: u8) -> Gptk<'static> {
            Gptk {
                modules: None,
                d3dmetal: d3dmetal(site, build),
                opens_another: false,
                dlss: DLSS_IN_IMAGE,
                variant: 2,
            }
        }

        /// Writes the tree's `external` and `wine` under `dir`.
        pub(crate) fn write(&self, dir: &Path) {
            let framework = dir.join(EXTERNAL).join(FRAMEWORK);
            fs::create_dir_all(framework.join("Versions/A/_CodeSignature")).unwrap();
            fs::write(framework.join("Versions/A/D3DMetal"), &self.d3dmetal).unwrap();
            fs::write(
                framework.join("Versions/A/_CodeSignature/CodeResources"),
                [
                    b"resources ".as_slice(),
                    &self.d3dmetal[self.d3dmetal.len() - 4..],
                ]
                .concat(),
            )
            .unwrap();
            symlink("A", framework.join("Versions/Current")).unwrap();
            symlink("Versions/Current/D3DMetal", framework.join("D3DMetal")).unwrap();
            fs::write(
                dir.join(EXTERNAL).join("libd3dshared.dylib"),
                shared(self.opens_another, self.variant),
            )
            .unwrap();
            self.write_wine(dir, [WINDOWS_DIR, UNIX_DIR], self.variant);
        }

        /// Writes the tree's Arm half under `dir` too: `wine`'s aarch64
        /// folders, and with `cross` CrossArchitecture's parts, as Apple's
        /// image holds them.
        pub(crate) fn write_arm(&self, dir: &Path, cross: bool) {
            let variant = self.variant ^ ARM_VARIANT;
            self.write_wine(dir, [ARM_WINDOWS_DIR, ARM_UNIX_DIR], variant);
            if cross {
                write_cross(dir, self.modules, self.variant);
            }
        }

        fn write_wine(&self, dir: &Path, [windows, unix]: [&str; 2], variant: u8) {
            for (folder, extension) in [(windows, DLL), (unix, SO)] {
                let folder = dir.join(WINE).join(folder);
                fs::create_dir_all(&folder).unwrap();
                for module in MODULES.iter().chain([&self.dlss]) {
                    let path = folder.join(format!("{module}.{extension}"));
                    if extension == SO {
                        fs::write(path, [variant]).unwrap();
                        continue;
                    }
                    let by = if *module == self.dlss {
                        Some(foreign_identity())
                    } else {
                        self.modules
                    };
                    fs::write(path, signed_dll(by, variant)).unwrap();
                }
            }
        }
    }

    /// CrossArchitecture's parts under `dir`, as CrossOver's
    /// `apple_crossarchitecture` and Apple's image hold them: its DLL
    /// signed by `by` or unsigned, `variant` telling builds apart.
    pub(crate) fn write_cross(dir: &Path, by: Option<&SigningIdentity>, variant: u8) {
        let framework = dir.join(EXTERNAL).join(CROSS_FRAMEWORK);
        fs::create_dir_all(framework.join("Versions/A")).unwrap();
        fs::write(framework.join("Versions/A/CrossArchitecture"), [variant]).unwrap();
        symlink("A", framework.join("Versions/Current")).unwrap();
        for (folder, extension) in [(ARM_WINDOWS_DIR, DLL), (ARM_UNIX_DIR, SO)] {
            let folder = dir.join(WINE).join(folder);
            fs::create_dir_all(&folder).unwrap();
            let path = folder.join(format!("{CROSS_MODULE}.{extension}"));
            if extension == SO {
                fs::write(path, [variant]).unwrap();
            } else {
                fs::write(path, signed_dll(by, variant)).unwrap();
            }
        }
    }
}

#[cfg(test)]
mod tests;

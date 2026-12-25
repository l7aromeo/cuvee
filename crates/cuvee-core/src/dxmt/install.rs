//! A prepared DXMT build put into one runner's DXMT folder, and the
//! runner's own put back: CrossOver's `lib/dxmt`, or Yaagl's
//! `<data>/dxmt`, which its launcher copies from at every game launch.
//!
//! The rules, each tested in `install::tests`:
//!
//! 1. Before anything else, what an interrupted run left beside the folder
//!    is repaired ([`tree::repair`]).
//! 2. Every check that can refuse runs before the first change; a refusal
//!    changes nothing. A folder Cuvee cannot tell is refused.
//! 3. The vendor's folder is kept once per runner build, before it is
//!    first replaced, and a kept folder is never overwritten: where another
//!    of the vendor's is in place under the same version number, the install
//!    is refused. A folder an
//!    earlier tool built and signed is never kept: its files are not the
//!    vendor's, and the vendor's are gone. The install goes ahead and says
//!    so.
//! 4. The new folder is built beside the old one and takes its place in
//!    one swap; anything that fails before leaves the old folder as it was.
//!    CrossOver's is its current folder with `x86_64-windows`,
//!    `i386-windows` and `x86_64-unix` replaced by the build's, and
//!    `aarch64-windows` and `aarch64-unix` too when the CrossOver runs Arm
//!    bottles and the build has an arm64 half; otherwise its Arm builds
//!    stay. Yaagl's is the build's 64-bit DLLs and `winemetal.so` side by
//!    side, as the launcher lays it out. Each Windows folder gets the NVAPI
//!    of its processor and runner kind, and `d3d12.dll` only CrossOver,
//!    only when asked and the build's half has it.
//! 5. Restore puts back the kept folder of this runner build, checked
//!    against what was recorded when it was kept.

use crate::fsx::fs;
use std::path::{Path, PathBuf};

use x509_cert::Certificate;

use super::DxmtPayload;
use super::nvapi::{self, NvapiIdentity};
use super::payload::{
    AARCH64_UNIX, AARCH64_WINDOWS, I386_WINDOWS, X86_64_UNIX, X86_64_WINDOWS, windows_folder,
};
use crate::authenticode::{self, SignatureState};
use crate::crossover::CrossOverInstall;
use crate::fsx;
use crate::gptk::DllSignature;
use crate::gptk::install::{Done, Stop};
use crate::gptk::tree::{self, Manifest};
use crate::identity::Card;
use crate::paths::Paths;
use crate::runner::{Arch, RunnerKind};
use crate::yaagl::YaaglInstall;

/// A runner's DXMT folder, and the names of the kept original and its
/// record beside the other originals of the runner build.
const DXMT_DIR: &str = "dxmt";
const KEPT_MANIFEST: &str = "dxmt.json";
/// The files of a build that are not the same for every runner.
const NVAPI: &str = "nvapi64.dll";
const D3D12: &str = "d3d12.dll";
const UNIX_LIB: &str = "winemetal.so";
const DLL_EXTENSION: &str = "dll";
/// The subject an earlier tool's chain (`build-dxmt`) signed DXMT's DLLs
/// with, as RFC 4514 writes it, leaf first.
const EARLIER_TOOL_SIGNER: &str = "CN=DXMT Code Signing";
/// The runner build a Yaagl folder is kept under when its launcher has
/// stored no DXMT version.
const NO_VERSION: &str = "unversioned";

/// Where the DXMT in a runner's folder came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DxmtSource {
    /// As the runner's vendor put it there: CodeWeavers, or Yaagl's
    /// launcher.
    Vendor,
    /// Installed by Cuvee and unchanged since; `build` is a release's tag
    /// or a commit's short id.
    Cuvee { build: String },
    /// Built and signed by an earlier tool ("DXMT Code Signing").
    EarlierTool,
    /// None of these; the reason says what is unlike them.
    Unrecognised { why: String },
    /// The runner has no DXMT folder.
    Missing,
}

/// What a runner's DXMT folder holds, read from disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DxmtView {
    pub dir: PathBuf,
    pub source: DxmtSource,
    /// Whether the folder's NVAPI tells the runner's card.
    pub nvapi: NvapiIdentity,
    /// Whether `d3d12.dll` is in place; never on Yaagl, whose launcher
    /// does not copy it.
    pub d3d12: bool,
    /// Whether the vendor's folder is kept for this runner build.
    pub original_kept: bool,
    /// The folder's arm64 side, for Arm bottles; `None` when it has no
    /// `aarch64-windows`.
    pub arm64: Option<DxmtArmView>,
    /// Every Windows DLL of the folder, with whose signature it carries.
    pub dlls: Vec<DllSignature>,
}

/// What the arm64 side of a runner's DXMT folder holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DxmtArmView {
    /// Whether its NVAPI tells the runner's card.
    pub nvapi: NvapiIdentity,
    /// Whether its `d3d12.dll` is in place.
    pub d3d12: bool,
    /// Whether it is still CrossOver's own while the rest of the folder is
    /// Cuvee's build, which had no Arm files.
    pub crossover_s_own: bool,
}

/// One runner's DXMT folder and what Cuvee keeps for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    pub kind: RunnerKind,
    /// The runner as people read it, for messages.
    pub name: String,
    pub dir: PathBuf,
    /// The vendor's folder, kept, and the manifest of what it held.
    pub kept: PathBuf,
    pub kept_manifest: PathBuf,
    /// Cuvee's record of the build it installed.
    pub record: PathBuf,
    /// The runner runs Arm bottles, so its folder takes a build's arm64
    /// half.
    pub arm64: bool,
}

impl Place {
    /// CrossOver's `lib/dxmt`; `None` when it has no library folder.
    pub(crate) fn crossover(paths: &Paths, install: &CrossOverInstall) -> Option<Place> {
        let dir = match &install.dxmt_dir {
            Some(dir) => dir.clone(),
            None => crate::gptk::install::current_dir(install)?
                .parent()?
                .join(DXMT_DIR),
        };
        Some(Place::new(
            paths,
            RunnerKind::CrossOver,
            &install.name,
            &install.version,
            dir,
            install.wine_arm64_unix_dir.is_some(),
        ))
    }

    /// Yaagl's `<data>/dxmt`, kept under the DXMT version its launcher
    /// stored, which Cuvee never writes.
    pub(crate) fn yaagl(paths: &Paths, install: &YaaglInstall) -> Place {
        Place::new(
            paths,
            RunnerKind::Yaagl,
            &install.name(),
            install.dxmt_version.as_deref().unwrap_or(NO_VERSION),
            install.dir.join(DXMT_DIR),
            false,
        )
    }

    fn new(
        paths: &Paths,
        kind: RunnerKind,
        name: &str,
        version: &str,
        dir: PathBuf,
        arm64: bool,
    ) -> Place {
        let originals = paths.originals(name, version);
        Place {
            kind,
            name: name.to_owned(),
            dir,
            kept: originals.join(DXMT_DIR),
            kept_manifest: originals.join(KEPT_MANIFEST),
            record: paths.installed_dxmt(name, version),
            arm64,
        }
    }

    /// Whether the build's files lie side by side, as Yaagl's launcher
    /// copies them, rather than in meson's folders.
    fn flat(&self) -> bool {
        self.kind == RunnerKind::Yaagl
    }

    /// Where the folder at `dir` holds NVAPI.
    pub(crate) fn nvapi_in(&self, dir: &Path) -> PathBuf {
        self.nvapi_for(dir, Arch::Intel)
    }

    /// Where the folder at `dir` holds the NVAPI for `arch` bottles; a
    /// flat folder holds Intel's alone.
    fn nvapi_for(&self, dir: &Path, arch: Arch) -> PathBuf {
        if self.flat() {
            dir.join(NVAPI)
        } else {
            dir.join(windows_folder(arch)).join(NVAPI)
        }
    }

    /// The folder at `dir`'s arm64 Windows DLLs, when it has them.
    fn arm64_in(&self, dir: &Path) -> Option<PathBuf> {
        Some(dir.join(AARCH64_WINDOWS)).filter(|arm64| !self.flat() && arm64.is_dir())
    }

    /// Where the folder holds `dll` for `arch` bottles; `None` when it
    /// has no build for them: a flat folder holds Intel's alone.
    pub(crate) fn dll_for(&self, arch: Arch, dll: &str) -> Option<PathBuf> {
        match arch {
            Arch::Intel if self.flat() => Some(self.dir.join(dll)),
            Arch::Intel => Some(self.dir.join(X86_64_WINDOWS).join(dll)),
            Arch::Arm => self.arm64_in(&self.dir).map(|folder| folder.join(dll)),
        }
    }

    /// Where the folder at `dir` holds `d3d12.dll`; `None` on Yaagl.
    fn d3d12_in(&self, dir: &Path) -> Option<PathBuf> {
        (!self.flat()).then(|| dir.join(X86_64_WINDOWS).join(D3D12))
    }

    /// The folders of `dir` that hold Windows DLLs, with the prefix their
    /// labels get.
    fn dll_folders(&self, dir: &Path) -> Vec<(PathBuf, String)> {
        if self.flat() {
            vec![(dir.to_path_buf(), String::new())]
        } else {
            [X86_64_WINDOWS, I386_WINDOWS, AARCH64_WINDOWS]
                .map(|folder| (dir.join(folder), format!("{folder}/")))
                .to_vec()
        }
    }
}

/// The Windows DLLs of the folder at `dir`, with whose signature each
/// carries; `root` tells Cuvee's apart.
fn dlls_in(place: &Place, dir: &Path, root: Option<&Certificate>) -> Vec<DllSignature> {
    let mut found = Vec::new();
    for (folder, prefix) in place.dll_folders(dir) {
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for path in entries.filter_map(|entry| entry.ok().map(|entry| entry.path())) {
            if path.extension().is_none_or(|ext| ext != DLL_EXTENSION) || !path.is_file() {
                continue;
            }
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            found.push(DllSignature {
                label: format!("{prefix}{name}"),
                state: signature_of(&path, root),
                path,
            });
        }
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

/// Whether an earlier tool signed the DLL at `path`.
fn by_earlier_tool(path: &Path) -> bool {
    fs::read(path)
        .ok()
        .and_then(|data| authenticode::signer_subject(&data))
        .is_some_and(|subject| {
            subject
                .split(',')
                .any(|part| part.trim() == EARLIER_TOOL_SIGNER)
        })
}

/// Where the DXMT in `place` came from, judged from what is on disk.
/// Whether `place` holds Cuvee's DXMT for Intel bottles while its Arm
/// bottles keep the vendor's: the build Cuvee installed had no Arm files,
/// so the folder's arm64 NVAPI is still the one Cuvee kept as original.
pub(crate) fn arm64_left_as_shipped(place: &Place) -> bool {
    let Some(nvapi) = place.dll_for(Arch::Arm, NVAPI) else {
        return false;
    };
    let kept = place.kept.join(AARCH64_WINDOWS).join(NVAPI);
    place.arm64
        && matches!(source(place, &[]), DxmtSource::Cuvee { .. })
        && fs::read(nvapi).is_ok_and(|now| fs::read(kept).is_ok_and(|kept| kept == now))
}

pub(crate) fn source(place: &Place, dlls: &[DllSignature]) -> DxmtSource {
    if !place.dir.is_dir() {
        return DxmtSource::Missing;
    }
    if let Ok(Some(manifest)) = Manifest::read(&place.record)
        && Manifest::of_tree(&place.dir, None).is_ok_and(|tree| tree.files == manifest.files)
    {
        return DxmtSource::Cuvee {
            build: manifest.release.unwrap_or_default(),
        };
    }
    if dlls.iter().any(|dll| by_earlier_tool(&dll.path)) {
        return DxmtSource::EarlierTool;
    }
    if dlls.is_empty() {
        return DxmtSource::Unrecognised {
            why: "it holds no Windows DLLs".into(),
        };
    }
    for dll in dlls {
        match &dll.state {
            SignatureState::Ours => {
                return DxmtSource::Unrecognised {
                    why: format!(
                        "{} is signed by Cuvee, but Cuvee has no record of installing this folder",
                        dll.label
                    ),
                };
            }
            SignatureState::Invalid { why } => {
                return DxmtSource::Unrecognised {
                    why: format!("{}'s signature is broken: {why}", dll.label),
                };
            }
            SignatureState::Unsigned | SignatureState::Others => {}
        }
    }
    // A vendor's NVAPI answers as DXMT ships it, or is a build whose
    // places are not found at all; one changed at any place is not theirs.
    let changed = |arch| {
        fs::read(place.nvapi_for(&place.dir, arch)).is_ok_and(|data| {
            RunnerKind::CrossOver
                .identities()
                .iter()
                .any(|identity| nvapi::changed(&data, identity))
        })
    };
    if changed(Arch::Intel) || changed(Arch::Arm) {
        return DxmtSource::Unrecognised {
            why: "its nvapi64.dll carries a GPU identity, so it is not the vendor's".into(),
        };
    }
    DxmtSource::Vendor
}

/// What `place` holds, read from disk; `root` tells Cuvee's signatures
/// apart.
pub(crate) fn view(place: &Place, root: Option<&Certificate>) -> DxmtView {
    let dlls = dlls_in(place, &place.dir, root);
    let tells = |path: PathBuf| match fs::read(path) {
        Ok(data) => nvapi::tells(&data, place.kind.identities()),
        Err(_) => NvapiIdentity::AsShipped {
            why: "there is no nvapi64.dll".into(),
        },
    };
    let nvapi = tells(place.nvapi_in(&place.dir));
    let arm64 = place.arm64_in(&place.dir).map(|folder| DxmtArmView {
        nvapi: tells(folder.join(NVAPI)),
        d3d12: folder.join(D3D12).is_file(),
        crossover_s_own: arm64_left_as_shipped(place),
    });
    DxmtView {
        dir: place.dir.clone(),
        source: source(place, &dlls),
        nvapi,
        d3d12: place
            .d3d12_in(&place.dir)
            .is_some_and(|path| path.is_file()),
        original_kept: place.kept.is_dir(),
        arm64,
        dlls,
    }
}

/// Puts `payload` into `place`, with the NVAPI that tells `card` and with
/// `d3d12.dll` when `d3d12` and the place takes it. `root` is Cuvee's,
/// which signed the payload.
pub(crate) fn install(
    place: &Place,
    payload: &DxmtPayload,
    card: Card,
    d3d12: bool,
    root: Option<&Certificate>,
    log: &dyn Fn(&str),
) -> Result<Done, Stop> {
    repair(place, log)?;
    let current = view(place, root);
    let d3d12 = d3d12 && !place.flat();
    match &current.source {
        DxmtSource::Unrecognised { why } => {
            return Err(Stop::Refused(format!(
                "{}'s DXMT folder is not one Cuvee can tell ({why}), so it was left as it was.",
                place.name
            )));
        }
        DxmtSource::Vendor if !place.kept.exists() => keep(place, log)?,
        DxmtSource::Vendor
            if !tree::is_kept(&place.dir, &place.kept, &place.kept_manifest, &[])
                .map_err(Stop::Failed)? =>
        {
            return Err(Stop::Refused(tree::another_is_kept(
                &format!("{}'s own DXMT", place.name),
                &place.kept,
            )));
        }
        DxmtSource::EarlierTool => log(&format!(
            "{}: its DXMT folder was built and signed by an earlier tool, so the vendor's files are not there to keep",
            place.dir.display()
        )),
        DxmtSource::Vendor | DxmtSource::Cuvee { .. } | DxmtSource::Missing => {}
    }
    let incoming = tree::incoming(&place.dir);
    let staged = stage(place, payload, card, d3d12, &incoming)
        .and_then(|()| Manifest::of_tree(&incoming, Some(payload.build().to_owned())));
    let manifest = match staged {
        Ok(manifest) => manifest,
        Err(why) => {
            let _ = fs::remove_dir_all(&incoming);
            return Err(Stop::Failed(format!(
                "the new DXMT folder could not be built: {why}"
            )));
        }
    };
    match tree::swap(&place.dir) {
        Ok(Some(note)) => log(&note),
        Ok(None) => {}
        Err(why) => {
            let _ = fs::remove_dir_all(&incoming);
            return Err(Stop::Failed(why));
        }
    }
    if let Err(why) = manifest.write(&place.record) {
        log(&format!(
            "the record of what was installed could not be written ({why}); the folder will read as unrecognised"
        ));
    }
    Ok(Done::Changed)
}

fn repair(place: &Place, log: &dyn Fn(&str)) -> Result<(), Stop> {
    for line in tree::repair(&place.dir).map_err(Stop::Failed)? {
        log(&line);
    }
    Ok(())
}

/// Keeps the vendor's folder of `place`, whole or not at all.
fn keep(place: &Place, log: &dyn Fn(&str)) -> Result<(), Stop> {
    let building = tree::incoming(&place.kept);
    let _ = fs::remove_dir_all(&building);
    let result = (|| {
        if let Some(parent) = place.kept.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("{} could not be created: {e}", parent.display()))?;
        }
        tree::copy(&place.dir, &building)?;
        Manifest::of_tree(&building, None)?.write(&place.kept_manifest)?;
        fs::rename(&building, &place.kept)
            .map_err(|e| format!("{} could not be created: {e}", place.kept.display()))
    })();
    match result {
        Ok(()) => {
            log(&format!(
                "kept {}'s own DXMT in {}",
                place.name,
                place.kept.display()
            ));
            Ok(())
        }
        Err(why) => {
            let _ = fs::remove_dir_all(&building);
            let _ = fs::remove_file(&place.kept_manifest);
            Err(Stop::Failed(format!(
                "{}'s own DXMT could not be kept: {why}",
                place.name
            )))
        }
    }
}

/// Builds the new folder for `place` at `incoming`.
fn stage(
    place: &Place,
    payload: &DxmtPayload,
    card: Card,
    d3d12: bool,
    incoming: &Path,
) -> Result<(), String> {
    let _ = fs::remove_dir_all(incoming);
    let root = payload.root();
    let skip_d3d12 = |name: &str| !d3d12 && name == D3D12;
    if place.flat() {
        create(incoming)?;
        copy_files(&root.join(X86_64_WINDOWS), incoming, &skip_d3d12)?;
        copy_files(&root.join(X86_64_UNIX), incoming, &|name| name != UNIX_LIB)?;
    } else {
        if place.dir.is_dir() {
            tree::copy(&place.dir, incoming)?;
        } else {
            create(incoming)?;
        }
        let mut folders = vec![X86_64_WINDOWS, I386_WINDOWS, X86_64_UNIX];
        if takes_arm64(place, payload) {
            folders.extend([AARCH64_WINDOWS, AARCH64_UNIX]);
        }
        for folder in folders {
            let to = incoming.join(folder);
            if to.exists() {
                fs::remove_dir_all(&to)
                    .map_err(|e| format!("{} could not be cleared: {e}", to.display()))?;
            }
            create(&to)?;
            copy_files(&root.join(folder), &to, &skip_d3d12)?;
        }
    }
    for arch in Arch::ALL {
        if arch == Arch::Arm && !takes_arm64(place, payload) {
            continue;
        }
        let nvapi = payload.nvapi_dll(arch, place.kind, card);
        fs::copy(&nvapi, place.nvapi_for(incoming, arch))
            .map_err(|e| format!("{} could not be copied: {e}", nvapi.display()))?;
    }
    Ok(())
}

/// Whether `place` takes `payload`'s arm64 half: it runs Arm bottles and
/// the build has one.
pub(crate) fn takes_arm64(place: &Place, payload: &DxmtPayload) -> bool {
    place.arm64 && payload.has_arm64()
}

fn create(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("{} could not be created: {e}", dir.display()))
}

/// Copies the files of `from` into `to`, but those `skip` names.
fn copy_files(from: &Path, to: &Path, skip: &dyn Fn(&str) -> bool) -> Result<(), String> {
    let entries =
        fs::read_dir(from).map_err(|e| format!("{} could not be read: {e}", from.display()))?;
    for entry in entries {
        let path = entry
            .map_err(|e| format!("{} could not be read: {e}", from.display()))?
            .path();
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if skip(&name) {
            continue;
        }
        fs::copy(&path, to.join(&name))
            .map_err(|e| format!("{} could not be copied: {e}", path.display()))?;
    }
    Ok(())
}

/// Puts back the vendor's folder kept for `place`'s runner build.
pub(crate) fn restore(place: &Place, log: &dyn Fn(&str)) -> Result<Done, Stop> {
    repair(place, log)?;
    let manifest = match Manifest::read(&place.kept_manifest) {
        Ok(Some(manifest)) if place.kept.is_dir() => manifest,
        Ok(_) => return Err(Stop::Refused(never_kept(place))),
        Err(why) => return Err(Stop::Failed(why)),
    };
    if !manifest.matches(&place.kept).map_err(Stop::Failed)? {
        return Err(Stop::Refused(format!(
            "The kept copy of {}'s own DXMT in {} has changed since it was kept, so it was not put back.",
            place.name,
            place.kept.display()
        )));
    }
    if place.dir.is_dir() && manifest.matches(&place.dir).unwrap_or(false) {
        return Ok(Done::Unchanged(format!(
            "it already holds {}'s own DXMT",
            place.name
        )));
    }
    let incoming = tree::incoming(&place.dir);
    let staged = tree::copy(&place.kept, &incoming).and_then(|()| {
        if manifest.matches(&incoming)? {
            Ok(())
        } else {
            Err("the copy differs from the kept folder".into())
        }
    });
    if let Err(why) = staged {
        let _ = fs::remove_dir_all(&incoming);
        return Err(Stop::Failed(format!(
            "{}'s own DXMT could not be copied: {why}",
            place.name
        )));
    }
    match tree::swap(&place.dir) {
        Ok(Some(note)) => log(&note),
        Ok(None) => {}
        Err(why) => {
            let _ = fs::remove_dir_all(&incoming);
            return Err(Stop::Failed(why));
        }
    }
    if let Err(why) = fsx::remove_if_present(&place.record) {
        log(&why);
    }
    Ok(Done::Changed)
}

/// Why nothing can be put back, and how the vendor's DXMT comes back.
fn never_kept(place: &Place) -> String {
    let way_back = match place.kind {
        RunnerKind::CrossOver => "Reinstalling CrossOver brings its own DXMT back.",
        // §0.2 of the DXMT design: the launcher downloads its pinned DXMT
        // again when the version it stored differs.
        RunnerKind::Yaagl => {
            "Yaagl's launcher downloads its own DXMT again when the version it stored differs."
        }
    };
    format!(
        "{}'s own DXMT was never kept for this build, so there is nothing to put back. {way_back}",
        place.name
    )
}

#[cfg(test)]
mod tests;

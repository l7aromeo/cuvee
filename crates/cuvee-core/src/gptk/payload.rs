//! What Apple's GPTK image carries for CrossOver: a `lib` folder with
//! `external` (D3DMetal.framework and libd3dshared.dylib) and `wine` (the
//! Windows DLLs and their Unix sides, for x86_64). From 4.0 beta 4 it also
//! carries the Arm half: CrossArchitecture.framework in `external`, and
//! `wine`'s aarch64 folders, which hold the same modules and
//! libcrossarchitecture. It is found by content, as the scripts find it,
//! recognised by its file names as one whole release's set, the Arm half
//! whole or not at all, and accepted only while D3DMetal, and
//! CrossArchitecture where there is one, carry Apple's own signature.
//! Anything else is refused, so a new layout is looked at before it is
//! installed.

use crate::fsx::fs;
use std::path::{Path, PathBuf};

use crate::patch::{Codesign, run_codesign};

/// The folders the payload is found by, both inside one `lib` folder.
const LIB: &str = "lib";
pub(super) const EXTERNAL: &str = "external";
pub(super) const WINE: &str = "wine";
/// How deep under the mount point `lib` may sit. The image nests it a few
/// folders down; this bounds the search on a hostile image.
const MAX_DEPTH: usize = 8;
/// What `external` holds, and nothing else.
pub(super) const FRAMEWORK: &str = "D3DMetal.framework";
const SHARED_LIBRARY: &str = "libd3dshared.dylib";
/// The framework the Arm half's D3DMetal runs x86_64 shader tools through,
/// beside D3DMetal in `external`.
pub(crate) const CROSS_FRAMEWORK: &str = "CrossArchitecture.framework";
/// The two folders of `wine`: the DLLs and their Unix sides.
pub(super) const WINDOWS_DIR: &str = "x86_64-windows";
pub(super) const UNIX_DIR: &str = "x86_64-unix";
/// The same for Arm bottles.
pub(crate) const ARM_WINDOWS_DIR: &str = "aarch64-windows";
pub(crate) const ARM_UNIX_DIR: &str = "aarch64-unix";
/// The module the Arm half holds besides the release's, as `.dll` and
/// `.so`: CrossArchitecture's side in Wine.
pub(crate) const CROSS_MODULE: &str = "libcrossarchitecture";
/// The Wine modules of each GPTK release Cuvee knows, besides DLSS, held
/// as `.dll` and `.so`. An image holds one whole set, never a mix.
/// GPTK 4.0 (4.0 beta 3):
pub(super) const GPTK_4_MODULES: &[&str] =
    &["d3d10", "d3d11", "d3d12", "d3d12core", "dxgi", "nvapi64"];
/// GPTK 3.0, as CrossOver 26.3 carries it; its D3DMetal answers AMD's
/// driver queries through atidxx64.
pub(super) const GPTK_3_MODULES: &[&str] = &["atidxx64", "d3d11", "d3d12", "dxgi", "nvapi64"];
const MODULE_SETS: [&[&str]; 2] = [GPTK_4_MODULES, GPTK_3_MODULES];
/// NVIDIA's DLSS module, shipped under its MetalFX name to be renamed on
/// install, or already under its own.
pub(super) const NVNGX: &str = "nvngx";
pub(super) const NVNGX_ON_METALFX: &str = "nvngx-on-metalfx";
/// The Finder's folder notes, which an image may carry anywhere and which
/// are never code.
const FINDER_NOTES: &str = ".DS_Store";

/// Checks that a framework carries Apple's own signature.
pub trait Verifier: Send + Sync {
    fn verify_apple(&self, framework: &Path) -> Result<(), String>;
}

/// `codesign --verify --strict` with Apple's anchor as the requirement.
impl Verifier for Codesign {
    fn verify_apple(&self, framework: &Path) -> Result<(), String> {
        run_codesign(crate::fsx::codesign_verify_apple(framework))
    }
}

/// Why an image's contents were refused or could not be copied.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PayloadError {
    #[error("the GPTK image has no lib/{0} folder")]
    Missing(&'static str),
    #[error("the GPTK image has more than one lib/{0} folder")]
    Several(&'static str),
    #[error("the GPTK image's lib/external and lib/wine are in different folders")]
    Apart,
    #[error("the GPTK image's {folder} holds {name}, which Cuvee does not know")]
    Unknown { folder: String, name: String },
    #[error("the GPTK image's {folder} lacks {name}")]
    Lacks { folder: String, name: String },
    #[error("the GPTK image's {folder} holds no one GPTK release's files that Cuvee knows")]
    NoKnownSet { folder: String },
    #[error("the GPTK image holds {present} but not {absent}, which come together")]
    HalfArm { present: String, absent: String },
    #[error("the GPTK image's {framework} is not signed by Apple: {why}")]
    NotApple {
        framework: &'static str,
        why: String,
    },
    #[error("the GPTK image could not be read: {0}")]
    Read(String),
    #[error("the GPTK files could not be copied: {0}")]
    Copy(String),
    /// The image went away while it was read or copied, ejected by macOS
    /// or another app: what the failing step says then is only that a file
    /// is missing.
    #[error("the GPTK image was ejected while Cuvee was reading it; try again")]
    Ejected,
}

/// The recognised contents of a mounted GPTK image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payload {
    lib: PathBuf,
    /// Whether DLSS ships under its MetalFX name and must be renamed.
    pub nvngx_on_metalfx: bool,
    /// Whether it carries the Arm half.
    pub arm: bool,
}

impl Payload {
    /// Finds, recognises and verifies the payload under `mount_point`.
    pub fn open(mount_point: &Path, verifier: &dyn Verifier) -> Result<Payload, PayloadError> {
        let external = only(mount_point, EXTERNAL)?;
        let wine = only(mount_point, WINE)?;
        let lib = external.parent().map(Path::to_path_buf).unwrap_or_default();
        if wine.parent() != Some(lib.as_path()) {
            return Err(PayloadError::Apart);
        }
        let (nvngx_on_metalfx, arm) = recognise(&lib)?;
        let payload = Payload {
            nvngx_on_metalfx,
            arm,
            lib,
        };
        let frameworks = if arm {
            &[FRAMEWORK, CROSS_FRAMEWORK][..]
        } else {
            &[FRAMEWORK]
        };
        for framework in frameworks {
            verifier
                .verify_apple(&payload.external().join(framework))
                .map_err(|why| PayloadError::NotApple { framework, why })?;
        }
        Ok(payload)
    }

    /// Finds, recognises and verifies the payload of the image `attached`.
    /// A step that fails once the image is no longer mounted failed because
    /// it was ejected, whatever that step says.
    pub(crate) fn open_attached(
        attached: &crate::dmg::Attached,
        verifier: &dyn Verifier,
    ) -> Result<Payload, PayloadError> {
        Payload::open(attached.mount_point(), verifier).map_err(|error| {
            if attached.is_mounted() {
                error
            } else {
                PayloadError::Ejected
            }
        })
    }

    pub fn external(&self) -> PathBuf {
        self.lib.join(EXTERNAL)
    }

    pub fn wine(&self) -> PathBuf {
        self.lib.join(WINE)
    }

    /// Copies `external` and `wine` into `to`, which must not exist yet,
    /// keeping links, modes and extended attributes: everything but
    /// CrossArchitecture's parts, which CrossOver reads from a folder of
    /// their own ([`Payload::copy_cross_to`]).
    pub fn copy_to(&self, to: &Path) -> Result<(), PayloadError> {
        if to.exists() {
            return Err(PayloadError::Copy(format!(
                "{} already exists",
                to.display()
            )));
        }
        for (from, name) in [(self.external(), EXTERNAL), (self.wine(), WINE)] {
            super::tree::copy(&from, &to.join(name)).map_err(|why| self.copy_failed(why))?;
        }
        if self.arm {
            let framework = to.join(EXTERNAL).join(CROSS_FRAMEWORK);
            fs::remove_dir_all(&framework).map_err(|e| {
                PayloadError::Copy(format!("{} could not be removed: {e}", framework.display()))
            })?;
            for module in cross_modules(to) {
                crate::fsx::remove_if_present(&module).map_err(PayloadError::Copy)?;
            }
        }
        Ok(())
    }

    /// Copies CrossArchitecture's parts into `to`, which must not exist
    /// yet, in the layout CrossOver reads them from: the framework in
    /// `external`, and its Wine module in `wine`'s aarch64 folders.
    pub fn copy_cross_to(&self, to: &Path) -> Result<(), PayloadError> {
        if to.exists() {
            return Err(PayloadError::Copy(format!(
                "{} already exists",
                to.display()
            )));
        }
        let framework = Path::new(EXTERNAL).join(CROSS_FRAMEWORK);
        super::tree::copy(&self.lib.join(&framework), &to.join(&framework))
            .map_err(|why| self.copy_failed(why))?;
        for (from, into) in cross_modules(&self.lib).into_iter().zip(cross_modules(to)) {
            super::tree::copy(&from, &into).map_err(|why| self.copy_failed(why))?;
        }
        Ok(())
    }

    /// Why a copy out of the image failed with `why`: the image ejected
    /// when its `lib` folder is gone, which no image still mounted lacks.
    fn copy_failed(&self, why: String) -> PayloadError {
        if self.lib.is_dir() {
            PayloadError::Copy(why)
        } else {
            PayloadError::Ejected
        }
    }
}

/// The one folder named `name` whose parent is named `lib`, searched under
/// `root` without following links.
fn only(root: &Path, name: &'static str) -> Result<PathBuf, PayloadError> {
    let mut found = Vec::new();
    find(root, name, 0, &mut found)?;
    match found.len() {
        0 => Err(PayloadError::Missing(name)),
        1 => Ok(found.remove(0)),
        _ => Err(PayloadError::Several(name)),
    }
}

fn find(
    dir: &Path,
    name: &str,
    depth: usize,
    found: &mut Vec<PathBuf>,
) -> Result<(), PayloadError> {
    if depth > MAX_DEPTH {
        return Ok(());
    }
    // Below the mount point, a folder that cannot be read cannot hold a
    // payload that could be copied either.
    let entries = match read_dir(dir) {
        Ok(entries) => entries,
        Err(_) if depth > 0 => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let path = entry.path();
        let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if !is_dir {
            continue;
        }
        let in_lib = dir.file_name().is_some_and(|parent| parent == LIB);
        if in_lib && entry.file_name() == name {
            found.push(path.clone());
        }
        find(&path, name, depth + 1, found)?;
    }
    Ok(())
}

fn read_dir(dir: &Path) -> Result<Vec<fs::DirEntry>, PayloadError> {
    fs::read_dir(dir)
        .and_then(|entries| entries.collect())
        .map_err(|e| PayloadError::Read(format!("{}: {e}", dir.display())))
}

/// CrossArchitecture's Wine module, both sides, in the GPTK or
/// CrossArchitecture folder `dir`.
pub(crate) fn cross_modules(dir: &Path) -> [PathBuf; 2] {
    let wine = dir.join(WINE);
    [
        wine.join(ARM_WINDOWS_DIR)
            .join(format!("{CROSS_MODULE}.dll")),
        wine.join(ARM_UNIX_DIR).join(format!("{CROSS_MODULE}.so")),
    ]
}

/// Checks every name in `lib`'s `external` and `wine` against the known
/// ones and that none is missing: whether DLSS has its MetalFX name, and
/// whether the Arm half is there. The x86_64 DLLs pick the release whose
/// modules they are; their Unix sides, and the Arm half's folders, must
/// be that release's too.
fn recognise(lib: &Path) -> Result<(bool, bool), PayloadError> {
    let external = exactly(
        &lib.join(EXTERNAL),
        &[FRAMEWORK, SHARED_LIBRARY],
        &[CROSS_FRAMEWORK],
        "external",
    )?;
    let wine = exactly(
        &lib.join(WINE),
        &[WINDOWS_DIR, UNIX_DIR],
        &[ARM_WINDOWS_DIR, ARM_UNIX_DIR],
        "wine",
    )?;
    let arm_parts = [
        (
            "external",
            CROSS_FRAMEWORK,
            external.iter().any(|n| n == CROSS_FRAMEWORK),
        ),
        (
            "wine",
            ARM_WINDOWS_DIR,
            wine.iter().any(|n| n == ARM_WINDOWS_DIR),
        ),
        ("wine", ARM_UNIX_DIR, wine.iter().any(|n| n == ARM_UNIX_DIR)),
    ];
    let arm = arm_parts.iter().all(|(.., there)| *there);
    if !arm && let Some(present) = arm_parts.iter().find(|(.., there)| *there) {
        let absent = arm_parts
            .iter()
            .find(|(.., there)| !*there)
            .map_or_else(String::new, |a| format!("{}/{}", a.0, a.1));
        return Err(PayloadError::HalfArm {
            present: format!("{}/{}", present.0, present.1),
            absent,
        });
    }
    let modules = module_set(&lib.join(WINE).join(WINDOWS_DIR))?;
    let mut folders = vec![(WINDOWS_DIR, "dll", None), (UNIX_DIR, "so", None)];
    if arm {
        folders.extend([
            (ARM_WINDOWS_DIR, "dll", Some(CROSS_MODULE)),
            (ARM_UNIX_DIR, "so", Some(CROSS_MODULE)),
        ]);
    }
    let mut metalfx = None;
    for (dir, extension, extra) in folders {
        let required: Vec<String> = modules
            .iter()
            .chain(extra.as_ref())
            .map(|m| format!("{m}.{extension}"))
            .collect();
        let dlss = [NVNGX, NVNGX_ON_METALFX].map(|m| format!("{m}.{extension}"));
        let folder = format!("wine/{dir}");
        let present = exactly(
            &lib.join(WINE).join(dir),
            &required.iter().map(String::as_str).collect::<Vec<_>>(),
            &dlss.iter().map(String::as_str).collect::<Vec<_>>(),
            &folder,
        )?;
        let on_metalfx = match (present.contains(&dlss[0]), present.contains(&dlss[1])) {
            (false, true) => true,
            (true, false) => false,
            _ => {
                return Err(PayloadError::Lacks {
                    folder,
                    name: format!("exactly one of {} and {}", dlss[0], dlss[1]),
                });
            }
        };
        if metalfx.is_some_and(|other| other != on_metalfx) {
            return Err(PayloadError::Lacks {
                folder,
                name: "DLSS under the same name as its other side".into(),
            });
        }
        metalfx = Some(on_metalfx);
    }
    Ok((metalfx.unwrap_or_default(), arm))
}

/// The one known module set the DLLs in `dir` belong to: an unknown DLL
/// is refused naming it, and names that are all of one set only pick it,
/// so a missing one is then named. Names of several sets, or too few to
/// tell one set from another, are refused.
fn module_set(dir: &Path) -> Result<&'static [&'static str], PayloadError> {
    let folder = format!("wine/{WINDOWS_DIR}");
    let modules: Vec<String> = read_dir(dir)?
        .into_iter()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name != FINDER_NOTES)
        .filter_map(|name| name.strip_suffix(".dll").map(str::to_owned))
        .filter(|module| module != NVNGX && module != NVNGX_ON_METALFX)
        .collect();
    if let Some(unknown) = modules
        .iter()
        .find(|m| !MODULE_SETS.iter().any(|set| set.contains(&m.as_str())))
    {
        return Err(PayloadError::Unknown {
            folder,
            name: format!("{unknown}.dll"),
        });
    }
    let holding: Vec<&[&str]> = MODULE_SETS
        .into_iter()
        .filter(|set| modules.iter().all(|m| set.contains(&m.as_str())))
        .collect();
    let whole = holding.iter().find(|set| set.len() == modules.len());
    match (holding.as_slice(), whole) {
        (_, Some(set)) | ([set], None) => Ok(set),
        _ => Err(PayloadError::NoKnownSet { folder }),
    }
}

/// The names in `dir`, which must hold every one of `required`, may hold
/// any of `optional`, and nothing else.
fn exactly(
    dir: &Path,
    required: &[&str],
    optional: &[&str],
    folder: &str,
) -> Result<Vec<String>, PayloadError> {
    let mut names: Vec<String> = read_dir(dir)?
        .into_iter()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name != FINDER_NOTES)
        .collect();
    // In name order, so a refusal names the same file on every disk.
    names.sort();
    if let Some(unknown) = names
        .iter()
        .find(|name| !required.contains(&name.as_str()) && !optional.contains(&name.as_str()))
    {
        return Err(PayloadError::Unknown {
            folder: folder.to_owned(),
            name: unknown.clone(),
        });
    }
    if let Some(missing) = required
        .iter()
        .find(|name| !names.iter().any(|n| n == *name))
    {
        return Err(PayloadError::Lacks {
            folder: folder.to_owned(),
            name: (*missing).to_owned(),
        });
    }
    Ok(names)
}

#[cfg(test)]
mod tests;

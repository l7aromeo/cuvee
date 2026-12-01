//! What Apple's GPTK image carries for CrossOver: a `lib` folder with
//! `external` (D3DMetal.framework and libd3dshared.dylib) and `wine` (the
//! Windows DLLs and their Unix sides). It is found by content, as the
//! scripts find it, recognised by its file names, and accepted only while
//! D3DMetal carries Apple's own signature. Anything else is refused, so a
//! new layout is looked at before it is installed.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::patch::{Codesign, run_codesign};

/// The folders the payload is found by, both inside one `lib` folder.
const LIB: &str = "lib";
const EXTERNAL: &str = "external";
const WINE: &str = "wine";
/// How deep under the mount point `lib` may sit. The image nests it a few
/// folders down; this bounds the search on a hostile image.
const MAX_DEPTH: usize = 8;
/// What `external` holds, and nothing else.
const FRAMEWORK: &str = "D3DMetal.framework";
const SHARED_LIBRARY: &str = "libd3dshared.dylib";
/// The two folders of `wine`: the DLLs and their Unix sides.
const WINDOWS_DIR: &str = "x86_64-windows";
const UNIX_DIR: &str = "x86_64-unix";
/// Modules each of those holds, as `.dll` and `.so`.
const MODULES: [&str; 6] = ["d3d10", "d3d11", "d3d12", "d3d12core", "dxgi", "nvapi64"];
/// NVIDIA's DLSS module, shipped under its MetalFX name to be renamed on
/// install, or already under its own.
const NVNGX: &str = "nvngx";
const NVNGX_ON_METALFX: &str = "nvngx-on-metalfx";
/// `codesign` requirement a framework signed by Apple itself meets.
const APPLE_REQUIREMENT: &str = "-R=anchor apple";
/// The Finder's folder notes, which an image may carry anywhere and which
/// are never code.
const FINDER_NOTES: &str = ".DS_Store";
/// macOS's copier, which keeps symbolic links, modes and extended
/// attributes, so the framework's signature still verifies after a copy.
const DITTO: &str = "/usr/bin/ditto";

/// Checks that a framework carries Apple's own signature.
pub trait Verifier {
    fn verify_apple(&self, framework: &Path) -> Result<(), String>;
}

/// `codesign --verify --strict` with Apple's anchor as the requirement.
impl Verifier for Codesign {
    fn verify_apple(&self, framework: &Path) -> Result<(), String> {
        run_codesign(&["--verify", "--strict", APPLE_REQUIREMENT], framework)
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
    #[error("the GPTK image's D3DMetal is not signed by Apple: {0}")]
    NotApple(String),
    #[error("the GPTK image could not be read: {0}")]
    Read(String),
    #[error("the GPTK files could not be copied: {0}")]
    Copy(String),
}

/// The recognised contents of a mounted GPTK image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payload {
    lib: PathBuf,
    /// Whether DLSS ships under its MetalFX name and must be renamed.
    pub nvngx_on_metalfx: bool,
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
        let payload = Payload {
            nvngx_on_metalfx: recognise(&lib)?,
            lib,
        };
        verifier
            .verify_apple(&payload.external().join(FRAMEWORK))
            .map_err(PayloadError::NotApple)?;
        Ok(payload)
    }

    pub fn external(&self) -> PathBuf {
        self.lib.join(EXTERNAL)
    }

    pub fn wine(&self) -> PathBuf {
        self.lib.join(WINE)
    }

    /// Copies `external` and `wine` into `to`, which must not exist yet,
    /// keeping links, modes and extended attributes.
    pub fn copy_to(&self, to: &Path) -> Result<(), PayloadError> {
        if to.exists() {
            return Err(PayloadError::Copy(format!(
                "{} already exists",
                to.display()
            )));
        }
        for (from, name) in [(self.external(), EXTERNAL), (self.wine(), WINE)] {
            let output = Command::new(DITTO)
                .arg(&from)
                .arg(to.join(name))
                .output()
                .map_err(|e| PayloadError::Copy(format!("{DITTO} could not be run: {e}")))?;
            if !output.status.success() {
                return Err(PayloadError::Copy(
                    String::from_utf8_lossy(&output.stderr).trim().to_owned(),
                ));
            }
        }
        Ok(())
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

/// Checks every name in `lib`'s `external` and `wine` against the known
/// ones and that none is missing; true when DLSS has its MetalFX name.
fn recognise(lib: &Path) -> Result<bool, PayloadError> {
    exactly(
        &lib.join(EXTERNAL),
        &[FRAMEWORK, SHARED_LIBRARY],
        &[],
        "external",
    )?;
    exactly(&lib.join(WINE), &[WINDOWS_DIR, UNIX_DIR], &[], "wine")?;
    let mut metalfx = None;
    for (dir, extension) in [(WINDOWS_DIR, "dll"), (UNIX_DIR, "so")] {
        let required: Vec<String> = MODULES.iter().map(|m| format!("{m}.{extension}")).collect();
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
    Ok(metalfx.unwrap_or_default())
}

/// The names in `dir`, which must hold every one of `required`, may hold
/// any of `optional`, and nothing else.
fn exactly(
    dir: &Path,
    required: &[&str],
    optional: &[&str],
    folder: &str,
) -> Result<Vec<String>, PayloadError> {
    let names: Vec<String> = read_dir(dir)?
        .into_iter()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name != FINDER_NOTES)
        .collect();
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

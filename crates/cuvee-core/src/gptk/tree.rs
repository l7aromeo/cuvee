//! Whole GPTK folders: copying one with what its signature needs, recording
//! what it holds, and putting a new one in place of the old without ever
//! leaving neither.
//!
//! std offers no atomic exchange of two folders (`renamex_np` with
//! `RENAME_SWAP` would need `unsafe`, which core forbids), so a swap is two
//! renames through a `.cuvee-previous` folder, and [`repair`] finishes or
//! undoes a swap a crash interrupted.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use rsa::sha2::{Digest, Sha256};
use serde_json::{Map, Value};

/// macOS's copier, which keeps symbolic links, modes and extended
/// attributes, so a framework's signature still verifies after a copy.
const DITTO: &str = "/usr/bin/ditto";
/// Suffixes of the folders beside the GPTK folder during an install: the
/// new tree being built, and the old one between the two renames.
const INCOMING: &str = ".cuvee-incoming";
const PREVIOUS: &str = ".cuvee-previous";
/// Keys of a manifest file.
const RELEASE_KEY: &str = "release";
const FILES_KEY: &str = "files";
/// How a manifest records a file's content and a link's target.
const SHA256_PREFIX: &str = "sha256:";
const LINK_PREFIX: &str = "link:";

/// Copies the folder `from` to `to`, which must not exist yet, with
/// `ditto`.
pub(crate) fn copy(from: &Path, to: &Path) -> Result<(), String> {
    if to.exists() {
        return Err(format!("{} already exists", to.display()));
    }
    let output = Command::new(DITTO)
        .arg(from)
        .arg(to)
        .output()
        .map_err(|e| format!("{DITTO} could not be run: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

/// The folder beside `dir` a new tree is built in.
pub(crate) fn incoming(dir: &Path) -> PathBuf {
    beside(dir, INCOMING)
}

fn previous(dir: &Path) -> PathBuf {
    beside(dir, PREVIOUS)
}

fn beside(dir: &Path, suffix: &str) -> PathBuf {
    let mut name = dir.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    dir.with_file_name(name)
}

/// Puts `dir`'s incoming tree in its place: the old tree goes aside, the new
/// one in, and the old one is deleted. When the new one cannot go in, the
/// old one goes back. Returns a note when the old tree could not be
/// deleted; [`repair`] deletes it later.
pub(crate) fn swap(dir: &Path) -> Result<Option<String>, String> {
    let incoming = incoming(dir);
    let previous = previous(dir);
    let had_one = dir.exists();
    if had_one {
        fs::rename(dir, &previous)
            .map_err(|e| format!("{} could not be moved aside: {e}", dir.display()))?;
    }
    if let Err(e) = fs::rename(&incoming, dir) {
        let back = if had_one {
            fs::rename(&previous, dir).err()
        } else {
            None
        };
        return Err(match back {
            None => format!("the new tree could not be put in place ({e}); the old one is back"),
            Some(back) => format!(
                "the new tree could not be put in place ({e}) and the old one could not be put back ({back}); it is at {}",
                previous.display()
            ),
        });
    }
    if !had_one {
        return Ok(None);
    }
    Ok(fs::remove_dir_all(&previous).err().map(|e| {
        format!(
            "{} could not be deleted ({e}); it goes on the next run",
            previous.display()
        )
    }))
}

/// Finishes or undoes what a crash left beside `dir`: an old tree moved
/// aside with no new one in place goes back; one beside a tree in place is
/// deleted, as is an incoming tree, which never got in. Returns a line for
/// the log per repair.
pub(crate) fn repair(dir: &Path) -> Result<Vec<String>, String> {
    let mut done = Vec::new();
    let previous = previous(dir);
    if previous.exists() {
        if dir.exists() {
            fs::remove_dir_all(&previous)
                .map_err(|e| format!("{} could not be deleted: {e}", previous.display()))?;
            done.push(format!(
                "{}: deleted the old tree an interrupted install left",
                previous.display()
            ));
        } else {
            fs::rename(&previous, dir)
                .map_err(|e| format!("{} could not be put back: {e}", previous.display()))?;
            done.push(format!(
                "{}: put back the tree an interrupted install moved aside",
                dir.display()
            ));
        }
    }
    let incoming = incoming(dir);
    if incoming.exists() {
        fs::remove_dir_all(&incoming)
            .map_err(|e| format!("{} could not be deleted: {e}", incoming.display()))?;
        done.push(format!(
            "{}: deleted the tree an interrupted install was building",
            incoming.display()
        ));
    }
    Ok(done)
}

/// What a tree holds: per path relative to its root, a file's SHA-256 or a
/// link's target, and the release it came from when Cuvee installed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Manifest {
    pub release: Option<String>,
    pub files: BTreeMap<String, String>,
}

impl Manifest {
    /// The manifest of the tree at `root`, never following a link.
    pub(crate) fn of_tree(root: &Path, release: Option<String>) -> Result<Manifest, String> {
        let mut files = BTreeMap::new();
        walk(root, root, &mut files)?;
        Ok(Manifest { release, files })
    }

    /// Whether the tree at `root` holds exactly what this manifest says.
    pub(crate) fn matches(&self, root: &Path) -> Result<bool, String> {
        Ok(Manifest::of_tree(root, None)?.files == self.files)
    }

    /// The manifest at `path`; `None` when there is none, `Err` when it
    /// cannot be read as one.
    pub(crate) fn read(path: &Path) -> Result<Option<Manifest>, String> {
        let data = match fs::read(path) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{} could not be read: {e}", path.display())),
        };
        let unreadable = || format!("{} is not a manifest Cuvee wrote", path.display());
        let value: Value = serde_json::from_slice(&data).map_err(|_| unreadable())?;
        let release = match value.get(RELEASE_KEY) {
            None | Some(Value::Null) => None,
            Some(Value::String(release)) => Some(release.clone()),
            Some(_) => return Err(unreadable()),
        };
        let files = value
            .get(FILES_KEY)
            .and_then(Value::as_object)
            .ok_or_else(unreadable)?
            .iter()
            .map(|(path, entry)| Some((path.clone(), entry.as_str()?.to_owned())))
            .collect::<Option<BTreeMap<_, _>>>()
            .ok_or_else(unreadable)?;
        Ok(Some(Manifest { release, files }))
    }

    /// Writes the manifest to `path` in one rename.
    pub(crate) fn write(&self, path: &Path) -> Result<(), String> {
        let files: Map<String, Value> = self
            .files
            .iter()
            .map(|(path, entry)| (path.clone(), Value::String(entry.clone())))
            .collect();
        let mut root = Map::new();
        root.insert(
            RELEASE_KEY.into(),
            self.release.clone().map_or(Value::Null, Value::String),
        );
        root.insert(FILES_KEY.into(), Value::Object(files));
        let text = serde_json::to_vec_pretty(&Value::Object(root))
            .map_err(|e| format!("the manifest could not be written: {e}"))?;
        crate::fsx::write_note(path, &text)
    }
}

fn walk(root: &Path, dir: &Path, files: &mut BTreeMap<String, String>) -> Result<(), String> {
    let entries =
        fs::read_dir(dir).map_err(|e| format!("{} could not be read: {e}", dir.display()))?;
    for entry in entries {
        let path = entry
            .map_err(|e| format!("{} could not be read: {e}", dir.display()))?
            .path();
        let kind = fs::symlink_metadata(&path)
            .map_err(|e| format!("{} could not be read: {e}", path.display()))?
            .file_type();
        let relative = path
            .strip_prefix(root)
            .map_err(|_| format!("{} is outside {}", path.display(), root.display()))?
            .to_string_lossy()
            .into_owned();
        if kind.is_dir() {
            walk(root, &path, files)?;
        } else if kind.is_symlink() {
            let target = fs::read_link(&path)
                .map_err(|e| format!("{} could not be read: {e}", path.display()))?;
            files.insert(relative, format!("{LINK_PREFIX}{}", target.display()));
        } else {
            let data = fs::read(&path)
                .map_err(|e| format!("{} could not be read: {e}", path.display()))?;
            let digest: String = Sha256::digest(&data)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            files.insert(relative, format!("{SHA256_PREFIX}{digest}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;

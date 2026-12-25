//! Whole GPTK folders: copying one with what its signature needs, recording
//! what it holds, and putting new ones in place of the old, all together,
//! without ever leaving neither or a mix.
//!
//! std offers no atomic exchange of two folders (`renamex_np` with
//! `RENAME_SWAP` would need `unsafe`, which core forbids), so a swap is two
//! renames per folder through a `.cuvee-previous` folder, every old tree
//! aside before any new one goes in, and [`repair_all`] finishes or undoes
//! a swap a crash interrupted.

use crate::fsx::fs;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::digest;

/// Suffixes of the folders beside the GPTK folder during an install: the
/// new tree being built, and the old one between the two renames.
const INCOMING: &str = ".cuvee-incoming";
const PREVIOUS: &str = ".cuvee-previous";
/// The file that alone fills the folder moved aside for a folder that had
/// no tree, so that undoing the swap leaves none again.
const NONE: &str = ".cuvee-none";
/// Suffix of the folder that marker is put in before it becomes the
/// folder moved aside, in one rename, so a crash never leaves that folder
/// without it.
const MARKING: &str = ".cuvee-marking";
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
    let output = crate::fsx::ditto_copy(from, to)
        .map_err(|e| e.to_string())?
        .output()
        .map_err(|e| format!("{} could not be run: {e}", crate::fsx::DITTO))?;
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

fn marking(dir: &Path) -> PathBuf {
    beside(dir, MARKING)
}

fn beside(dir: &Path, suffix: &str) -> PathBuf {
    let mut name = dir.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    dir.with_file_name(name)
}

/// Puts `dir`'s incoming tree in its place, as [`swap_all`] does for one.
pub(crate) fn swap(dir: &Path) -> Result<Option<String>, String> {
    swap_all(&[dir])
}

/// Puts each of `dirs`' incoming trees in its place, all or none: every
/// old tree goes aside first (a folder that had none is marked so), then
/// every new one goes in, then the old ones are deleted. When one cannot
/// go aside or in, every new tree goes back to being incoming and every
/// old one back in place. Returns a note when an old tree could not be
/// deleted; [`repair_all`] deletes it later.
pub(crate) fn swap_all(dirs: &[&Path]) -> Result<Option<String>, String> {
    let mut aside: Vec<&Path> = Vec::new();
    for &dir in dirs {
        if let Err(e) = move_aside(dir) {
            let back = undo(&aside, &[]);
            return Err(with_back(
                format!("{} could not be moved aside: {e}", dir.display()),
                back,
            ));
        }
        aside.push(dir);
    }
    let mut placed: Vec<&Path> = Vec::new();
    for &dir in dirs {
        if let Err(e) = fs::rename(incoming(dir), dir) {
            let back = undo(dirs, &placed);
            let old = if dirs.len() == 1 {
                "the old one is"
            } else {
                "the old ones are"
            };
            return Err(match back {
                None => format!("the new tree could not be put in place ({e}); {old} back"),
                Some(back) => format!("the new tree could not be put in place ({e}) and {back}"),
            });
        }
        placed.push(dir);
    }
    let notes: Vec<String> = dirs
        .iter()
        .filter_map(|dir| {
            let previous = previous(dir);
            fs::remove_dir_all(&previous).err().map(|e| {
                format!(
                    "{} could not be deleted ({e}); it goes on the next run",
                    previous.display()
                )
            })
        })
        .collect();
    Ok((!notes.is_empty()).then(|| notes.join("; ")))
}

/// Moves `dir` aside, or marks that it had no tree: the marker is made
/// under its own name, then renamed, so the folder moved aside is never
/// there without it.
fn move_aside(dir: &Path) -> std::io::Result<()> {
    if dir.exists() {
        return fs::rename(dir, previous(dir));
    }
    let marking = marking(dir);
    let marked = fs::create_dir(&marking)
        .and_then(|()| fs::write(marking.join(NONE), b""))
        .and_then(|()| fs::rename(&marking, previous(dir)));
    if marked.is_err() {
        let _ = fs::remove_dir_all(&marking);
    }
    marked
}

/// Whether the tree moved aside for `dir` marks that it had none.
fn had_none(dir: &Path) -> bool {
    let previous = previous(dir);
    previous.join(NONE).exists()
        && fs::read_dir(&previous).is_ok_and(|entries| entries.count() == 1)
}

/// Undoes a swap of `aside`, the folders moved aside, whose new trees at
/// `placed` went in: each new tree becomes incoming again and each old
/// one goes back. Says what could not be put back.
fn undo(aside: &[&Path], placed: &[&Path]) -> Option<String> {
    let mut failed = Vec::new();
    for &dir in placed {
        if let Err(e) = fs::rename(dir, incoming(dir)) {
            failed.push(format!("{} could not be moved back ({e})", dir.display()));
        }
    }
    for &dir in aside {
        let previous = previous(dir);
        let back = if had_none(dir) {
            fs::remove_dir_all(&previous)
        } else {
            fs::rename(&previous, dir)
        };
        if let Err(e) = back {
            failed.push(format!(
                "the old one could not be put back ({e}); it is at {}",
                previous.display()
            ));
        }
    }
    (!failed.is_empty()).then(|| failed.join("; "))
}

fn with_back(error: String, back: Option<String>) -> String {
    match back {
        None => error,
        Some(back) => format!("{error}, and {back}"),
    }
}

/// Finishes or undoes what a crash left beside `dir`, as [`repair_all`]
/// does for one.
pub(crate) fn repair(dir: &Path) -> Result<Vec<String>, String> {
    repair_all(&[dir])
}

/// Finishes or undoes what a crash left beside `dirs`, the folders one
/// swap changes together. A swap that put every new tree in is finished:
/// the old trees are deleted. One that did not is undone: each new tree
/// that went in is deleted and each old one goes back. An incoming tree,
/// which never got in, is deleted, and so is a marker of a folder with no
/// tree that never got its name. Returns a line for the log per repair.
pub(crate) fn repair_all(dirs: &[&Path]) -> Result<Vec<String>, String> {
    let mut done = Vec::new();
    let aside: Vec<&Path> = dirs
        .iter()
        .copied()
        .filter(|dir| previous(dir).exists())
        .collect();
    let finished = aside.iter().all(|dir| dir.exists());
    for &dir in &aside {
        let previous = previous(dir);
        if finished {
            fs::remove_dir_all(&previous)
                .map_err(|e| format!("{} could not be deleted: {e}", previous.display()))?;
            done.push(format!(
                "{}: deleted the old tree an interrupted install left",
                previous.display()
            ));
            continue;
        }
        if dir.exists() {
            fs::remove_dir_all(dir)
                .map_err(|e| format!("{} could not be deleted: {e}", dir.display()))?;
            done.push(format!(
                "{}: deleted the new tree an interrupted install put in before the others",
                dir.display()
            ));
        }
        if had_none(dir) {
            fs::remove_dir_all(&previous)
                .map_err(|e| format!("{} could not be deleted: {e}", previous.display()))?;
        } else {
            fs::rename(&previous, dir)
                .map_err(|e| format!("{} could not be put back: {e}", previous.display()))?;
            done.push(format!(
                "{}: put back the tree an interrupted install moved aside",
                dir.display()
            ));
        }
    }
    for &dir in dirs {
        let marking = marking(dir);
        if marking.exists() {
            fs::remove_dir_all(&marking)
                .map_err(|e| format!("{} could not be deleted: {e}", marking.display()))?;
            done.push(format!(
                "{}: deleted the marker an interrupted install was making",
                marking.display()
            ));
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
    }
    Ok(done)
}

/// Whether the vendor's own tree at `now` is the one kept at `kept`, whose
/// record is `record`, leaving the files `but` out of both. A version number
/// may stay the same while the tree changes, and Restore would then put the
/// kept one, of another build, back over it.
pub(crate) fn is_kept(
    now: &Path,
    kept: &Path,
    record: &Path,
    but: &[&str],
) -> Result<bool, String> {
    match Manifest::read(record)? {
        Some(manifest) => manifest.matches_but(now, but),
        None => Manifest::of_tree(kept, None)?.matches_but(now, but),
    }
}

/// Why nothing was done over the vendor's own `what` where [`is_kept`] says
/// that the one at `kept` is another.
pub(crate) fn another_is_kept(what: &str, kept: &Path) -> String {
    format!(
        "{what} is not the one Cuvee kept for the same version number, so nothing was changed: \
         Restore would put that other one back. Move {} elsewhere to have this one kept.",
        kept.display()
    )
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
        self.matches_but(root, &[])
    }

    /// Whether the tree at `root` holds what this manifest says, leaving
    /// the files `but` out of both.
    pub(crate) fn matches_but(&self, root: &Path, but: &[&str]) -> Result<bool, String> {
        let compared = |files: &BTreeMap<String, String>| -> BTreeMap<String, String> {
            files
                .iter()
                .filter(|(path, _)| !but.contains(&path.as_str()))
                .map(|(path, entry)| (path.clone(), entry.clone()))
                .collect()
        };
        Ok(compared(&Manifest::of_tree(root, None)?.files) == compared(&self.files))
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
            let sum = digest::sha256_hex(&data);
            files.insert(relative, format!("{SHA256_PREFIX}{sum}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;

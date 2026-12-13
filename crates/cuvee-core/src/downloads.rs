//! Downloads kept for reuse: GPTK disk images and DXMT build archives, each
//! in a folder of its own under Cuvee's `Downloads/Kept`, named by what it
//! is.
//!
//! The rules, each tested in `downloads::tests`:
//!
//! 1. An entry is kept whole or not at all: its files go into a hidden
//!    folder first, which takes the entry's name only once every file and
//!    the record are in. A hidden folder an interrupted keep left is
//!    removed by the next keep of that entry.
//! 2. The record lists each file's SHA-256 and size as it was kept. Before
//!    reuse, each file the caller wants is checked against the size and
//!    SHA-256 it names: the listing's for DXMT, the record's for GPTK. An
//!    entry that fails, or has no readable record, is removed, saying why.
//! 3. Keeping or reusing an entry makes it the most recent of its kind;
//!    only the [`KEPT_PER_KIND`] most recent are kept. One that cannot be
//!    removed is named in a sentence for the caller's log.
//! 4. Clearing removes every entry of every kind. The space reported is
//!    every byte under the kept folder.
//! 5. Asking whether an entry is kept changes nothing: no entry becomes
//!    the most recent, none is removed. It checks the record and each
//!    file's size; the checksums wait for reuse, which checks them first,
//!    since reading a whole disk image to answer would take seconds.

use crate::fsx::fs::{self};
use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::digest;
use crate::error::{Result, io_at};
use crate::paths::Paths;

/// The folder under Cuvee's downloads that holds the kept entries.
const KEPT_DIR: &str = "Kept";
/// Entries kept of each kind: the one in use and the one before it, so
/// going back a version downloads nothing.
pub(crate) const KEPT_PER_KIND: usize = 2;
/// The file in an entry that lists its files.
const RECORD: &str = "record";
/// Between a record line's checksum, size and file name, as `shasum`
/// separates them.
const SEPARATOR: &str = "  ";
/// What a folder an unfinished keep writes into starts with, so listing
/// entries skips it.
const HIDDEN: char = '.';

/// The kinds of download kept, each in its own folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Gptk,
    Dxmt,
}

impl Kind {
    fn folder(self) -> &'static str {
        match self {
            Kind::Gptk => "GPTK",
            Kind::Dxmt => "DXMT",
        }
    }
}

/// What a kept file must be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Expected {
    /// The file's name in its entry.
    pub name: String,
    pub size: u64,
    /// Lower-case hex.
    pub sha256: String,
}

/// What looking for an entry found.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Found {
    /// Nothing is kept under the name.
    Missing,
    /// The entry's folder; every file wanted passed its check.
    Ready(PathBuf),
    /// The entry failed its check and was removed; why, in a sentence's
    /// middle.
    Refused(String),
}

/// The kept entries of one kind.
pub(crate) struct Shelf {
    dir: PathBuf,
    kind: Kind,
    /// What [`Shelf::left_behind`] hands over.
    left: RefCell<Vec<String>>,
}

/// The folder every kind's entries are under.
pub(crate) fn kept_dir(paths: &Paths) -> PathBuf {
    paths.downloads().join(KEPT_DIR)
}

impl Shelf {
    pub(crate) fn new(paths: &Paths, kind: Kind) -> Shelf {
        Shelf {
            dir: kept_dir(paths).join(kind.folder()),
            kind,
            left: RefCell::new(Vec::new()),
        }
    }

    /// A sentence for each entry pruning could not remove since the last
    /// call, for the caller's log: the shelf has none of its own, and an
    /// entry left there takes space for good until it is cleared by hand.
    pub(crate) fn left_behind(&self) -> Vec<String> {
        self.left.take()
    }

    /// The entry named `name`, checked against `wanted`, or against its
    /// own record when `wanted` is `None`. A ready entry becomes the most
    /// recent; a refused one is removed.
    pub(crate) fn find(&self, name: &str, wanted: Option<&[Expected]>) -> Found {
        let entry = self.dir.join(name);
        if !entry.is_dir() {
            return Found::Missing;
        }
        let checked = read_record(&entry).and_then(|record| {
            let wanted = wanted.unwrap_or(&record);
            wanted.iter().try_for_each(|file| check(&entry, file))?;
            mark_used(&entry).map_err(|error| format!("its record could not be updated: {error}"))
        });
        match checked {
            Ok(()) => {
                self.prune();
                Found::Ready(entry)
            }
            Err(why) => Found::Refused(discard(&entry, why)),
        }
    }

    /// Whether the entry `name` is kept whole, as rule 5 asks: its record
    /// reads and each file of `wanted`, or of the record when `wanted` is
    /// `None`, is there at the size named.
    pub(crate) fn holds(&self, name: &str, wanted: Option<&[Expected]>) -> bool {
        let entry = self.dir.join(name);
        entry.is_dir()
            && read_record(&entry).is_ok_and(|record| {
                wanted
                    .unwrap_or(&record)
                    .iter()
                    .all(|file| check_size(&entry, file).is_ok())
            })
    }

    /// Where the file `file` of the entry `name` is, with the SHA-256 the
    /// entry's record gives it; `None` when the entry, its record or the
    /// file's line is missing. A look that reads only the record, as rule
    /// 5 asks: after [`Shelf::find`] the file is that checksum.
    pub(crate) fn recorded(&self, name: &str, file: &str) -> Option<(PathBuf, String)> {
        let entry = self.dir.join(name);
        let record = read_record(&entry).ok()?;
        let line = record.into_iter().find(|kept| kept.name == file)?;
        Some((entry.join(file), line.sha256))
    }

    /// Moves each file of `files` into the entry `name`, under the name
    /// given with it, records them and makes the entry the most recent.
    /// An entry of that name kept before is replaced. On a failure nothing
    /// of the entry is left, and the files not yet moved stay where they
    /// were.
    pub(crate) fn keep(&self, name: &str, files: &[(&Path, &str)]) -> Result<PathBuf> {
        let entry = self.dir.join(name);
        let staging = self.dir.join(format!("{HIDDEN}{name}"));
        remove_dir(&staging)?;
        fs::create_dir_all(&staging).map_err(io_at(&staging))?;
        let kept = fill(&staging, files).and_then(|()| {
            remove_dir(&entry)?;
            fs::rename(&staging, &entry).map_err(io_at(&entry))
        });
        if let Err(error) = kept {
            let _ = fs::remove_dir_all(&staging);
            return Err(error);
        }
        self.prune();
        Ok(entry)
    }

    /// Removes every entry but the [`KEPT_PER_KIND`] most recent, and any
    /// without a record. One that cannot be removed is named for
    /// [`Shelf::left_behind`].
    fn prune(&self) {
        let Ok(listed) = fs::read_dir(&self.dir) else {
            return;
        };
        let mut entries: Vec<(Option<SystemTime>, PathBuf)> = listed
            .filter_map(|item| item.ok().map(|item| item.path()))
            .filter(|path| path.is_dir() && !is_hidden(path))
            .map(|path| (used(&path), path))
            .collect();
        // Newest first; an entry without a record sorts last.
        entries.sort_by_key(|(when, _)| std::cmp::Reverse(*when));
        for (index, (when, path)) in entries.iter().enumerate() {
            let why = if when.is_none() {
                "has no record".to_owned()
            } else if index >= KEPT_PER_KIND {
                format!("is past the last {KEPT_PER_KIND} kept")
            } else {
                continue;
            };
            if let Err(error) = fs::remove_dir_all(path) {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.left.borrow_mut().push(format!(
                    "{} {name} kept in Downloads {}. Remove {} by hand.",
                    self.kind.folder(),
                    not_removed(&why, &error),
                    path.display()
                ));
            }
        }
    }
}

/// Bytes every kept entry takes, hidden folders included.
pub(crate) fn size(paths: &Paths) -> Result<u64> {
    let dir = kept_dir(paths);
    match fs::symlink_metadata(&dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(io_at(&dir)(error)),
        Ok(_) => bytes_under(&dir),
    }
}

/// Removes every kept entry of every kind, and returns the bytes they took.
pub(crate) fn clear(paths: &Paths) -> Result<u64> {
    let freed = size(paths)?;
    remove_dir(&kept_dir(paths))?;
    Ok(freed)
}

/// Moves `files` into `staging` and writes their record there.
fn fill(staging: &Path, files: &[(&Path, &str)]) -> Result<()> {
    let mut record = String::new();
    for (from, name) in files {
        let to = staging.join(name);
        fs::rename(from, &to).map_err(io_at(&to))?;
        let size = fs::metadata(&to).map_err(io_at(&to))?.len();
        let sha256 = digest::sha256_file_hex(&to).map_err(io_at(&to))?;
        record.push_str(&format!("{sha256}{SEPARATOR}{size}{SEPARATOR}{name}\n"));
    }
    let path = staging.join(RECORD);
    fs::write(&path, record).map_err(io_at(&path))
}

/// Removes `entry`, refused for `why`, and says why it was refused, adding
/// that it could not be removed when it could not: an entry left there is
/// found and refused again at every use, and only the log says what to
/// clear by hand.
pub(crate) fn discard(entry: &Path, why: String) -> String {
    match fs::remove_dir_all(entry) {
        Ok(()) => why,
        Err(error) => not_removed(&why, &error),
    }
}

/// Fails with the first of `shelf`'s [`Shelf::left_behind`] lines, for a
/// keep that has no log to say it in.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn nothing_left_behind(shelf: &Shelf) -> Result<()> {
    match shelf.left_behind().into_iter().next() {
        None => Ok(()),
        Some(line) => Err(io_at(&shelf.dir)(io::Error::other(line))),
    }
}

/// `why` an entry was to go, and that removing it failed with `error`.
fn not_removed(why: &str, error: &io::Error) -> String {
    format!("{why}, and it could not be removed: {error}")
}

/// The files an entry's record lists, or why it cannot be read.
fn read_record(entry: &Path) -> std::result::Result<Vec<Expected>, String> {
    let text = fs::read_to_string(entry.join(RECORD))
        .map_err(|error| format!("its record could not be read: {error}"))?;
    text.lines()
        .map(|line| {
            let mut parts = line.splitn(3, SEPARATOR);
            let (Some(sha256), Some(size), Some(name)) = (parts.next(), parts.next(), parts.next())
            else {
                return Err(format!(
                    "its record has a line that is not checksum, size and name: {line}"
                ));
            };
            let size = size
                .parse()
                .map_err(|_| format!("its record gives {name} the size \"{size}\""))?;
            Ok(Expected {
                name: name.to_owned(),
                size,
                sha256: sha256.to_owned(),
            })
        })
        .collect()
}

/// Whether the file `file` names in `entry` is the size and SHA-256 it
/// names; why not, if it is not.
fn check(entry: &Path, file: &Expected) -> std::result::Result<(), String> {
    let path = check_size(entry, file)?;
    let sha256 = digest::sha256_file_hex(&path)
        .map_err(|error| format!("{} could not be read: {error}", file.name))?;
    if sha256 != file.sha256 {
        return Err(format!("{}'s checksum is not the one expected", file.name));
    }
    Ok(())
}

/// Where the file `file` names in `entry` is, when it is a plain file of
/// the size it names; why not, if it is not.
fn check_size(entry: &Path, file: &Expected) -> std::result::Result<PathBuf, String> {
    if !is_plain_name(&file.name) {
        return Err(format!("{} is not a file name", file.name));
    }
    let path = entry.join(&file.name);
    let size = fs::symlink_metadata(&path)
        .ok()
        .filter(|meta| meta.is_file())
        .map(|meta| meta.len())
        .ok_or_else(|| format!("{} is missing", file.name))?;
    if size != file.size {
        return Err(format!(
            "{} holds {size} bytes, not the {} expected",
            file.name, file.size
        ));
    }
    Ok(path)
}

/// A name that stays inside the entry: no separator, not `.` or `..`, and
/// not the record's.
fn is_plain_name(name: &str) -> bool {
    !name.is_empty() && !name.contains('/') && name != "." && name != ".." && name != RECORD
}

/// Makes `entry` the most recent of its kind.
fn mark_used(entry: &Path) -> io::Result<()> {
    fs::set_modified(entry.join(RECORD), SystemTime::now())
}

/// When `entry` was last kept or reused; `None` without a record.
fn used(entry: &Path) -> Option<SystemTime> {
    fs::metadata(entry.join(RECORD)).ok()?.modified().ok()
}

fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with(HIDDEN))
}

fn remove_dir(path: &Path) -> Result<()> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(io_at(path)(error)),
        _ => Ok(()),
    }
}

/// Bytes of every file under `dir`, links not followed.
fn bytes_under(dir: &Path) -> Result<u64> {
    let mut total = 0;
    for item in fs::read_dir(dir).map_err(io_at(dir))? {
        let path = item.map_err(io_at(dir))?.path();
        let meta = fs::symlink_metadata(&path).map_err(io_at(&path))?;
        total += if meta.is_dir() {
            bytes_under(&path)?
        } else {
            meta.len()
        };
    }
    Ok(total)
}

#[cfg(test)]
mod tests;

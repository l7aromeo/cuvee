//! Each sample-mode launch's own copy of a scenario's disk, so every launch
//! starts from the scenario as `xtask sample-disk` built it and none sees
//! what an earlier one wrote. A copy is `<pid>-<scenario>` beside the
//! built disks, named after the launch's process. `ditto` clones it on
//! APFS, which takes a fraction of a second and shares the built disk's
//! blocks until either is written. Each launch removes the copies of launches that
//! have ended, so a launch that crashed leaves its copy only until the
//! next.

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};

use rustix::io::Errno;
use rustix::process::{Pid, getpriority_process, test_kill_process};

use crate::error::{Error, Result};
use crate::fsx;
use crate::paths::{self, Paths, SAMPLE_MARK, SAMPLE_MARKER};

/// The file at a sample disk's root that lists permissions the build left
/// for opening the disk to set, as `[path below the root, mode]` pairs in
/// the order they are set. A file no one may read could not be copied for
/// each launch, so a disk is built readable and declares its locks.
pub(crate) const SAMPLE_LOCKS: &str = ".cuvee-sample-locks";
/// What a folder of a copy is given before the copy is removed: the
/// owner's read, write and search, so what is in it can go.
const UNLOCKED_FOLDER: u32 = 0o700;

/// The disk this launch runs on: a new copy of `scenario`'s built disk,
/// after removing the copies of launches that have ended.
pub fn sample_launch(scenario: &str) -> Result<PathBuf> {
    copy_for_launch(&paths::sample_disk(scenario)?, std::process::id())
}

/// A new copy of the sample disk `built` for the launch of process `own`,
/// beside it as `<own>-<name>`. A copy an earlier process with the same id
/// left there is replaced; anything else there is refused rather than
/// written into.
pub(crate) fn copy_for_launch(built: &Path, own: u32) -> Result<PathBuf> {
    // `ditto` would copy any folder: only a sample disk is copied.
    Paths::sample(built)?;
    copy_beside(built, own)
}

/// What [`copy_for_launch`] does once `built` is known to be a sample disk:
/// sweeps the folder it lies in, then copies it there for process `own`.
fn copy_beside(built: &Path, own: u32) -> Result<PathBuf> {
    let refused = |why: String| Error::NotSampleDisk {
        path: built.to_path_buf(),
        why,
    };
    let (Some(disks), Some(name)) = (built.parent(), built.file_name()) else {
        return Err(refused("it names no folder".into()));
    };
    sweep(disks);
    let mut copy_name = OsString::from(format!("{own}-"));
    copy_name.push(name);
    let copy = disks.join(copy_name);
    match remove_copy(&copy) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            return Err(refused(format!(
                "{} is there and is no copy this launch may replace: {e}",
                copy.display()
            )));
        }
        _ => {}
    }
    crate::gptk::tree::copy(built, &copy)
        .map_err(|e| refused(format!("its copy for this launch could not be made: {e}")))?;
    Ok(copy)
}

/// Removes the copies in `disks` whose launch has ended: each folder
/// named `<pid>-…` after a process that is gone and holding the sample
/// mark. A folder of a running process's, this one's included, stays, as
/// does one that cannot be removed: the next launch tries again.
fn sweep(disks: &Path) {
    sweep_with(disks, running, exists);
}

/// [`sweep`], with `runs` and `is` the two checks of whether a process is
/// there. A copy goes only when both say its launch is gone, so that one
/// check wrong, as a mutant of it is under mutation testing, never removes
/// the copy of a launch still running, another test run's included. The
/// condition holds the two checks and nothing else: a third term joined by
/// `&&` would let one mutant turn it into `a || (b && c)`.
fn sweep_with(disks: &Path, runs: fn(Pid) -> bool, is: fn(Pid) -> bool) {
    let Ok(entries) = fsx::fs::read_dir(disks) else {
        return;
    };
    for entry in entries.flatten() {
        let Some(pid) = owner(&entry.file_name()) else {
            continue;
        };
        if !runs(pid) && !is(pid) {
            let _ = remove_copy(&entry.path());
        }
    }
}

/// Sets the permissions the sample disk at `root` declares in
/// [`SAMPLE_LOCKS`], in order; a disk that declares none is left as it is.
/// Each is set through fsx, which keeps it on the disk once the process is
/// confined to it, and a path that is not plainly below the root is
/// refused.
pub(crate) fn apply_locks(root: &Path) -> Result<()> {
    let declared = root.join(SAMPLE_LOCKS);
    let json = match fsx::fs::read(&declared) {
        Ok(json) => json,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(crate::error::io_at(&declared)(e)),
    };
    let refused = |why: String| Error::NotSampleDisk {
        path: declared.clone(),
        why,
    };
    let locks: Vec<(PathBuf, u32)> =
        serde_json::from_slice(&json).map_err(|e| refused(format!("it cannot be read: {e}")))?;
    for (path, mode) in locks {
        let below = !path.as_os_str().is_empty()
            && path.components().all(|c| matches!(c, Component::Normal(_)));
        if !below {
            return Err(refused(format!(
                "{} is not a path below the disk",
                path.display()
            )));
        }
        let target = root.join(&path);
        fsx::fs::set_permissions(&target, fsx::fs::Permissions::from_mode(mode))
            .map_err(crate::error::io_at(&target))?;
    }
    Ok(())
}

/// Removes `path` if it is a copy: a folder, not a link to one, that holds
/// the sample mark. Its folders are unlocked first, as a disk may lock one.
/// Removal never follows a link: one inside the copy goes as a link, and
/// what it leads to stays.
fn remove_copy(path: &Path) -> io::Result<()> {
    let not_copy = |why: &str| io::Error::new(io::ErrorKind::InvalidInput, why.to_owned());
    if !fsx::fs::symlink_metadata(path)?.is_dir() {
        return Err(not_copy("it is not a folder"));
    }
    let marker = path.join(SAMPLE_MARKER);
    let marked = fsx::fs::symlink_metadata(&marker).is_ok_and(|meta| meta.is_file())
        && fsx::fs::read(&marker).is_ok_and(|mark| mark == SAMPLE_MARK.as_bytes());
    if !marked {
        return Err(not_copy("it holds no sample mark"));
    }
    unlock_folders(path);
    fsx::fs::remove_dir_all(path)
}

/// Gives the owner read, write and search on the folder `path` and every
/// folder below it, so all it holds can be removed. A link is never
/// followed. A folder that cannot be unlocked shows as the removal's
/// failure.
fn unlock_folders(path: &Path) {
    if !fsx::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir()) {
        return;
    }
    let _ = fsx::fs::set_permissions(path, fsx::fs::Permissions::from_mode(UNLOCKED_FOLDER));
    for entry in fsx::fs::read_dir(path).into_iter().flatten().flatten() {
        unlock_folders(&entry.path());
    }
}

/// The process a folder's name says made it: the digits before its first
/// `-`. None for any other name, such as each scenario's `xtask
/// sample-disk` builds, or an id no process can have.
pub(crate) fn owner(name: &OsStr) -> Option<Pid> {
    let (digits, _) = name.to_str()?.split_once('-')?;
    // Digits only: `parse` takes a sign too. None are no number, too many
    // no pid, and 0 no process.
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Pid::from_raw(digits.parse().ok()?)
}

/// Whether process `pid` runs. `kill` with no signal answers ESRCH only
/// for a process that is gone; EPERM is one of another user's, and any
/// other answer counts as running, so nothing in use is removed.
pub(crate) fn running(pid: Pid) -> bool {
    !matches!(test_kill_process(pid), Err(Errno::SRCH))
}

/// Whether process `pid` is there, asked apart from [`running`]:
/// `getpriority` answers ESRCH only for a process that is gone, and needs
/// no permission to ask about another user's.
pub(crate) fn exists(pid: Pid) -> bool {
    !matches!(getpriority_process(Some(pid)), Err(Errno::SRCH))
}

#[cfg(test)]
mod tests;

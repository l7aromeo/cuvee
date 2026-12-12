//! Scratch folders for tests, all under `$TMPDIR/cuvee-tests/`.
//!
//! Each [`tempdir`] is a folder there, `<pid>-<random>` after the process
//! that made it, removed when dropped, so a run whose tests all end leaves
//! nothing. A process ended by a signal (a stopped run, or a timeout in
//! nextest or cargo-mutants) drops nothing, so the first call in each
//! process sweeps the folders of processes that have ended, along with any
//! disk image still mounted in one. A folder goes only when two checks of
//! their own both say its process is gone: cargo-mutants runs several
//! mutants at a time, each its own build sharing this folder, and a mutant
//! of one check must not remove the folders of another build's tests. The
//! Swift tests name their folders there the same way, so this sweep clears
//! what a stopped Swift run left too.
//!
//! What every test of a run needs alike and takes seconds to make, such as
//! a disk image, is made once per run instead ([`shared`]), in a folder
//! named after the process running the tests, which the same sweep removes
//! once that process has ended: the run's one leftover until the next.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::UNIX_EPOCH;

use rustix::process::{Pid, getppid};
use tempfile::TempDir;

use crate::dmg;
use crate::dmg::testing::Volume;
use crate::sample_launch::{exists, owner, running};

/// The folder in the system's temporary folder that holds every test
/// process's folder, named so that leftovers are easy to find.
const ROOT: &str = "cuvee-tests";
/// Names a run's shared folder, after the id of the process running the
/// tests: `<pid>-shared`.
const SHARED: &str = "shared";
/// Marks a folder a sweep has taken for removal, after the sweeping
/// process's id: no other sweep touches it while that process runs.
const CLAIMED: &str = "removing";
/// macOS's tool that unmounts a volume by its mount point.
const UMOUNT: &str = "/sbin/umount";
/// Unmounts a leftover even while a file in it is open. Only a volume
/// mounted in a folder a sweep has claimed is unmounted: the process that
/// made the folder has ended, so whatever holds the volume is a leftover
/// too.
const FORCE: &str = "-f";
/// macOS's tools for file flags and permissions.
const CHFLAGS: &str = "/usr/bin/chflags";
const CHMOD: &str = "/bin/chmod";
/// The flags that make `chflags` and `chmod` change a folder alone, or
/// everything under it as well.
const ITSELF: &[&str] = &[];
const EVERYTHING: &[&str] = &["-R"];

/// A new empty folder for one test, `$TMPDIR/cuvee-tests/<pid>-…`, removed
/// when dropped. Every folder a test makes at run time comes from here;
/// clippy refuses the other ways.
pub fn tempdir() -> TempDir {
    tempfile::Builder::new()
        .prefix(&format!("{}-", std::process::id()))
        .tempdir_in(root())
        .unwrap()
}

/// A new empty folder among the sample disks,
/// `$TMPDIR/cuvee-tests/sample/<pid>-…`, removed when dropped, for tests
/// of what only a sample disk may hold. The first call in each process
/// sweeps what ended processes left there, as [`tempdir`] does; the disks
/// `xtask sample-disk` builds there are named by their scenario and left
/// alone.
pub fn sample_tempdir() -> TempDir {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    let folder = FOLDER.get_or_init(|| {
        let folder = crate::paths::sample_disks();
        std::fs::create_dir_all(&folder).unwrap();
        sweep(&folder, std::process::id());
        folder
    });
    tempfile::Builder::new()
        .prefix(&format!("{}-", std::process::id()))
        .tempdir_in(folder)
        .unwrap()
}

/// Whether `path` leads to a file among the test folders, through any
/// `..` or link on the way.
pub(crate) fn holds(path: &Path) -> bool {
    path.canonicalize()
        .is_ok_and(|path| path.starts_with(root()))
}

/// `$TMPDIR/cuvee-tests/`, with every link on the way resolved: made on
/// first use in each process, after sweeping what ended processes left
/// there.
pub(crate) fn root() -> &'static Path {
    static SWEPT: OnceLock<PathBuf> = OnceLock::new();
    SWEPT.get_or_init(|| {
        #[expect(
            clippy::disallowed_methods,
            reason = "the one place tests read the temporary folder"
        )]
        let root = std::env::temp_dir().join(ROOT);
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        sweep(&root, std::process::id());
        root
    })
}

/// The file `name` that `make` writes to the path it is given, made once
/// per test run and build of the test binary rather than once per test.
/// nextest runs each test in a process of its own; their parent, the
/// process running the tests, names the run's folder in `cuvee-tests/`,
/// which the sweep removes once that process has ended, as it removes a
/// test's own. `cargo test` runs a binary's tests in one process, its
/// parent cargo, which names the folder the same way. Inside the folder,
/// the build's key ([`build_key`]) keeps one build's file from another's:
/// a mutant's rebuilt binary never reads what the unmutated code made,
/// even in a run whose process id an ended run had.
pub(crate) fn shared(name: &str, make: impl FnOnce(&Path)) -> Vec<u8> {
    // Every process but launchd has a parent.
    let runner = getppid().unwrap().as_raw_pid();
    let folder = root().join(format!("{runner}-{SHARED}"));
    let binary = std::env::current_exe().unwrap();
    shared_in(&folder, &build_key(&binary), name, make)
}

/// What tells one build of the binary at `path` from another: its name,
/// size and time of change, which every link of a new build sets anew.
fn build_key(path: &Path) -> String {
    let metadata = fs::metadata(path).unwrap();
    let changed = metadata
        .modified()
        .unwrap()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let name = path.file_name().unwrap().to_string_lossy();
    format!("{name}-{}-{changed}", metadata.len())
}

/// The file `name` of build `key` in `folder`: read when a process made it
/// already, otherwise made with `make` in this process's own folder and
/// renamed into `folder` whole, so no process reads a half-written one.
/// Two processes may make it at once; the later rename replaces the
/// earlier's file with an equal one, and a process reading the earlier
/// keeps reading it, as a replaced file stays whole while it is open.
fn shared_in(folder: &Path, key: &str, name: &str, make: impl FnOnce(&Path)) -> Vec<u8> {
    let path = folder.join(format!("{key}-{name}"));
    match fs::read(&path) {
        Ok(bytes) => return bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => panic!("{}: {e}", path.display()),
    }
    let dir = tempdir();
    let made = dir.path().join(name);
    make(&made);
    let bytes = fs::read(&made).unwrap();
    fs::create_dir_all(folder).unwrap();
    fs::rename(&made, &path).unwrap();
    bytes
}

/// Removes the folders in `root` that ended processes left. A folder is
/// named `<pid>-…` after the process that made it, and goes once that
/// process is gone. A process with a dead one's id, this one included,
/// only delays its removal. Other names are left alone. `own`, this
/// process's id, names the folders it claims.
///
/// # Panics
///
/// When a leftover cannot be removed, naming it, the error, and how to
/// clear it by hand: a leak is never silent.
pub(crate) fn sweep(root: &Path, own: u32) {
    sweep_with(root, own, running, exists);
}

/// [`sweep`], with `runs` and `is` the two checks of whether a process is
/// there. A folder goes only when both say its process is gone, so that
/// one check wrong, as a mutant of it is, never removes a folder in use.
fn sweep_with(root: &Path, own: u32, runs: fn(Pid) -> bool, is: fn(Pid) -> bool) {
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return,
        Err(e) => panic!("{}", stuck(root, &e)),
    };
    for entry in entries {
        let entry = entry.unwrap_or_else(|e| panic!("{}", stuck(root, &e)));
        let Some(pid) = owner(&entry.file_name()) else {
            continue;
        };
        if !runs(pid) && !is(pid) {
            remove(root, &entry.path(), own);
        }
    }
}

/// Removes `folder`, an ended process's folder in `root`, after detaching
/// every disk image still mounted in it. Another sweep may be removing it
/// at the same time: the one that renames it first, to
/// `<own>-removing-<name>`, removes it, and the other leaves it.
fn remove(root: &Path, folder: &Path, own: u32) {
    // What a passing process leaves: its folder, empty.
    if std::fs::remove_dir(folder).is_ok() {
        return;
    }
    let Some(name) = folder.file_name() else {
        return;
    };
    let mut claimed = OsString::from(format!("{own}-{CLAIMED}-"));
    claimed.push(name);
    let claimed = root.join(claimed);
    // An immutable folder cannot be renamed, nor, on macOS 15, one its
    // owner cannot write: it is unlocked and tried once more.
    let claim = std::fs::rename(folder, &claimed).or_else(|_| {
        unlock(folder, ITSELF);
        std::fs::rename(folder, &claimed)
    });
    match claim {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return,
        Err(e) => panic!("{}", stuck(folder, &e)),
    }
    // Detached only once claimed, so no other sweep works on it meanwhile.
    for volume in dmg::testing::volumes_under(&claimed) {
        // A failure shows below: removing a folder with a mount in it fails.
        detach(&volume);
    }
    if std::fs::remove_dir_all(&claimed).is_err() {
        unlock(&claimed, EVERYTHING);
        if let Err(e) = std::fs::remove_dir_all(&claimed) {
            panic!("{}", stuck(&claimed, &e));
        }
    }
}

/// Detaches `volume`, a disk image a test left mounted in a folder this
/// sweep has claimed. Disk tools cannot unmount a volume whose mount point
/// was renamed after it was mounted (hdiutil answers "Resource busy", with
/// `-force` too), as claiming does, so the volume is unmounted by its mount
/// point first and its image ejected by device after. The image is ejected
/// only once that unmount succeeded: until it is ejected, the image keeps
/// the device, so it cannot name another disk by then. The sweep detaches on its own rather
/// than through [`dmg::detach`], the code under test, so that what a broken
/// build of that leaves, such as a mutant's, the next build's sweep still
/// clears.
fn detach(volume: &Volume) {
    let unmounted = Command::new(UMOUNT)
        .arg(FORCE)
        .arg(&volume.mount)
        .output()
        .is_ok_and(|output| output.status.success());
    if unmounted {
        let _ = Command::new(crate::fsx::DISKUTIL)
            .arg("eject")
            .arg(&volume.device)
            .output();
    }
}

/// Makes `folder` removable, or with [`EVERYTHING`] all it holds too:
/// clears the immutable flag a test may set (`chflags uchg`), then gives the
/// owner write and search permission a read-only test may take away. A
/// failure here shows as the rename's or the removal's.
fn unlock(folder: &Path, depth: &[&str]) {
    let _ = Command::new(CHFLAGS)
        .args(depth)
        .arg("nouchg")
        .arg(folder)
        .status();
    let _ = Command::new(CHMOD)
        .args(depth)
        .arg("u+rwx")
        .arg(folder)
        .status();
}

/// Why leftovers in `path` stay, and how to clear them by hand.
fn stuck(path: &Path, error: &io::Error) -> String {
    let path = path.display();
    format!(
        "test leftovers in {path} cannot be removed: {error}. Clear them by hand: \
         for each volume `mount | grep cuvee-tests` lists, run `umount -f <mount>` \
         and `diskutil eject <device>`, then run `chflags -R nouchg {path}`, \
         `chmod -R u+rwx {path}` and `rm -rf {path}`."
    )
}

#[cfg(test)]
mod tests;

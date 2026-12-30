//! Every write the engine makes to a file or folder, and the one place
//! that keeps them inside a sample disk.
//!
//! Production code writes only through this module: [`fs`] stands in for
//! `std::fs`, with each function that changes the disk checked first. Every
//! program that changes it is set up here whole, one function per use
//! (`codesign_sign`, `ditto_copy`, `hdiutil_attach`, …), and handed out as
//! a [`Program`] that takes no further argument; the `command_*` functions
//! give the few that list or end processes or only read, each known by its
//! path. Once [`confine_to`] has named a sample disk, each of them refuses
//! a path that resolves outside it, with an error the engine reports.
//! Until then they are `std::fs` and `Command` as they are. `scan::tests`
//! fails on any write in production code that goes around them.

use std::ffi::OsStr;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

use crate::error::{Result, io_at};
use crate::runner::Arch;

/// Suffix of the temporary file a write goes through before it is renamed
/// over the target, so a crash leaves either the old or the new file.
const TEMP_SUFFIX: &str = ".cuvee-tmp";
/// How many links a path checked for a write may lead through: macOS's
/// own limit, MAXSYMLINKS in <sys/param.h>, past which it gives up too.
const MAX_LINKS: usize = 32;

/// The sample disk every write of this process stays in, once named.
static CONFINED_TO: OnceLock<PathBuf> = OnceLock::new();

/// Keeps every write of this process inside `root`, a sample disk's
/// canonical folder. Set once and never undone; a later call naming
/// another folder is refused with the one already set.
pub(crate) fn confine_to(root: &Path) -> std::result::Result<(), PathBuf> {
    let set = CONFINED_TO.get_or_init(|| root.to_path_buf());
    if set == root {
        Ok(())
    } else {
        Err(set.clone())
    }
}

/// The sample disk writes are kept in, if one is named.
pub(crate) fn confined_to() -> Option<&'static Path> {
    CONFINED_TO.get().map(PathBuf::as_path)
}

/// Whether `path` may be written: always, unless writes are kept in a
/// sample disk and `path` resolves outside it.
pub(crate) fn may_write(path: &Path) -> io::Result<()> {
    let Some(root) = confined_to() else {
        return Ok(());
    };
    if resolved(path).is_some_and(|path| path.starts_with(root)) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "{} is outside the sample disk {}, so Cuvee leaves it alone",
                path.display(),
                root.display()
            ),
        ))
    }
}

/// `path` as a write to it lands: its deepest existing folder resolved
/// through any link, then the names below it, a link among them that
/// leads nowhere yet followed to where it leads. None when a name below
/// is `..` or `.`, which no check can place, or when links lead to links
/// more than [`MAX_LINKS`] times, as a loop does.
fn resolved(path: &Path) -> Option<PathBuf> {
    resolved_within(path, MAX_LINKS)
}

fn resolved_within(path: &Path, links_left: usize) -> Option<PathBuf> {
    let mut existing = path;
    let mut below: Vec<&OsStr> = Vec::new();
    loop {
        if let Ok(mut resolved) = existing.canonicalize() {
            resolved.extend(below.iter().rev());
            return Some(resolved);
        }
        if let Ok(meta) = std::fs::symlink_metadata(existing) {
            // It is there, yet does not resolve: a link that leads nowhere
            // yet, which a write would follow.
            if !meta.is_symlink() {
                return None;
            }
            let target = existing.parent()?.join(std::fs::read_link(existing).ok()?);
            let mut resolved = resolved_within(&target, links_left.checked_sub(1)?)?;
            resolved.extend(below.iter().rev());
            return Some(resolved);
        }
        below.push(existing.file_name()?);
        existing = existing.parent()?;
    }
}

/// Options that open a file for writing without following a link at its
/// last name, once writes are kept in a sample disk: a link put there
/// after [`may_write`] looked then fails to open instead of leading out.
/// On the Mac they open as `std::fs` does.
fn opening_for_write() -> std::fs::OpenOptions {
    let mut options = std::fs::OpenOptions::new();
    if confined_to().is_some() {
        options.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits().cast_signed());
    }
    options
}

/// Apple's code signing tool, which ships with macOS.
pub(crate) const CODESIGN: &str = "/usr/bin/codesign";
/// The `codesign` requirement a framework signed by Apple itself meets.
const APPLE_REQUIREMENT: &str = "-R=anchor apple";
/// macOS's copier, which keeps symbolic links, modes and extended
/// attributes, so a framework's signature still verifies after a copy. It
/// unpacks zip files too.
pub(crate) const DITTO: &str = "/usr/bin/ditto";
/// The Perl CrossOver's launcher `bin/wine` names on its first line.
pub(crate) const PERL: &str = "/usr/bin/perl";
/// macOS's tool that runs a program as one of the kinds of code it holds.
pub(crate) const ARCH: &str = "/usr/bin/arch";
/// The name of the app's program that looks for the shader limit.
pub(crate) const METAL_CHECK: &str = "cuvee-metal-check";
/// macOS's bsdtar, which refuses `..` and absolute names unless told
/// otherwise.
pub(crate) const TAR: &str = "/usr/bin/tar";
/// macOS's disk image tool. It needs no privileges to attach an image for
/// the user. Apple points to `diskutil image` instead, but Cuvee still
/// attaches with it: `diskutil image attach` mounts an image whose
/// checksums fail, and cancels one carrying a licence, as Apple's GPTK
/// image does, when no one answers it.
pub(crate) const HDIUTIL: &str = "/usr/bin/hdiutil";
/// macOS's disk tool, which ejects an attached image.
pub(crate) const DISKUTIL: &str = "/usr/sbin/diskutil";
/// How diskutil names a whole disk: this and a number.
const WHOLE_DISK: &str = "disk";

/// A program set up with every argument it takes, ready to run. It offers
/// nothing but [`Program::output`], so no caller adds an argument, a path
/// among them, that fsx has not checked.
#[derive(Debug)]
pub(crate) struct Program(Command);

impl Program {
    /// Runs the program and collects what it printed.
    pub(crate) fn output(mut self) -> io::Result<Output> {
        self.0.output()
    }
}

/// `path`, if it is whole: one that starts at the root, so no name in it
/// can be read as an option by the program it is handed to.
fn whole(path: &Path) -> io::Result<&Path> {
    if path.is_absolute() {
        Ok(path)
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a full path", path.display()),
        ))
    }
}

/// `codesign` signing `path` ad hoc in place, under `identifier` when
/// given: refused when [`may_write`] refuses `path`.
pub(crate) fn codesign_sign(path: &Path, identifier: Option<&str>) -> io::Result<Program> {
    may_write(whole(path)?)?;
    let mut command = Command::new(CODESIGN);
    command.args(["--force", "--sign", "-"]);
    if let Some(identifier) = identifier {
        command.arg("--identifier").arg(identifier);
    }
    command.arg(path);
    Ok(Program(command))
}

/// `codesign` checking the signature of `path`, which it only reads.
pub(crate) fn codesign_verify(path: &Path) -> io::Result<Program> {
    let mut command = Command::new(CODESIGN);
    command.arg("--verify").arg(whole(path)?);
    Ok(Program(command))
}

/// `codesign` checking strictly that `path` is signed by Apple itself; it
/// only reads.
pub(crate) fn codesign_verify_apple(path: &Path) -> io::Result<Program> {
    let mut command = Command::new(CODESIGN);
    command
        .args(["--verify", "--strict", APPLE_REQUIREMENT])
        .arg(whole(path)?);
    Ok(Program(command))
}

/// `codesign` checking that the program of the app at `path` is as it was
/// signed and meets `requirement`, the app's other files left aside; it only
/// reads.
pub(crate) fn codesign_verify_program(path: &Path, requirement: &str) -> io::Result<Program> {
    let mut command = Command::new(CODESIGN);
    command
        .args(["--verify", "--ignore-resources"])
        .arg(format!("-R={requirement}"))
        .arg(whole(path)?);
    Ok(Program(command))
}

/// `perl -c` compiling the script at `path` without running it, to check
/// a changed copy before it replaces the original. It writes nothing,
/// though compiling runs the script's `BEGIN` blocks and loads the modules
/// it `use`s, as starting it would.
pub(crate) fn perl_check(path: &Path) -> io::Result<Program> {
    let mut command = Command::new(PERL);
    command.arg("-c").arg(whole(path)?);
    Ok(Program(command))
}

/// Cuvee's own `cuvee-metal-check` at `program`, run as `arch`'s code: it
/// looks for the shader limit in the Metal of its own process and changes
/// nothing. Refused for any other program.
pub(crate) fn metal_check(program: &Path, arch: Arch) -> io::Result<Program> {
    if whole(program)?.file_name() != Some(OsStr::new(METAL_CHECK)) {
        return Err(not_one(program, METAL_CHECK));
    }
    let mut command = Command::new(ARCH);
    command
        .arg(match arch {
            Arch::Intel => "-x86_64",
            Arch::Arm => "-arm64",
        })
        .arg(program);
    Ok(Program(command))
}

/// `ditto` copying the folder `from` to `to`: refused when [`may_write`]
/// refuses `to`.
pub(crate) fn ditto_copy(from: &Path, to: &Path) -> io::Result<Program> {
    may_write(whole(to)?)?;
    let mut command = Command::new(DITTO);
    command.arg(whole(from)?).arg(to);
    Ok(Program(command))
}

/// `ditto` unpacking the zip file `archive` into the folder `into`:
/// refused when [`may_write`] refuses `into`.
pub(crate) fn ditto_unzip(archive: &Path, into: &Path) -> io::Result<Program> {
    may_write(whole(into)?)?;
    let mut command = Command::new(DITTO);
    command.args(["-x", "-k"]).arg(whole(archive)?).arg(into);
    Ok(Program(command))
}

/// `tar` unpacking the gzipped `archive` into the folder `into`: refused
/// when [`may_write`] refuses `into`.
pub(crate) fn tar_extract(archive: &Path, into: &Path) -> io::Result<Program> {
    may_write(whole(into)?)?;
    let mut command = Command::new(TAR);
    command
        .args(["-x", "-z", "-f"])
        .arg(whole(archive)?)
        .arg("-C")
        .arg(into);
    Ok(Program(command))
}

/// `hdiutil` attaching `image` read-only at a new folder under
/// `mount_root`, hidden from the Finder and not opened, answering in a
/// property list: refused when [`may_write`] refuses `mount_root`.
pub(crate) fn hdiutil_attach(image: &Path, mount_root: &Path) -> io::Result<Program> {
    may_write(whole(mount_root)?)?;
    let mut command = Command::new(HDIUTIL);
    command
        .arg("attach")
        .arg(whole(image)?)
        .args(["-readonly", "-nobrowse", "-noautoopen", "-mountrandom"])
        .arg(mount_root)
        .arg("-plist");
    Ok(Program(command))
}

/// `diskutil` answering, in a property list, what it knows of the volume
/// mounted at `mount`.
pub(crate) fn diskutil_info(mount: &Path) -> io::Result<Program> {
    let mut command = Command::new(DISKUTIL);
    command.args(["info", "-plist"]).arg(whole(mount)?);
    Ok(Program(command))
}

/// `diskutil` ejecting `disk`, the whole disk of the image mounted at
/// `mount`, which it refuses while a file in it is open: refused when
/// [`may_write`] refuses `mount`.
pub(crate) fn diskutil_eject(mount: &Path, disk: &str) -> io::Result<Program> {
    may_write(whole(mount)?)?;
    let mut command = Command::new(DISKUTIL);
    command.arg("eject").arg(whole_disk(disk)?);
    Ok(Program(command))
}

/// `diskutil` unmounting every volume of `disk`, the whole disk of the
/// image mounted at `mount`, even while a file in one is open: refused
/// when [`may_write`] refuses `mount`.
pub(crate) fn diskutil_unmount_forced(mount: &Path, disk: &str) -> io::Result<Program> {
    may_write(whole(mount)?)?;
    let mut command = Command::new(DISKUTIL);
    command
        .args(["unmountDisk", "force"])
        .arg(whole_disk(disk)?);
    Ok(Program(command))
}

/// Whether `name` names a whole disk as diskutil does: `disk` and a
/// number, which cannot be read as an option or a path.
pub(crate) fn is_whole_disk(name: &str) -> bool {
    name.strip_prefix(WHOLE_DISK)
        .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

/// `name`, if [`is_whole_disk`].
fn whole_disk(name: &str) -> io::Result<&str> {
    if is_whole_disk(name) {
        Ok(name)
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{name} is not a whole disk"),
        ))
    }
}

/// Process lister that ships with macOS; `comm` is the executable's path.
pub(crate) const PS: &str = "/bin/ps";
/// Lister of open files that ships with macOS.
pub(crate) const LSOF: &str = "/usr/sbin/lsof";
/// Signal sender that ships with macOS. Force Quit sends `-KILL`, which a
/// leftover Wine process cannot ignore as the two seen ignored `-TERM`.
pub(crate) const KILL: &str = "/bin/kill";
/// macOS's settings tool, only ever asked to read.
pub(crate) const DEFAULTS: &str = "/usr/bin/defaults";
/// macOS's reader of system settings, asked for the user's cache folder.
pub(crate) const GETCONF: &str = "/usr/bin/getconf";
/// The language the listers run in: one they write every letter of a path
/// in. In the plain one an app opened from the Finder has, `ü` comes out
/// as an escape, and the path names no file.
const LISTING_LANGUAGE: (&str, &str) = ("LC_ALL", "en_US.UTF-8");
/// The only programs that list processes or the files they have open.
const LISTING: &[&str] = &[PS, LSOF];
/// The only programs started to read, which change no file.
const READING: &[&str] = &[DEFAULTS, GETCONF];

/// `program`, which only reads: refused unless it is one of [`READING`],
/// or in a test build a stand-in among the test folders, wherever its
/// path or a link leads.
pub(crate) fn command_reading(program: &Path) -> io::Result<Command> {
    let known = READING.iter().any(|known| Path::new(known) == program);
    #[cfg(any(test, feature = "test-support"))]
    let known = known || crate::testing::holds(program);
    if known {
        Ok(Command::new(program))
    } else {
        Err(not_one(program, "a program that only reads"))
    }
}

/// The refusal to start `program`, which is not `what` it is asked as.
fn not_one(program: impl AsRef<Path>, what: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("{} is not {what}", program.as_ref().display()),
    )
}

/// `program`, which ends other processes: refused whenever writes are kept
/// in a sample disk, where no process is the sample's to end.
pub(crate) fn command_ending_processes(program: &str) -> io::Result<Command> {
    if program != KILL {
        return Err(not_one(program, "the program that ends processes"));
    }
    of_the_mac(program, "ended")
}

/// `program`, which lists the Mac's processes or the files they have open:
/// refused whenever writes are kept in a sample disk, whose processes are
/// made up.
pub(crate) fn command_listing_processes(program: &str) -> io::Result<Command> {
    if !LISTING.contains(&program) {
        return Err(not_one(program, "a program that only lists processes"));
    }
    let mut command = of_the_mac(program, "listed")?;
    let (name, value) = LISTING_LANGUAGE;
    command.env(name, value);
    Ok(command)
}

/// How many programs that list or end the Mac's processes this process
/// has started, for tests to see that none was.
#[cfg(test)]
pub(crate) static PROCESS_PROGRAMS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// `program`, which acts on the Mac's processes as `done` says, unless
/// writes are kept in a sample disk.
fn of_the_mac(program: &str, done: &str) -> io::Result<Command> {
    match confined_to() {
        None => {
            #[cfg(test)]
            PROCESS_PROGRAMS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(Command::new(program))
        }
        Some(root) => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "no process of this Mac is {done} while Cuvee runs on the sample disk {}",
                root.display()
            ),
        )),
    }
}

/// `std::fs`, with every function that changes the disk checked by
/// [`may_write`] first. Reading is as `std::fs` reads.
pub(crate) mod fs {
    use std::io;
    use std::path::Path;

    pub(crate) use std::fs::{
        DirEntry, File, Permissions, metadata, read, read_dir, read_link, read_to_string,
        symlink_metadata,
    };

    use super::{may_write, opening_for_write};

    pub(crate) fn write(path: impl AsRef<Path>, data: impl AsRef<[u8]>) -> io::Result<()> {
        use std::io::Write;
        create(path)?.write_all(data.as_ref())
    }

    /// A new file at `path`, as `File::create` makes it.
    pub(crate) fn create(path: impl AsRef<Path>) -> io::Result<File> {
        open_with(path, |o| o.write(true).create(true).truncate(true))
    }

    /// `path` opened with the options `set` gives, which may write to it.
    pub(crate) fn open_with(
        path: impl AsRef<Path>,
        set: impl FnOnce(&mut std::fs::OpenOptions) -> &mut std::fs::OpenOptions,
    ) -> io::Result<File> {
        may_write(path.as_ref())?;
        set(&mut opening_for_write()).open(path)
    }

    pub(crate) fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
        may_write(from.as_ref())?;
        may_write(to.as_ref())?;
        std::fs::rename(from, to)
    }

    /// Copies `from` to `to` with its permissions, as `std::fs::copy`
    /// does; on a sample disk without following a link at `to`.
    pub(crate) fn copy(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<u64> {
        may_write(to.as_ref())?;
        if super::confined_to().is_none() {
            return std::fs::copy(from, to);
        }
        let mut source = File::open(from)?;
        let permissions = source.metadata()?.permissions();
        let mut copy = create(to)?;
        let copied = io::copy(&mut source, &mut copy)?;
        copy.set_permissions(permissions)?;
        Ok(copied)
    }

    pub(crate) fn hard_link(original: impl AsRef<Path>, link: impl AsRef<Path>) -> io::Result<()> {
        may_write(link.as_ref())?;
        std::fs::hard_link(original, link)
    }

    pub(crate) fn create_dir(path: impl AsRef<Path>) -> io::Result<()> {
        may_write(path.as_ref())?;
        std::fs::create_dir(path)
    }

    pub(crate) fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
        may_write(path.as_ref())?;
        std::fs::create_dir_all(path)
    }

    /// A folder at `path`, made as the options `set` gives say.
    pub(crate) fn create_dir_with(
        path: impl AsRef<Path>,
        set: impl FnOnce(&mut std::fs::DirBuilder) -> &mut std::fs::DirBuilder,
    ) -> io::Result<()> {
        may_write(path.as_ref())?;
        set(&mut std::fs::DirBuilder::new()).create(path)
    }

    pub(crate) fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
        may_write(path.as_ref())?;
        std::fs::remove_file(path)
    }

    pub(crate) fn remove_dir(path: impl AsRef<Path>) -> io::Result<()> {
        may_write(path.as_ref())?;
        std::fs::remove_dir(path)
    }

    pub(crate) fn remove_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
        may_write(path.as_ref())?;
        std::fs::remove_dir_all(path)
    }

    pub(crate) fn set_permissions(
        path: impl AsRef<Path>,
        permissions: Permissions,
    ) -> io::Result<()> {
        may_write(path.as_ref())?;
        std::fs::set_permissions(path, permissions)
    }

    /// Sets when the file at `path` was last changed to `time`.
    pub(crate) fn set_modified(
        path: impl AsRef<Path>,
        time: std::time::SystemTime,
    ) -> io::Result<()> {
        open_with(path, |o| o.write(true))?.set_modified(time)
    }
}

pub(crate) fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(io_at(path))
}

/// Replaces `path` with `data` in one rename. The new file takes the
/// permissions of the file it replaces, or `permissions` for a new file.
pub(crate) fn write_atomically(
    path: &Path,
    data: &[u8],
    permissions: Option<fs::Permissions>,
) -> Result<()> {
    let tmp = temp_path(path);
    let permissions = match fs::metadata(path) {
        Ok(meta) => Some(meta.permissions()),
        Err(_) => permissions,
    };
    let written = write_new(&tmp, data, permissions).and_then(|()| rename(&tmp, path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

/// Writes `data` to `path`, flushed to disk, replacing any file there.
pub(crate) fn write_new(
    path: &Path,
    data: &[u8],
    permissions: Option<fs::Permissions>,
) -> Result<()> {
    let mut file = fs::create(path).map_err(io_at(path))?;
    file.write_all(data).map_err(io_at(path))?;
    file.sync_all().map_err(io_at(path))?;
    if let Some(permissions) = permissions {
        fs::set_permissions(path, permissions).map_err(io_at(path))?;
    }
    Ok(())
}

pub(crate) fn rename(from: &Path, to: &Path) -> Result<()> {
    fs::rename(from, to).map_err(io_at(to))
}

/// Copies `from` to `to` through [`write_atomically`], creating the folders
/// on the way and keeping the source's permissions.
pub(crate) fn copy_atomically(from: &Path, to: &Path) -> Result<()> {
    let data = read(from)?;
    let permissions = fs::metadata(from).map_err(io_at(from))?.permissions();
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir).map_err(io_at(dir))?;
    }
    write_atomically(to, &data, Some(permissions))
}

/// Writes a note the engine keeps (a record or a marker) to `path` in one
/// rename, making its folder first.
pub(crate) fn write_note(path: &Path, data: &[u8]) -> std::result::Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)
            .map_err(|e| format!("{} could not be created: {e}", dir.display()))?;
    }
    write_atomically(path, data, None).map_err(|e| e.to_string())
}

/// Removes the file at `path`; one that is already gone is not an error.
pub(crate) fn remove_if_present(path: &Path) -> std::result::Result<(), String> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{} could not be removed: {e}", path.display()))
        }
        _ => Ok(()),
    }
}

/// The temporary name a file is written under before it replaces `path`.
pub(crate) fn temp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(TEMP_SUFFIX);
    path.with_file_name(name)
}

#[cfg(test)]
mod scan;
#[cfg(test)]
mod tests;

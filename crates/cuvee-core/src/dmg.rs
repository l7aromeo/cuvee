//! A disk image attached read-only with macOS's own `hdiutil`, under a
//! folder of Cuvee's: checksums verified, hidden from the Finder, never
//! opened, and ejected with `diskutil`. The attached image is a guard that
//! detaches it when dropped, so every way out of an install leaves nothing
//! mounted; [`sweep`] detaches what a crash left behind.

use crate::fsx::fs;
use std::io::Cursor;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Output};

/// hdiutil warns on every attach that `diskutil image` is to replace it;
/// that line says nothing about the call and is left out of messages. Why
/// Cuvee attaches with hdiutil all the same is at [`crate::fsx::HDIUTIL`].
const DEPRECATION_NOTE: &str = "is deprecated";
/// Keys of `hdiutil -plist` answers.
const SYSTEM_ENTITIES: &str = "system-entities";
const MOUNT_POINT: &str = "mount-point";
const DEV_ENTRY: &str = "dev-entry";
/// Where hdiutil's answers put a disk's device; diskutil names the disk by
/// what follows.
const DEVICES: &str = "/dev/";
/// Keys of `diskutil info -plist` answers: the volume's mount point, the
/// kind of disk it is on, that disk, and why diskutil found none.
const INFO_MOUNT_POINT: &str = "MountPoint";
const BUS_PROTOCOL: &str = "BusProtocol";
const PARENT_WHOLE_DISK: &str = "ParentWholeDisk";
const ERROR_MESSAGE: &str = "ErrorMessage";
/// The bus diskutil reports for an attached disk image, the only kind of
/// disk [`detach`] ejects.
const DISK_IMAGE_BUS: &str = "Disk Image";

/// Why an image could not be attached, read or detached.
#[derive(Debug, thiserror::Error)]
pub enum DmgError {
    #[error("{} could not be attached: {why}", .image.display())]
    Attach { image: PathBuf, why: String },
    #[error("hdiutil's answer could not be read: {0}")]
    Unreadable(String),
    #[error("{} could not be detached: {why}", .mount.display())]
    Detach { mount: PathBuf, why: String },
    #[error("could not read or write {}: {source}", .path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// An image attached read-only; detached when dropped.
#[derive(Debug)]
pub(crate) struct Attached {
    mount_point: PathBuf,
    attached: bool,
}

impl Attached {
    /// Attaches `image` at a new folder under `mount_root`. A damaged image
    /// fails its checksum and is refused; one with no volume, or more than
    /// one, is detached again and refused. hdiutil refuses an image already
    /// attached elsewhere, opened in the Finder say, as busy, and leaves
    /// that mount alone.
    pub(crate) fn attach(image: &Path, mount_root: &Path) -> Result<Attached, DmgError> {
        fs::create_dir_all(mount_root).map_err(|source| DmgError::Io {
            path: mount_root.to_path_buf(),
            source,
        })?;
        let output = run(
            crate::fsx::hdiutil_attach(image, mount_root),
            crate::fsx::HDIUTIL,
        )
        .map_err(|why| DmgError::Attach {
            image: image.to_path_buf(),
            why,
        })?;
        let (mounts, disks) = attached_image(&output.stdout)?;
        match mounts.as_slice() {
            [one] => Ok(Attached {
                mount_point: one.clone(),
                attached: true,
            }),
            _ => {
                // Detaching its disks detaches the image whether or not a
                // volume of it was mounted.
                for disk in &disks {
                    let _ = eject(mount_root, disk);
                }
                Err(DmgError::Attach {
                    image: image.to_path_buf(),
                    why: format!("it holds {} volumes, not one", mounts.len()),
                })
            }
        }
    }

    pub(crate) fn mount_point(&self) -> &Path {
        &self.mount_point
    }

    /// Whether the image is still mounted where it was attached, told by
    /// its folder's device differing from its parent's as in [`sweep`].
    /// macOS or another app may eject it at any time.
    pub(crate) fn is_mounted(&self) -> bool {
        let device = |path: &Path| fs::metadata(path).map(|m| m.dev()).ok();
        let own = device(&self.mount_point);
        own.is_some() && own != self.mount_point.parent().and_then(device)
    }

    /// Detaches the image, reporting a failure the drop would only try.
    pub(crate) fn detach(mut self) -> Result<(), DmgError> {
        self.attached = false;
        detach(&self.mount_point)
    }
}

impl Drop for Attached {
    fn drop(&mut self) {
        if self.attached {
            // No one to report to here; `sweep` detaches it on the next run.
            let _ = detach(&self.mount_point);
        }
    }
}

/// Detaches every image mounted in a folder of `mount_root`, where
/// [`Attached::attach`] mounts them, and removes the empty folders left
/// there, returning the mounts detached. Run before an install, it clears
/// what a crash left.
///
/// A mount is told by its device, which differs from the root's, rather
/// than by `hdiutil info`: that list leaves out images still attached
/// while another image is being attached or detached, anywhere on the Mac.
pub(crate) fn sweep(mount_root: &Path) -> Result<Vec<PathBuf>, DmgError> {
    let io = |source: std::io::Error| DmgError::Io {
        path: mount_root.to_path_buf(),
        source,
    };
    // hdiutil names mounts by their real path, so the folders are listed
    // under it too.
    let root = match mount_root.canonicalize() {
        Ok(root) => root,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(io(source)),
    };
    let entries = fs::read_dir(&root).map_err(io)?;
    let device = fs::metadata(&root).map_err(io)?.dev();
    let mut detached = Vec::new();
    for entry in entries.flatten() {
        let folder = entry.path();
        if fs::metadata(&folder).is_ok_and(|m| m.is_dir() && m.dev() != device) {
            detach(&folder)?;
            detached.push(folder.clone());
        }
        // Only empty folders go: a folder still holding something is not
        // a stale mount point.
        let _ = fs::remove_dir(&folder);
    }
    Ok(detached)
}

/// Ejects the image mounted at `mount`, forcing it when a plain eject
/// fails (a file still open in it). Only a disk image's volume mounted
/// exactly there is ejected, so no path can lead to another disk.
pub(crate) fn detach(mount: &Path) -> Result<(), DmgError> {
    let failed = |why: String| DmgError::Detach {
        mount: mount.to_path_buf(),
        why,
    };
    // diskutil answers a volume it does not find with exit status 1 and
    // the reason in the property list it prints all the same.
    let answer = crate::fsx::diskutil_info(mount)
        .and_then(crate::fsx::Program::output)
        .map_err(|e| failed(format!("{} could not be run: {e}", crate::fsx::DISKUTIL)))?;
    let disk = image_disk(&answer.stdout, mount).map_err(failed)?;
    eject(mount, &disk).map_err(failed)
}

/// Ejects `disk`, the whole disk of an image whose volume is at `mount`,
/// unmounting it by force first when a plain eject is refused.
fn eject(mount: &Path, disk: &str) -> Result<(), String> {
    if run(
        crate::fsx::diskutil_eject(mount, disk),
        crate::fsx::DISKUTIL,
    )
    .is_ok()
    {
        return Ok(());
    }
    run(
        crate::fsx::diskutil_unmount_forced(mount, disk),
        crate::fsx::DISKUTIL,
    )?;
    run(
        crate::fsx::diskutil_eject(mount, disk),
        crate::fsx::DISKUTIL,
    )
    .map(|_| ())
}

/// The whole disk of the disk image whose volume is mounted at `mount`, in
/// `diskutil info -plist`'s answer `plist`: refused when diskutil found no
/// volume there, or one that is not a disk image's.
fn image_disk(plist: &[u8], mount: &Path) -> Result<String, String> {
    let value = plist::Value::from_reader(Cursor::new(plist))
        .map_err(|e| format!("diskutil's answer could not be read: {e}"))?;
    let info = value.as_dictionary();
    let text = |key: &str| {
        info.and_then(|i| i.get(key))
            .and_then(plist::Value::as_string)
    };
    if let Some(why) = text(ERROR_MESSAGE) {
        return Err(why.to_owned());
    }
    if text(INFO_MOUNT_POINT).map(Path::new) != Some(mount) {
        return Err(format!("no volume is mounted at {}", mount.display()));
    }
    if text(BUS_PROTOCOL) != Some(DISK_IMAGE_BUS) {
        return Err(format!("{} is not a disk image's volume", mount.display()));
    }
    text(PARENT_WHOLE_DISK)
        .map(str::to_owned)
        .ok_or_else(|| format!("diskutil names no disk for {}", mount.display()))
}

/// Runs `tool` as fsx set it up; a failure is its message, without
/// hdiutil's deprecation note.
fn run(program: std::io::Result<crate::fsx::Program>, tool: &str) -> Result<Output, String> {
    let output = program
        .map_err(|e| e.to_string())?
        .output()
        .map_err(|e| format!("{tool} could not be run: {e}"))?;
    if output.status.success() {
        Ok(output)
    } else {
        Err(failure(tool, &output.stderr, output.status))
    }
}

/// What a failed call of `tool` says: its stderr without blank lines and
/// hdiutil's deprecation note, or its exit status when nothing else is
/// left.
fn failure(tool: &str, stderr: &[u8], status: ExitStatus) -> String {
    let message: Vec<&str> = std::str::from_utf8(stderr)
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.contains(DEPRECATION_NOTE))
        .collect();
    if message.is_empty() {
        let name = Path::new(tool).file_name().unwrap_or_default().display();
        format!("{name} failed ({status})")
    } else {
        message.join(" ")
    }
}

/// The mount points and the whole disks, as diskutil names them, in an
/// `attach -plist` answer. A whole disk's device is `/dev/disk` and a
/// number; a partition's adds `s` and another number.
fn attached_image(plist: &[u8]) -> Result<(Vec<PathBuf>, Vec<String>), DmgError> {
    let value = plist::Value::from_reader(Cursor::new(plist))
        .map_err(|e| DmgError::Unreadable(e.to_string()))?;
    let dictionary = value.as_dictionary();
    let disks = entities(dictionary)
        .iter()
        .filter_map(|entity| entity.as_dictionary()?.get(DEV_ENTRY)?.as_string())
        .filter_map(|device| device.strip_prefix(DEVICES))
        .filter(|disk| crate::fsx::is_whole_disk(disk))
        .map(str::to_owned)
        .collect();
    Ok((entity_mounts(dictionary), disks))
}

fn entities(dictionary: Option<&plist::Dictionary>) -> &[plist::Value] {
    dictionary
        .and_then(|d| d.get(SYSTEM_ENTITIES))
        .and_then(plist::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// The mount points of the system entities in an image's dictionary.
fn entity_mounts(dictionary: Option<&plist::Dictionary>) -> Vec<PathBuf> {
    entities(dictionary)
        .iter()
        .filter_map(|entity| {
            entity
                .as_dictionary()?
                .get(MOUNT_POINT)?
                .as_string()
                .map(PathBuf::from)
        })
        .collect()
}

/// Synthetic disk images for tests: HFS+ like Apple's GPTK image, compressed
/// with checksums as Apple serves it.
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
    use std::path::{Path, PathBuf};
    use std::process::Command;

    /// The file [`compressed_image`] holds, and its length: several of the
    /// megabyte chunks a compressed image is cut into, so that most of
    /// them hold nothing but this file. Damage there reaches no file
    /// system structure, so only the image's checksums can catch it.
    pub(crate) const DATA_FILE: &str = "data.bin";
    const DATA_LEN: usize = 4 << 20;
    /// The name `diskutil image create` takes for the compressed format
    /// Apple serves its images in.
    const COMPRESSED_FORMAT: &str = "UDZO";

    /// Runs `command`, panicking with what it printed when it fails, so a
    /// test or a sample disk that cannot be built says why.
    pub(crate) fn run(mut command: Command) {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?} failed ({}): {} {}{}",
            output.status,
            String::from_utf8_lossy(&output.stdout).trim(),
            String::from_utf8_lossy(&output.stderr).trim(),
            paths_when_failed(&command)
        );
    }

    /// Which of the absolute paths among `command`'s arguments are gone,
    /// each from its highest missing folder on, or that none is: hdiutil
    /// fails with "No such file or directory" and names no path. Read
    /// right after the failure, so a folder another process removed shows
    /// as gone, and one the tool merely could not reach does not. Empty
    /// when the command names no path.
    fn paths_when_failed(command: &Command) -> String {
        let paths: Vec<&Path> = command
            .get_args()
            .map(Path::new)
            .filter(|path| path.is_absolute())
            .collect();
        if paths.is_empty() {
            return String::new();
        }
        let gone: Vec<String> = paths
            .iter()
            .filter_map(|path| {
                // A link counts as there even when what it leads to is not.
                let missing = |path: &&Path| std::fs::symlink_metadata(path).is_err();
                let highest = path.ancestors().take_while(missing).last()?;
                Some(format!("{}, from {} on", path.display(), highest.display()))
            })
            .collect();
        if gone.is_empty() {
            "\nEvery path it was given was there when it failed.".to_owned()
        } else {
            format!("\nGone when it failed: {}.", gone.join("; "))
        }
    }

    /// An HFS+ image of the folder `build` fills, in `dir`. Apple's GPTK
    /// image is HFS+, and diskutil makes no HFS+ image, so hdiutil does.
    /// `makehybrid` writes it directly, in a fraction of the seconds
    /// `create -srcfolder` spends mounting a scratch image; mutation
    /// testing runs every test once per mutant.
    pub(crate) fn make_image(dir: &Path, name: &str, build: impl FnOnce(&Path)) -> PathBuf {
        let source = dir.join(format!("{name}-source"));
        crate::fsx::fs::create_dir_all(&source).unwrap();
        build(&source);
        let image = dir.join(format!("{name}.dmg"));
        let mut command = Command::new(crate::fsx::HDIUTIL);
        command
            .args(["makehybrid", "-hfs", "-hfs-volume-name", name, "-o"])
            .arg(&image)
            .arg(&source);
        run(command);
        image
    }

    /// A compressed image with checksums, the kind Apple serves, in `dir`,
    /// holding [`DATA_FILE`]: [`DATA_LEN`] bytes that do not compress, in
    /// `dir/Compressed-source` too. Converting takes seconds, so only the
    /// checksum test makes one.
    pub(crate) fn compressed_image(dir: &Path) -> PathBuf {
        compressed(dir, "Compressed", |source| {
            let mut state = 0x2545_f491_4f6c_dd1d_u64;
            let data: Vec<u8> = (0..DATA_LEN)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    state.to_le_bytes()[0]
                })
                .collect();
            crate::fsx::fs::write(source.join(DATA_FILE), data).unwrap();
        })
    }

    /// A compressed image with checksums of the folder `build` fills, in
    /// `dir`.
    pub(crate) fn compressed(dir: &Path, name: &str, build: impl FnOnce(&Path)) -> PathBuf {
        let plain = make_image(dir, name, build);
        let image = dir.join(format!("{name}-udzo.dmg"));
        compress(&plain, &image);
        image
    }

    /// Writes `plain` to `image` compressed, with checksums.
    pub(crate) fn compress(plain: &Path, image: &Path) {
        let mut command = Command::new(crate::fsx::DISKUTIL);
        command
            .args(["image", "create", "from", "--format", COMPRESSED_FORMAT])
            .arg(plain)
            .arg(image);
        run(command);
    }

    /// Attaches `image` at `mount` without checking its checksums, as
    /// `diskutil image attach` does, for tests that show what only the
    /// checksums catch. The folder `mount` is made first: diskutil makes a
    /// missing one on macOS 27 but refuses it on macOS 15 ("Mount point …
    /// doesn't exist"), and uses an existing empty one on both.
    pub(crate) fn attach_unchecked(image: &Path, mount: &Path) {
        crate::fsx::fs::create_dir_all(mount).unwrap();
        let mut command = Command::new(crate::fsx::DISKUTIL);
        command
            .args([
                "image",
                "attach",
                "--readOnly",
                "--nobrowse",
                "--mountPoint",
            ])
            .arg(mount)
            .arg(image);
        run(command);
    }

    /// Ejects the image mounted at `mount`.
    pub(crate) fn eject(mount: &Path) {
        let mut command = Command::new(crate::fsx::DISKUTIL);
        command.arg("eject").arg(mount);
        run(command);
    }

    /// macOS's tool that prints the kernel's mount table.
    const MOUNT: &str = "/sbin/mount";

    /// A volume in the kernel's mount table.
    #[derive(Debug, PartialEq, Eq)]
    pub(crate) struct Volume {
        /// Its device node, such as `/dev/disk4s2`.
        pub(crate) device: PathBuf,
        /// Where it is mounted.
        pub(crate) mount: PathBuf,
        /// How, as `mount` lists it: `hfs, local, read-only, nobrowse`.
        pub(crate) options: String,
    }

    /// The volumes mounted under `dir` in the kernel's mount table, as
    /// `mount` prints it: one line per volume, `<device> on <path>
    /// (<options>)`. hdiutil's own list can leave out an attached image
    /// while another is being attached or detached.
    pub(crate) fn volumes_under(dir: &Path) -> Vec<Volume> {
        let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        let output = Command::new(MOUNT).output().unwrap();
        assert!(output.status.success(), "mount failed");
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .filter_map(|line| {
                let (device, rest) = line.split_once(" on ")?;
                let (path, options) = rest.rsplit_once(" (")?;
                Some(Volume {
                    device: PathBuf::from(device),
                    mount: PathBuf::from(path),
                    options: options.trim_end_matches(')').to_owned(),
                })
            })
            .filter(|volume| volume.mount.starts_with(&dir))
            .collect()
    }

    /// The mount points under `dir`, as [`volumes_under`] reads them.
    pub(crate) fn mounts_under(dir: &Path) -> Vec<PathBuf> {
        volumes_under(dir)
            .into_iter()
            .map(|volume| volume.mount)
            .collect()
    }
}

#[cfg(test)]
mod tests;

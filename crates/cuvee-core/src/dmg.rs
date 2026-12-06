//! A disk image attached read-only with macOS's own `hdiutil`, under a
//! folder of Cuvee's: checksums verified, hidden from the Finder, never
//! opened. The attached image is a guard that detaches it when dropped, so
//! every way out of an install leaves nothing mounted; [`sweep`] detaches
//! what a crash left behind.

use crate::fsx::fs;
use std::io::Cursor;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Output};

/// hdiutil warns on every attach and detach that `diskutil image` is to
/// replace it; that line says nothing about the call and is left out of
/// messages. `diskutil image` is not on every macOS Cuvee supports.
const DEPRECATION_NOTE: &str = "is deprecated";
/// Keys of `hdiutil -plist` answers.
const SYSTEM_ENTITIES: &str = "system-entities";
const MOUNT_POINT: &str = "mount-point";
const DEV_ENTRY: &str = "dev-entry";
/// A whole disk's device is this and a number; a partition's adds `s` and
/// another number.
const DISK_DEVICE: &str = "/dev/disk";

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
        let output = hdiutil(crate::fsx::hdiutil_attach(image, mount_root)).map_err(|why| {
            DmgError::Attach {
                image: image.to_path_buf(),
                why,
            }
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
                    let _ = detach(disk);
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

/// Detaches the image mounted at `mount`, forcing it when a plain detach
/// fails (a file still open in it).
pub(crate) fn detach(mount: &Path) -> Result<(), DmgError> {
    let plain = hdiutil(crate::fsx::hdiutil_detach(mount, false));
    if plain.is_ok() {
        return Ok(());
    }
    hdiutil(crate::fsx::hdiutil_detach(mount, true))
        .map(|_| ())
        .map_err(|why| DmgError::Detach {
            mount: mount.to_path_buf(),
            why,
        })
}

/// Runs hdiutil as fsx set it up; a failure is its message, without the
/// deprecation note.
fn hdiutil(hdiutil: std::io::Result<crate::fsx::Program>) -> Result<Output, String> {
    let output = hdiutil
        .map_err(|e| e.to_string())?
        .output()
        .map_err(|e| format!("{} could not be run: {e}", crate::fsx::HDIUTIL))?;
    if output.status.success() {
        Ok(output)
    } else {
        Err(failure(&output.stderr, output.status))
    }
}

/// What a failed hdiutil call says: its stderr without blank lines and the
/// deprecation note, or its exit status when nothing else is left.
fn failure(stderr: &[u8], status: ExitStatus) -> String {
    let message: Vec<&str> = std::str::from_utf8(stderr)
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.contains(DEPRECATION_NOTE))
        .collect();
    if message.is_empty() {
        format!("hdiutil failed ({status})")
    } else {
        message.join(" ")
    }
}

/// The mount points and the whole-disk devices in an `attach -plist`
/// answer.
fn attached_image(plist: &[u8]) -> Result<(Vec<PathBuf>, Vec<PathBuf>), DmgError> {
    let value = plist::Value::from_reader(Cursor::new(plist))
        .map_err(|e| DmgError::Unreadable(e.to_string()))?;
    let dictionary = value.as_dictionary();
    let disks = entities(dictionary)
        .iter()
        .filter_map(|entity| entity.as_dictionary()?.get(DEV_ENTRY)?.as_string())
        .filter(|device| {
            device
                .strip_prefix(DISK_DEVICE)
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
        .map(PathBuf::from)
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

/// Synthetic disk images for tests, made with `hdiutil create`.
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

    /// An HFS+ image of the folder `build` fills, in `dir`. `makehybrid`
    /// writes it directly, in a fraction of the seconds `create
    /// -srcfolder` spends mounting a scratch image; mutation testing runs
    /// every test once per mutant.
    pub(crate) fn make_image(dir: &Path, name: &str, build: impl FnOnce(&Path)) -> PathBuf {
        let source = dir.join(format!("{name}-source"));
        crate::fsx::fs::create_dir_all(&source).unwrap();
        build(&source);
        let image = dir.join(format!("{name}.dmg"));
        let status = Command::new(crate::fsx::HDIUTIL)
            .args([
                "makehybrid",
                "-quiet",
                "-hfs",
                "-hfs-volume-name",
                name,
                "-o",
            ])
            .arg(&image)
            .arg(&source)
            .status()
            .unwrap();
        assert!(status.success(), "hdiutil makehybrid failed");
        image
    }

    /// A compressed image with checksums, the kind Apple serves, in `dir`,
    /// holding 64 KiB that do not compress, so the image is mostly data.
    /// Converting takes seconds, so only the checksum test makes one.
    pub(crate) fn compressed_image(dir: &Path) -> PathBuf {
        compressed(dir, "Compressed", |source| {
            let mut state = 0x2545_f491_4f6c_dd1d_u64;
            let data: Vec<u8> = (0..65_536)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    state.to_le_bytes()[0]
                })
                .collect();
            crate::fsx::fs::write(source.join("data.bin"), data).unwrap();
        })
    }

    /// A compressed image with checksums of the folder `build` fills, in
    /// `dir`.
    pub(crate) fn compressed(dir: &Path, name: &str, build: impl FnOnce(&Path)) -> PathBuf {
        let plain = make_image(dir, name, build);
        let image = dir.join(format!("{name}-udzo.dmg"));
        let status = Command::new(crate::fsx::HDIUTIL)
            .args(["convert", "-quiet", "-format", "UDZO", "-o"])
            .arg(&image)
            .arg(&plain)
            .status()
            .unwrap();
        assert!(status.success(), "hdiutil convert failed");
        image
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
                let (path, _) = rest.rsplit_once(" (")?;
                Some(Volume {
                    device: PathBuf::from(device),
                    mount: PathBuf::from(path),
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

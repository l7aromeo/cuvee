//! A disk image attached read-only with macOS's own `hdiutil`, under a
//! folder of Cuvee's: checksums verified, hidden from the Finder, never
//! opened. The attached image is a guard that detaches it when dropped, so
//! every way out of an install leaves nothing mounted; [`sweep`] detaches
//! what a crash left behind.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output};

/// macOS's disk image tool. It needs no privileges to attach an image for
/// the user.
const HDIUTIL: &str = "/usr/bin/hdiutil";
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
const IMAGES: &str = "images";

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
pub struct Attached {
    mount_point: PathBuf,
    attached: bool,
}

impl Attached {
    /// Attaches `image` at a new folder under `mount_root`. A damaged image
    /// fails its checksum and is refused; one with no volume, or more than
    /// one, is detached again and refused. hdiutil refuses an image already
    /// attached elsewhere, opened in the Finder say, as busy, and leaves
    /// that mount alone.
    pub fn attach(image: &Path, mount_root: &Path) -> Result<Attached, DmgError> {
        fs::create_dir_all(mount_root).map_err(|source| DmgError::Io {
            path: mount_root.to_path_buf(),
            source,
        })?;
        let output = hdiutil(&[
            "attach".as_ref(),
            image.as_os_str(),
            "-readonly".as_ref(),
            "-nobrowse".as_ref(),
            "-noautoopen".as_ref(),
            "-mountrandom".as_ref(),
            mount_root.as_os_str(),
            "-plist".as_ref(),
        ])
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
                    let _ = detach(disk);
                }
                Err(DmgError::Attach {
                    image: image.to_path_buf(),
                    why: format!("it holds {} volumes, not one", mounts.len()),
                })
            }
        }
    }

    pub fn mount_point(&self) -> &Path {
        &self.mount_point
    }

    /// Detaches the image, reporting a failure the drop would only try.
    pub fn detach(mut self) -> Result<(), DmgError> {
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

/// Detaches every image mounted under `mount_root` and removes the empty
/// folders left there, returning the mounts detached. Run before an
/// install, it clears what a crash left.
pub fn sweep(mount_root: &Path) -> Result<Vec<PathBuf>, DmgError> {
    let output = hdiutil(&["info".as_ref(), "-plist".as_ref()]).map_err(DmgError::Unreadable)?;
    let root = mount_root
        .canonicalize()
        .unwrap_or_else(|_| mount_root.to_path_buf());
    let mut detached = Vec::new();
    for mount in attached_mounts(&output.stdout)? {
        if mount.starts_with(&root) || mount.starts_with(mount_root) {
            detach(&mount)?;
            detached.push(mount);
        }
    }
    match fs::read_dir(mount_root) {
        Ok(entries) => {
            for entry in entries.flatten() {
                // Only empty folders go: a folder still holding something is
                // not a stale mount point.
                let _ = fs::remove_dir(entry.path());
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(DmgError::Io {
                path: mount_root.to_path_buf(),
                source,
            });
        }
    }
    Ok(detached)
}

/// Detaches the image mounted at `mount`, forcing it when a plain detach
/// fails (a file still open in it).
fn detach(mount: &Path) -> Result<(), DmgError> {
    let plain = hdiutil(&["detach".as_ref(), mount.as_os_str()]);
    if plain.is_ok() {
        return Ok(());
    }
    hdiutil(&["detach".as_ref(), mount.as_os_str(), "-force".as_ref()])
        .map(|_| ())
        .map_err(|why| DmgError::Detach {
            mount: mount.to_path_buf(),
            why,
        })
}

/// Runs hdiutil; a failure is its message, without the deprecation note.
fn hdiutil(args: &[&std::ffi::OsStr]) -> Result<Output, String> {
    let output = Command::new(HDIUTIL)
        .args(args)
        .output()
        .map_err(|e| format!("{HDIUTIL} could not be run: {e}"))?;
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

/// Every mount point of every attached image in an `info -plist` answer.
fn attached_mounts(plist: &[u8]) -> Result<Vec<PathBuf>, DmgError> {
    let value = plist::Value::from_reader(Cursor::new(plist))
        .map_err(|e| DmgError::Unreadable(e.to_string()))?;
    let images = value
        .as_dictionary()
        .and_then(|d| d.get(IMAGES))
        .and_then(plist::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    Ok(images
        .iter()
        .flat_map(|image| entity_mounts(image.as_dictionary()))
        .collect())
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

    /// Held by every test that attaches an image: hdiutil refuses
    /// ("Resource temporarily unavailable") attaches made at once from
    /// parallel test threads.
    pub fn hdiutil_lock() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        LOCK.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// An HFS+ image of the folder `build` fills, in `dir`. `makehybrid`
    /// writes it directly, in a fraction of the seconds `create
    /// -srcfolder` spends mounting a scratch image; mutation testing runs
    /// every test once per mutant.
    pub(crate) fn make_image(dir: &Path, name: &str, build: impl FnOnce(&Path)) -> PathBuf {
        let source = dir.join(format!("{name}-source"));
        std::fs::create_dir_all(&source).unwrap();
        build(&source);
        let image = dir.join(format!("{name}.dmg"));
        let status = Command::new(super::HDIUTIL)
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
            std::fs::write(source.join("data.bin"), data).unwrap();
        })
    }

    /// A compressed image with checksums of the folder `build` fills, in
    /// `dir`.
    pub(crate) fn compressed(dir: &Path, name: &str, build: impl FnOnce(&Path)) -> PathBuf {
        let plain = make_image(dir, name, build);
        let image = dir.join(format!("{name}-udzo.dmg"));
        let status = Command::new(super::HDIUTIL)
            .args(["convert", "-quiet", "-format", "UDZO", "-o"])
            .arg(&image)
            .arg(&plain)
            .status()
            .unwrap();
        assert!(status.success(), "hdiutil convert failed");
        image
    }

    /// Whether hdiutil lists an attached image read from `image`.
    pub(crate) fn is_attached(image: &Path) -> bool {
        let output = Command::new(super::HDIUTIL)
            .args(["info", "-plist"])
            .output()
            .unwrap();
        let value = plist::Value::from_reader(std::io::Cursor::new(output.stdout)).unwrap();
        let wanted = image.canonicalize().unwrap_or_else(|_| image.to_path_buf());
        value
            .as_dictionary()
            .and_then(|d| d.get(super::IMAGES))
            .and_then(plist::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|i| i.as_dictionary()?.get("image-path")?.as_string())
            .any(|path| Path::new(path) == wanted || Path::new(path) == image)
    }
}

#[cfg(test)]
mod tests;

//! Where the engine looks for runners and keeps originals. Everything is
//! explicit so tests point it at temporary folders and never at the real
//! ones.

use std::path::{Path, PathBuf};
use std::process::Command;

use rsa::sha2::{Digest, Sha256};

use crate::digest;
use crate::error::{Error, Result};

/// macOS tool that reads app preferences; ships with macOS.
const DEFAULTS: &str = "/usr/bin/defaults";
/// CrossOver's preference domain and the key holding its bottle folder.
const CROSSOVER_DOMAIN: &str = "com.codeweavers.CrossOver";
const BOTTLE_DIR_KEY: &str = "BottleDir";
/// Bytes of a bottle path's SHA-256 that name its keep folder: enough
/// that two bottle folders never meet, short enough to read.
const BOTTLE_HASH_BYTES: usize = 8;
/// Folder name for kept originals of a bundle that states no version.
const UNKNOWN_VERSION: &str = "unknown version";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub home: PathBuf,
    /// Folders searched for CrossOver.app and CrossOver Preview.app.
    pub applications: Vec<PathBuf>,
    /// `~/Library/Application Support`, where Yaagl lives.
    pub application_support: PathBuf,
    /// Root of everything the engine keeps; originals go under `Originals/`.
    pub keep_root: PathBuf,
    /// Folders earlier tools kept originals in, one subfolder per bundle
    /// name. Only ever read.
    pub legacy_keep_roots: Vec<PathBuf>,
    /// CrossOver's bottle folder.
    pub bottle_dir: PathBuf,
}

impl Paths {
    /// Defaults below `home`, without asking CrossOver where its bottles are.
    pub fn under_home(home: &Path) -> Paths {
        let application_support = home.join("Library/Application Support");
        Paths {
            home: home.to_path_buf(),
            applications: vec![PathBuf::from("/Applications")],
            keep_root: application_support.join("Cuvee"),
            legacy_keep_roots: vec![home.join(".cx-gpu-identity")],
            bottle_dir: application_support.join("CrossOver/Bottles"),
            application_support,
        }
    }

    /// The current user's folders, with the bottle folder CrossOver is set
    /// to use.
    pub fn for_current_user() -> Result<Paths> {
        let home = std::env::var_os("HOME").ok_or(Error::NoHome)?;
        let mut paths = Paths::under_home(Path::new(&home));
        if let Some(dir) = configured_bottle_dir(Path::new(DEFAULTS), &paths.home) {
            paths.bottle_dir = dir;
        }
        Ok(paths)
    }

    /// Folder for kept originals of one bundle version. The version keeps
    /// two same-named bundles of different builds (one picked by hand)
    /// from sharing a kept original.
    pub(crate) fn originals(&self, bundle_name: &str, version: &str) -> PathBuf {
        self.keep_root
            .join("Originals")
            .join(bundle_name)
            .join(version_dir(version))
    }

    /// Cuvee's record of the GPTK it installed into one bundle version.
    pub(crate) fn installed_gptk(&self, bundle_name: &str, version: &str) -> PathBuf {
        let mut name = version_dir(version).to_owned();
        name.push_str(".json");
        self.keep_root
            .join("Installed")
            .join(bundle_name)
            .join(name)
    }

    /// Cuvee's record of the DXMT it installed into one runner build: a
    /// CrossOver bundle version, or a Yaagl folder's DXMT version.
    pub(crate) fn installed_dxmt(&self, runner_name: &str, version: &str) -> PathBuf {
        self.keep_root
            .join("Installed")
            .join(runner_name)
            .join(version_dir(version))
            .join("dxmt.json")
    }

    /// Where the signing chain's certificates are kept.
    pub(crate) fn signing(&self) -> PathBuf {
        self.keep_root.join("Signing")
    }

    /// What Cuvee keeps for the bottle at `dir`: the files it replaced
    /// there and its records. Named by the bottle's folder and a hash of
    /// its path, since bottles of the same name live in different folders.
    pub(crate) fn bottle(&self, dir: &Path) -> PathBuf {
        let name = dir.file_name().unwrap_or_default().to_string_lossy();
        let digest = Sha256::digest(dir.as_os_str().as_encoded_bytes());
        let hash = digest::hex(&digest[..BOTTLE_HASH_BYTES]);
        self.keep_root
            .join("Bottles")
            .join(format!("{name}-{hash}"))
    }

    /// Where downloads go until they are installed.
    pub(crate) fn downloads(&self) -> PathBuf {
        self.keep_root.join("Downloads")
    }

    /// Where disk images are attached.
    pub(crate) fn mounts(&self) -> PathBuf {
        self.keep_root.join("Mounts")
    }
}

fn version_dir(version: &str) -> &str {
    if version.is_empty() {
        UNKNOWN_VERSION
    } else {
        version
    }
}

/// The bottle folder CrossOver is set to use, as `defaults` (the program
/// at `defaults`) reads it; `~/` is taken from `home`.
fn configured_bottle_dir(defaults: &Path, home: &Path) -> Option<PathBuf> {
    let output = Command::new(defaults)
        .args(["read", CROSSOVER_DOMAIN, BOTTLE_DIR_KEY])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let dir = text.trim();
    if dir.is_empty() {
        return None;
    }
    Some(match dir.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(dir),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in for `defaults` that prints `output` and exits with
    /// `status`.
    fn fake_defaults(dir: &Path, output: &str, status: u8) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let program = dir.join("defaults");
        std::fs::write(
            &program,
            format!("#!/bin/sh\nprintf '%s' '{output}'\nexit {status}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        program
    }

    #[test]
    fn crossover_s_bottle_folder_setting_is_read() {
        let dir = tempfile::TempDir::new().unwrap();
        let home = Path::new("/h");
        let read = |output: &str, status: u8| {
            configured_bottle_dir(&fake_defaults(dir.path(), output, status), home)
        };
        assert_eq!(
            read("~/Games/Bottles\n", 0),
            Some(PathBuf::from("/h/Games/Bottles"))
        );
        assert_eq!(
            read("/Volumes/X/Bottles\n", 0),
            Some(PathBuf::from("/Volumes/X/Bottles"))
        );
        assert_eq!(read("  \n", 0), None, "blank");
        assert_eq!(read("~/Games/Bottles\n", 1), None, "defaults failed");
        assert_eq!(configured_bottle_dir(&dir.path().join("none"), home), None);
    }

    #[test]
    fn each_bottle_folder_has_a_keep_folder_of_its_own() {
        let p = Paths::under_home(Path::new("/h"));
        let games = p.bottle(Path::new("/h/Bottles/Games"));
        assert_eq!(
            games.parent(),
            Some(Path::new("/h/Library/Application Support/Cuvee/Bottles"))
        );
        let name = games.file_name().unwrap().to_string_lossy().into_owned();
        let hash = name.strip_prefix("Games-").unwrap();
        assert_eq!(hash.len(), 2 * BOTTLE_HASH_BYTES);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(p.bottle(Path::new("/h/Bottles/Games")), games);
        assert_ne!(p.bottle(Path::new("/h/Other/Games")), games);
    }

    #[test]
    fn defaults_live_under_home() {
        let p = Paths::under_home(Path::new("/h"));
        assert_eq!(
            p.keep_root,
            Path::new("/h/Library/Application Support/Cuvee")
        );
        assert_eq!(
            p.legacy_keep_roots,
            vec![PathBuf::from("/h/.cx-gpu-identity")]
        );
        assert_eq!(
            p.bottle_dir,
            Path::new("/h/Library/Application Support/CrossOver/Bottles")
        );
        assert_eq!(
            p.originals("CrossOver Preview", "27.0.0.41303"),
            Path::new(
                "/h/Library/Application Support/Cuvee/Originals/CrossOver Preview/27.0.0.41303"
            )
        );
        assert_eq!(
            p.originals("CrossOver", ""),
            Path::new("/h/Library/Application Support/Cuvee/Originals/CrossOver/unknown version")
        );
        let keep = Path::new("/h/Library/Application Support/Cuvee");
        assert_eq!(
            p.installed_gptk("CrossOver", "27.0"),
            keep.join("Installed/CrossOver/27.0.json")
        );
        assert_eq!(
            p.installed_gptk("CrossOver", ""),
            keep.join("Installed/CrossOver/unknown version.json")
        );
        assert_eq!(p.signing(), keep.join("Signing"));
        assert_eq!(p.downloads(), keep.join("Downloads"));
        assert_eq!(p.mounts(), keep.join("Mounts"));
    }
}

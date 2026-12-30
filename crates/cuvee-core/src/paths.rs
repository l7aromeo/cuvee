//! Where the engine looks for runners and keeps originals. Everything is
//! explicit so tests point it at temporary folders and never at the real
//! ones.

use std::path::{Path, PathBuf};

use rsa::sha2::{Digest, Sha256};

use crate::digest;
use crate::error::{Error, Result};

/// CrossOver's preference domain and the key holding its bottle folder.
const CROSSOVER_DOMAIN: &str = "com.codeweavers.CrossOver";
const BOTTLE_DIR_KEY: &str = "BottleDir";
/// How Finder and the shell write the home folder.
const HOME_SHOWN: &str = "~";
/// The bottle folder CrossOver uses when it is not set to another,
/// relative to Application Support.
const DEFAULT_BOTTLE_DIR: &str = "CrossOver/Bottles";
/// Bytes of a bottle path's SHA-256 that name its keep folder: enough
/// that two bottle folders never meet, short enough to read.
const BOTTLE_HASH_BYTES: usize = 8;
/// Folder name for kept originals of a bundle that states no version.
const UNKNOWN_VERSION: &str = "unknown version";
/// Where the sample disks are, in the system's temporary folder: beside
/// the tests' own folders, which the same cleanup clears.
const SAMPLE_DISKS: &str = "cuvee-tests/sample";
/// The sample disk's stand-in for the user's cache folder, below its root.
const SAMPLE_CACHES: &str = "caches";
/// What `getconf` is asked for: the user's own cache folder, which macOS
/// sets apart for each user below `/var/folders`.
const USER_CACHE_DIR: &str = "DARWIN_USER_CACHE_DIR";
/// The file `xtask sample-disk` writes at a sample disk's root, holding
/// [`SAMPLE_MARK`]. A folder without it is never taken for a disk.
pub(crate) const SAMPLE_MARKER: &str = ".cuvee-sample-disk";
/// What [`SAMPLE_MARKER`] holds.
pub(crate) const SAMPLE_MARK: &str =
    "A made-up disk for Cuvee's sample mode. Nothing here is real.\n";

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
    /// CrossOver's bottle folder when the engine starts;
    /// [`crate::Engine::bottle_dir`] follows it when CrossOver is set to
    /// another.
    pub bottle_dir: PathBuf,
    /// The `defaults` program asked where CrossOver keeps its bottles.
    /// None never asks, and `bottle_dir` stays as set.
    pub defaults: Option<PathBuf>,
    /// The sample disk's root when the engine reads one; none on the Mac.
    pub disk: Option<PathBuf>,
    /// The user's cache folder, which D3DMetal and DXMT keep each game's
    /// shaders below, with every link resolved as `lsof` names its files.
    /// None when it is not known, and then no crash handler is offered.
    pub caches: Option<PathBuf>,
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
            bottle_dir: application_support.join(DEFAULT_BOTTLE_DIR),
            defaults: None,
            disk: None,
            caches: None,
            application_support,
        }
    }

    /// The folders of the sample disk at `root`. None of them is outside
    /// `root`. Refused unless `root` is a folder directly in
    /// `$TMPDIR/cuvee-tests/sample`, holds the mark `xtask sample-disk`
    /// writes, and holds no symbolic link that leads out of it.
    pub fn sample(root: &Path) -> Result<Paths> {
        let refused = |why: String| Error::NotSampleDisk {
            path: root.to_path_buf(),
            why,
        };
        let disks = sample_disks()
            .canonicalize()
            .map_err(|e| refused(format!("the sample disks cannot be found: {e}")))?;
        let root = root
            .canonicalize()
            .map_err(|e| refused(format!("it cannot be found: {e}")))?;
        if root.parent() != Some(disks.as_path()) {
            return Err(refused(format!("it is not in {}", disks.display())));
        }
        let marker = root.join(SAMPLE_MARKER);
        if crate::fsx::fs::read(&marker).ok().as_deref() != Some(SAMPLE_MARK.as_bytes()) {
            return Err(refused(format!(
                "it holds no {SAMPLE_MARKER} written for a sample disk"
            )));
        }
        if let Some(link) = link_out_of(&root, &root) {
            return Err(refused(format!(
                "{} leads out of it",
                link.strip_prefix(&root).unwrap_or(&link).display()
            )));
        }
        let mut paths = Paths::under_home(&root.join("home"));
        paths.applications = vec![root.join("Applications")];
        paths.caches = Some(root.join(SAMPLE_CACHES));
        paths.disk = Some(root);
        Ok(paths)
    }

    /// `path` as Finder and the shell write it: below home from `~`, and
    /// on a sample disk below the disk's root from `/`, so its places read
    /// as the same places on a Mac.
    pub fn shown(&self, path: &Path) -> String {
        if let Ok(rest) = path.strip_prefix(&self.home) {
            return if rest.as_os_str().is_empty() {
                HOME_SHOWN.to_owned()
            } else {
                format!("{HOME_SHOWN}/{}", rest.display())
            };
        }
        if let Some(disk) = &self.disk
            && let Ok(rest) = path.strip_prefix(disk)
        {
            return format!("/{}", rest.display());
        }
        path.display().to_string()
    }

    /// The folders for apps: the one of all users, and the user's own.
    pub(crate) fn app_folders(&self) -> Vec<PathBuf> {
        let own = self.home.join("Applications");
        self.applications.iter().cloned().chain([own]).collect()
    }

    /// Whether a folder or bundle the user picked may be used: anything on
    /// the Mac, and on a sample disk only what is on it, links followed.
    pub fn admits_pick(&self, path: &Path) -> Result<()> {
        let Some(disk) = &self.disk else {
            return Ok(());
        };
        let resolved = path.canonicalize().map_err(crate::error::io_at(path))?;
        if resolved.starts_with(disk) {
            Ok(())
        } else {
            Err(Error::OffSampleDisk {
                path: path.to_path_buf(),
            })
        }
    }

    /// The current user's folders, with the bottle folder CrossOver is set
    /// to use.
    pub fn for_current_user() -> Result<Paths> {
        let home = std::env::var_os("HOME").ok_or(Error::NoHome)?;
        let mut paths = Paths::under_home(Path::new(&home));
        paths.defaults = Some(PathBuf::from(crate::fsx::DEFAULTS));
        if let Some(dir) = paths.crossover_bottle_dir() {
            paths.bottle_dir = dir;
        }
        paths.caches = user_caches(Path::new(crate::fsx::GETCONF));
        Ok(paths)
    }

    /// The bottle folder CrossOver is set to use now, as `defaults` reads
    /// it: its own when it is set to none. None when there is no
    /// `defaults` to ask.
    pub(crate) fn crossover_bottle_dir(&self) -> Option<PathBuf> {
        let defaults = self.defaults.as_deref()?;
        Some(
            configured_bottle_dir(defaults, &self.home)
                .unwrap_or_else(|| self.application_support.join(DEFAULT_BOTTLE_DIR)),
        )
    }

    /// CrossOver's preferences file, which holds its bottle folder. The app
    /// watches it to learn when that folder changes.
    pub fn crossover_preferences(&self) -> PathBuf {
        self.home
            .join("Library/Preferences")
            .join(format!("{CROSSOVER_DOMAIN}.plist"))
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

    /// Cuvee's record of the CrossArchitecture it installed into one
    /// bundle version, beside the record of its GPTK.
    pub(crate) fn installed_cross_architecture(&self, bundle_name: &str, version: &str) -> PathBuf {
        let mut name = version_dir(version).to_owned();
        name.push_str(".crossarchitecture.json");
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
    /// On a sample disk the path is hashed as it lies below the disk's
    /// root, as on a Mac, so each launch's copy of the disk finds what its
    /// build kept.
    pub(crate) fn bottle(&self, dir: &Path) -> PathBuf {
        let name = dir.file_name().unwrap_or_default().to_string_lossy();
        let below_disk = self
            .disk
            .as_ref()
            .and_then(|root| dir.strip_prefix(root).ok())
            .map(|below| Path::new("/").join(below));
        let hashed = below_disk.as_deref().unwrap_or(dir);
        let digest = Sha256::digest(hashed.as_os_str().as_encoded_bytes());
        let hash = digest::hex(&digest[..BOTTLE_HASH_BYTES]);
        self.keep_root
            .join("Bottles")
            .join(format!("{name}-{hash}"))
    }

    /// Where downloads go until they are installed.
    pub(crate) fn downloads(&self) -> PathBuf {
        self.keep_root.join("Downloads")
    }

    /// Where Cuvee records the licences the user agreed to.
    pub(crate) fn licences(&self) -> PathBuf {
        self.keep_root.join("Licences")
    }

    /// Where disk images are attached.
    pub(crate) fn mounts(&self) -> PathBuf {
        self.keep_root.join("Mounts")
    }
}

/// The first symbolic link under `dir` that leads out of `root`, or
/// nowhere. A folder that cannot be read is taken as one, since what it
/// holds cannot be checked.
fn link_out_of(root: &Path, dir: &Path) -> Option<PathBuf> {
    let Ok(entries) = crate::fsx::fs::read_dir(dir) else {
        return Some(dir.to_path_buf());
    };
    for entry in entries {
        let Ok(entry) = entry else {
            return Some(dir.to_path_buf());
        };
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            return Some(path);
        };
        if kind.is_symlink() {
            if !path.canonicalize().is_ok_and(|to| to.starts_with(root)) {
                return Some(path);
            }
        } else if kind.is_dir()
            && let Some(link) = link_out_of(root, &path)
        {
            return Some(link);
        }
    }
    None
}

/// Where the sample disk of `scenario` is: a folder of that name in
/// `$TMPDIR/cuvee-tests/sample`. A name that is no single plain folder name, such as
/// one holding a `/` or `..`, names none.
pub fn sample_disk(scenario: &str) -> Result<PathBuf> {
    let plain = !scenario.is_empty()
        && !scenario.starts_with('.')
        && scenario
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !plain {
        return Err(Error::NotSampleDisk {
            path: PathBuf::from(scenario),
            why: "a scenario is named by letters, digits, - and _ alone".into(),
        });
    }
    Ok(sample_disks().join(scenario))
}

/// The folder that holds the sample disks:
/// `$TMPDIR/cuvee-tests/sample`.
pub(crate) fn sample_disks() -> PathBuf {
    #[expect(
        clippy::disallowed_methods,
        reason = "the sample disks live beside the tests' folders"
    )]
    let temp = std::env::temp_dir();
    temp.join(SAMPLE_DISKS)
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
    let output = crate::fsx::command_reading(defaults)
        .ok()?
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

/// The user's cache folder as `getconf` at `program` names it, resolved:
/// it answers `/var/…` and `lsof` names the same files `/private/var/…`.
/// None when it cannot tell, or names no folder there is.
fn user_caches(program: &Path) -> Option<PathBuf> {
    let output = crate::fsx::command_reading(program)
        .ok()?
        .arg(USER_CACHE_DIR)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let dir = String::from_utf8(output.stdout).ok()?;
    let dir = dir.trim_end_matches('\n');
    if !dir.starts_with('/') {
        return None;
    }
    Path::new(dir).canonicalize().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{sample_tempdir, tempdir};

    /// A marked sample disk among the sample disks.
    fn disk() -> tempfile::TempDir {
        let dir = sample_tempdir();
        crate::fsx::fs::write(dir.path().join(SAMPLE_MARKER), SAMPLE_MARK).unwrap();
        dir
    }

    fn refusal(root: &Path) -> String {
        match Paths::sample(root) {
            Err(Error::NotSampleDisk { why, .. }) => why,
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn a_sample_disk_s_folders_are_all_inside_it() {
        let dir = disk();
        let root = dir.path().canonicalize().unwrap();
        let p = Paths::sample(dir.path()).unwrap();
        assert_eq!(p.home, root.join("home"));
        assert_eq!(p.applications, vec![root.join("Applications")]);
        assert_eq!(
            p.app_folders(),
            [root.join("Applications"), root.join("home/Applications")]
        );
        assert_eq!(p.defaults, None, "never asks CrossOver's own settings");
        assert_eq!(p.disk, Some(root.clone()));
        assert_eq!(p.caches, Some(root.join("caches")));
        assert_eq!(
            p.legacy_keep_roots,
            vec![root.join("home/.cx-gpu-identity")]
        );
        let every = [&p.home, &p.application_support, &p.keep_root, &p.bottle_dir]
            .into_iter()
            .chain(&p.applications)
            .chain(&p.legacy_keep_roots);
        for path in every {
            assert!(path.starts_with(&root), "{} is outside", path.display());
        }
    }

    /// A stand-in for `getconf` in `dir` that prints `said` and exits
    /// with `code`.
    fn getconf(dir: &Path, said: &str, code: i32) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let program = dir.join("getconf");
        std::fs::write(
            &program,
            format!("#!/bin/sh\n[ \"$1\" = {USER_CACHE_DIR} ] || exit 9\nprintf '%s' '{said}'\nexit {code}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        program
    }

    #[test]
    fn the_user_s_cache_folder_is_getconf_s_answer_with_its_links_resolved() {
        let dir = tempdir();
        let real = dir.path().join("private/C");
        std::fs::create_dir_all(&real).unwrap();
        std::os::unix::fs::symlink(dir.path().join("private"), dir.path().join("var")).unwrap();
        let said = format!("{}/\n", dir.path().join("var/C").display());
        assert_eq!(
            user_caches(&getconf(dir.path(), &said, 0)),
            Some(real.canonicalize().unwrap())
        );
    }

    #[test]
    fn no_cache_folder_is_known_when_getconf_fails_or_names_none_there_is() {
        let dir = tempdir();
        let missing = format!("{}/\n", dir.path().join("missing").display());
        let there = format!("{}/\n", dir.path().display());
        for (said, code) in [
            (there.as_str(), 1),
            ("relative/C/\n", 0),
            (missing.as_str(), 0),
            ("", 0),
        ] {
            assert_eq!(
                user_caches(&getconf(dir.path(), said, code)),
                None,
                "{said:?} {code}"
            );
        }
    }

    #[test]
    fn no_cache_folder_is_known_from_a_program_that_is_not_getconf() {
        let dir = tempdir();
        let said = format!("{}/\n", dir.path().display());
        getconf(dir.path(), &said, 0);
        assert_eq!(user_caches(Path::new("/bin/echo")), None);
    }

    #[test]
    fn a_folder_outside_the_sample_disks_is_refused() {
        let dir = tempdir();
        crate::fsx::fs::write(dir.path().join(SAMPLE_MARKER), SAMPLE_MARK).unwrap();
        assert!(
            refusal(dir.path()).contains("not in"),
            "{}",
            refusal(dir.path())
        );
    }

    #[test]
    fn a_folder_deeper_in_the_sample_disks_or_the_folder_itself_is_refused() {
        let dir = disk();
        let deeper = dir.path().join("home");
        crate::fsx::fs::create_dir(&deeper).unwrap();
        crate::fsx::fs::write(deeper.join(SAMPLE_MARKER), SAMPLE_MARK).unwrap();
        assert!(refusal(&deeper).contains("not in"));
        assert!(refusal(&sample_disks()).contains("not in"));
    }

    #[test]
    fn a_missing_folder_is_refused() {
        let dir = disk();
        assert!(!refusal(&dir.path().join("none")).is_empty());
    }

    #[test]
    fn a_disk_without_its_marker_or_with_another_is_refused() {
        let dir = sample_tempdir();
        assert!(refusal(dir.path()).contains(SAMPLE_MARKER));
        crate::fsx::fs::write(dir.path().join(SAMPLE_MARKER), "something else").unwrap();
        assert!(refusal(dir.path()).contains(SAMPLE_MARKER));
    }

    #[test]
    fn a_link_among_the_disks_to_a_folder_elsewhere_is_refused() {
        let elsewhere = tempdir();
        crate::fsx::fs::write(elsewhere.path().join(SAMPLE_MARKER), SAMPLE_MARK).unwrap();
        let dir = sample_tempdir();
        let link = dir.path().join("disk");
        std::os::unix::fs::symlink(elsewhere.path(), &link).unwrap();
        assert!(refusal(&link).contains("not in"));
    }

    #[test]
    fn a_disk_holding_a_link_that_leads_out_of_it_is_refused() {
        let elsewhere = tempdir();
        let dir = disk();
        let bottle = dir.path().join("home/Bottles/Games/drive_c/windows");
        crate::fsx::fs::create_dir_all(&bottle).unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), bottle.join("system32")).unwrap();
        let why = refusal(dir.path());
        assert!(why.contains("system32"), "{why}");
    }

    #[test]
    fn a_disk_holding_a_link_that_leads_nowhere_is_refused() {
        let dir = disk();
        std::os::unix::fs::symlink("/nowhere/at/all", dir.path().join("dangling")).unwrap();
        assert!(refusal(dir.path()).contains("dangling"));
    }

    #[test]
    fn a_link_that_stays_inside_the_disk_is_taken() {
        let dir = disk();
        let framework = dir.path().join("Applications/X.app/Versions");
        crate::fsx::fs::create_dir_all(framework.join("A")).unwrap();
        std::os::unix::fs::symlink("A", framework.join("Current")).unwrap();
        assert!(Paths::sample(dir.path()).is_ok());
    }

    /// A stand-in for `defaults` that prints `output` and exits with
    /// `status`.
    fn fake_defaults(dir: &Path, output: &str, status: u8) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let program = dir.join("defaults");
        crate::fsx::fs::write(
            &program,
            format!("#!/bin/sh\nprintf '%s' '{output}'\nexit {status}\n"),
        )
        .unwrap();
        crate::fsx::fs::set_permissions(&program, crate::fsx::fs::Permissions::from_mode(0o755))
            .unwrap();
        program
    }

    #[test]
    fn crossover_s_bottle_folder_setting_is_read() {
        let dir = tempdir();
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
        // What a Mac keeps stays where earlier versions kept it.
        assert_eq!(name, "Games-d98d6f0eb8ead122");
    }

    #[test]
    fn a_bottle_keeps_its_keep_folder_wherever_its_sample_disk_lies() {
        let at = |root: &str| {
            let mut p = Paths::under_home(&Path::new(root).join("home"));
            p.disk = Some(PathBuf::from(root));
            p.bottle(&Path::new(root).join("home/Bottles/Games"))
        };
        let built = at("/disks/typical");
        let copy = at("/disks/123-typical");
        assert_eq!(built.file_name(), copy.file_name());
        assert_eq!(
            built.file_name().unwrap(),
            Paths::under_home(Path::new("/home"))
                .bottle(Path::new("/home/Bottles/Games"))
                .file_name()
                .unwrap(),
            "a disk's bottle is not hashed as the same path on a Mac"
        );
        assert!(copy.starts_with("/disks/123-typical"));
    }

    #[test]
    fn a_place_on_the_mac_reads_from_home_as_finder_shows_it() {
        let p = Paths::under_home(Path::new("/Users/someone"));
        assert_eq!(
            p.shown(&p.application_support),
            "~/Library/Application Support"
        );
        assert_eq!(p.shown(&p.applications[0]), "/Applications");
        assert_eq!(p.shown(Path::new("/Users/someone")), "~");
        assert_eq!(
            p.shown(Path::new("/Users/someone-else/Games")),
            "/Users/someone-else/Games"
        );
    }

    #[test]
    fn a_sample_disk_s_places_read_as_the_same_places_on_a_mac() {
        let dir = disk();
        let p = Paths::sample(dir.path()).unwrap();
        assert_eq!(
            p.shown(&p.application_support),
            "~/Library/Application Support"
        );
        assert_eq!(p.shown(&p.applications[0]), "/Applications");
        assert_eq!(p.shown(&p.home.join("Games")), "~/Games");
    }

    #[test]
    fn any_pick_is_taken_on_the_mac() {
        let dir = tempdir();
        let p = Paths::under_home(Path::new("/h"));
        assert!(p.admits_pick(dir.path()).is_ok());
    }

    #[test]
    fn a_pick_on_the_sample_disk_is_taken() {
        let dir = disk();
        let p = Paths::sample(dir.path()).unwrap();
        let bundle = p.applications[0].join("CrossOver.app");
        crate::fsx::fs::create_dir_all(&bundle).unwrap();
        assert!(p.admits_pick(&bundle).is_ok());
    }

    #[test]
    fn a_pick_off_the_sample_disk_is_refused_even_through_a_link_on_it() {
        let dir = disk();
        let p = Paths::sample(dir.path()).unwrap();
        let elsewhere = tempdir();
        let link = dir.path().join("Elsewhere");
        std::os::unix::fs::symlink(elsewhere.path(), &link).unwrap();
        for pick in [elsewhere.path(), link.as_path()] {
            let error = p.admits_pick(pick).unwrap_err();
            assert!(
                matches!(&error, Error::OffSampleDisk { path } if path == pick),
                "{}: {error}",
                pick.display()
            );
        }
    }

    #[test]
    fn defaults_live_under_home() {
        let p = Paths::under_home(Path::new("/h"));
        assert_eq!(p.defaults, None, "never asks the Mac's own");
        assert_eq!(p.disk, None);
        assert_eq!(
            p.crossover_preferences(),
            Path::new("/h/Library/Preferences/com.codeweavers.CrossOver.plist")
        );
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

    #[test]
    fn a_scenario_s_disk_is_a_folder_of_its_name_among_the_sample_disks() {
        assert_eq!(
            sample_disk("typical").unwrap(),
            sample_disks().join("typical")
        );
        assert_eq!(
            sample_disk("all_States-2").unwrap(),
            sample_disks().join("all_States-2")
        );
    }

    #[test]
    fn a_scenario_name_that_leads_elsewhere_names_no_disk() {
        for name in [
            "",
            ".",
            "..",
            "../typical",
            "a/b",
            "/tmp",
            ".hidden",
            "a b",
            "é",
        ] {
            assert!(
                matches!(sample_disk(name), Err(Error::NotSampleDisk { .. })),
                "{name:?}"
            );
        }
    }
}

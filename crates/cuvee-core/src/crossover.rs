//! CrossOver installs: finding and validating the bundle, the binaries the
//! engine patches in it, and the conditions under which it must not.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{Blocker, Error, Result};
use crate::identity::{CROSSOVER_EARLIER, GpuIdentity};
use crate::patch::{Files, Site, Target};
use crate::paths::Paths;
use crate::sites;

/// Bundle identifier of CrossOver and CrossOver Preview alike.
const BUNDLE_ID: &str = "com.codeweavers.CrossOver";
/// Bundle names looked for in each applications folder.
const DEFAULT_BUNDLES: [&str; 2] = ["CrossOver.app", "CrossOver Preview.app"];
/// Where CrossOver keeps Wine and its graphics libraries inside the bundle.
const SHARED_SUPPORT: &str = "Contents/SharedSupport/CrossOver";
/// Library folders: CrossOver 27 uses `lib`, 26 and earlier `lib64`.
const LIB_DIRS: [&str; 2] = ["lib", "lib64"];
/// Wine's x86_64 Unix-side libraries, relative to a library folder.
const WINE_UNIX: &str = "wine/x86_64-unix";
/// Prefix of the folders holding a D3DMetal (apple_gptk, apple_gptk3).
const GPTK_PREFIX: &str = "apple_gptk";
const D3DMETAL_FRAMEWORK: &str = "external/D3DMetal.framework";
const D3DMETAL_VERSION_A: &str = "Versions/A";
/// File codesign rewrites when it signs the framework.
const CODE_RESOURCES: &str = "_CodeSignature/CodeResources";
/// Bit macOS sets in a bundle's com.apple.quarantine flags once the user
/// has opened it and Gatekeeper accepted it.
const QUARANTINE_ATTR: &str = "com.apple.quarantine";
const QUARANTINE_USER_APPROVED: u32 = 0x0040;
/// Process lister that ships with macOS; `comm` is the executable's path.
const PS: &str = "/bin/ps";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrossOverInstall {
    pub app: PathBuf,
    /// The bundle's name without `.app`, such as `CrossOver Preview`.
    pub name: String,
    /// CFBundleVersion, such as `27.0.0.41303`.
    pub version: String,
    /// Wine's x86_64 Unix libraries (winemac.so, win32u.so).
    pub wine_unix_dir: Option<PathBuf>,
    pub gptk: Vec<GptkDir>,
    pub dxmt_dir: Option<PathBuf>,
}

/// A folder holding one D3DMetal.framework.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GptkDir {
    pub dir: PathBuf,
    /// The framework's CFBundleShortVersionString, such as `4.0b3`.
    pub d3dmetal_version: Option<String>,
}

pub(crate) fn find(paths: &Paths) -> Vec<CrossOverInstall> {
    paths
        .applications
        .iter()
        .flat_map(|dir| DEFAULT_BUNDLES.iter().map(move |name| dir.join(name)))
        .filter(|app| app.is_dir())
        .filter_map(|app| inspect(&app).ok())
        .collect()
}

pub(crate) fn inspect(app: &Path) -> Result<CrossOverInstall> {
    let not = |why: &str| Error::NotCrossOver {
        path: app.to_path_buf(),
        why: why.into(),
    };
    if app.extension().is_none_or(|e| e != "app") || !app.is_dir() {
        return Err(not("it is not an app bundle"));
    }
    let info = read_plist(&app.join("Contents/Info.plist"))
        .ok_or_else(|| not("it has no readable Info.plist"))?;
    if plist_string(&info, "CFBundleIdentifier").as_deref() != Some(BUNDLE_ID) {
        return Err(not("its bundle identifier is not CrossOver's"));
    }
    let support = app.join(SHARED_SUPPORT);
    if !support.is_dir() {
        return Err(not("it has no Contents/SharedSupport/CrossOver folder"));
    }
    let version = plist_string(&info, "CFBundleVersion")
        .or_else(|| plist_string(&info, "CFBundleShortVersionString"))
        .unwrap_or_default();
    let lib_dirs: Vec<PathBuf> = LIB_DIRS
        .iter()
        .map(|d| support.join(d))
        .filter(|d| d.is_dir())
        .collect();
    Ok(CrossOverInstall {
        app: app.to_path_buf(),
        name: bundle_name(app),
        version,
        wine_unix_dir: lib_dirs
            .iter()
            .map(|d| d.join(WINE_UNIX))
            .find(|d| d.is_dir()),
        gptk: lib_dirs.iter().flat_map(|d| gptk_dirs(d)).collect(),
        dxmt_dir: lib_dirs.iter().map(|d| d.join("dxmt")).find(|d| d.is_dir()),
    })
}

fn gptk_dirs(lib: &Path) -> Vec<GptkDir> {
    let Ok(entries) = fs::read_dir(lib) else {
        return Vec::new();
    };
    let mut found: Vec<GptkDir> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(GPTK_PREFIX))
        })
        .filter(|p| p.join(D3DMETAL_FRAMEWORK).is_dir())
        .map(|dir| GptkDir {
            d3dmetal_version: read_plist(
                &dir.join(D3DMETAL_FRAMEWORK)
                    .join(D3DMETAL_VERSION_A)
                    .join("Resources/Info.plist"),
            )
            .and_then(|info| plist_string(&info, "CFBundleShortVersionString")),
            dir,
        })
        .collect();
    found.sort_by(|a, b| a.dir.cmp(&b.dir));
    found
}

fn read_plist(path: &Path) -> Option<plist::Value> {
    plist::Value::from_file(path).ok()
}

fn plist_string(info: &plist::Value, key: &str) -> Option<String> {
    info.as_dictionary()?
        .get(key)?
        .as_string()
        .map(str::to_owned)
}

fn bundle_name(app: &Path) -> String {
    app.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl CrossOverInstall {
    /// Where a file inside this bundle is kept: per bundle name and version,
    /// mirroring its path in the bundle so two files never share a kept copy.
    fn kept(&self, paths: &Paths, file: &Path) -> PathBuf {
        let relative = file.strip_prefix(&self.app).unwrap_or(file);
        paths.originals(&self.name, &self.version).join(relative)
    }

    /// Where earlier tools kept this bundle's files: flat, by file name.
    fn legacy(&self, paths: &Paths, installed: &Files) -> Vec<Files> {
        let flat = |root: &Path, file: &Path| {
            root.join(&self.name)
                .join(file.file_name().unwrap_or_default())
        };
        paths
            .legacy_keep_roots
            .iter()
            .map(|root| Files {
                binary: flat(root, &installed.binary),
                companions: installed.companions.iter().map(|c| flat(root, c)).collect(),
            })
            .collect()
    }

    fn target(
        &self,
        paths: &Paths,
        label: &str,
        installed: Files,
        sign_path: PathBuf,
        sites: Vec<Site>,
    ) -> Target {
        let keep = Files {
            binary: self.kept(paths, &installed.binary),
            companions: installed
                .companions
                .iter()
                .map(|c| self.kept(paths, c))
                .collect(),
        };
        Target {
            label: label.into(),
            legacy: self.legacy(paths, &installed),
            installed,
            sign_path,
            sites,
            keep,
        }
    }

    /// winemac.so and win32u.so, which every bottle of the install shares.
    pub(crate) fn wine_targets(
        &self,
        paths: &Paths,
        identity: &GpuIdentity,
    ) -> Result<Vec<Target>> {
        let dir = self
            .wine_unix_dir
            .clone()
            .unwrap_or_else(|| self.app.join(SHARED_SUPPORT).join("lib").join(WINE_UNIX));
        let earlier = CROSSOVER_EARLIER;
        let mut targets = Vec::new();
        for (name, sites) in [
            ("winemac.so", sites::winemac(identity, earlier)?),
            ("win32u.so", sites::win32u(identity, earlier)?),
        ] {
            let binary = dir.join(name);
            targets.push(self.target(
                paths,
                name,
                Files {
                    binary: binary.clone(),
                    companions: vec![],
                },
                binary,
                sites,
            ));
        }
        Ok(targets)
    }

    /// The D3DMetal binary of one GPTK folder, signed as a framework.
    pub(crate) fn d3dmetal_target(
        &self,
        paths: &Paths,
        gptk: &GptkDir,
        identity: &GpuIdentity,
    ) -> Result<Target> {
        let framework = gptk.dir.join(D3DMETAL_FRAMEWORK);
        let version_a = framework.join(D3DMETAL_VERSION_A);
        let installed = Files {
            binary: version_a.join("D3DMetal"),
            companions: vec![version_a.join(CODE_RESOURCES)],
        };
        let sites = sites::d3dmetal(identity, CROSSOVER_EARLIER)?;
        Ok(self.target(paths, "D3DMetal", installed, framework, sites))
    }

    /// Reasons patching this install must not start now.
    pub(crate) fn blockers(
        &self,
        processes: &dyn ProcessProbe,
        targets: &[Target],
    ) -> Vec<Blocker> {
        let mut blockers = Vec::new();
        match processes.executables() {
            Ok(running) if running.iter().any(|exe| exe.starts_with(&self.app)) => {
                blockers.push(Blocker::Running {
                    app: self.app.clone(),
                });
            }
            Ok(_) => {}
            Err(why) => blockers.push(Blocker::CannotCheckRunning {
                app: self.app.clone(),
                why,
            }),
        }
        if awaiting_first_launch(&self.app) {
            blockers.push(Blocker::AwaitingFirstLaunch {
                app: self.app.clone(),
            });
        }
        let existing: Vec<PathBuf> = targets
            .iter()
            .flat_map(|t| std::iter::once(&t.installed.binary).chain(&t.installed.companions))
            .cloned()
            .collect();
        let created: Vec<PathBuf> = targets
            .iter()
            .flat_map(|t| std::iter::once(&t.keep.binary).chain(&t.keep.companions))
            .cloned()
            .collect();
        blockers.extend(not_writable(&existing, &created));
        blockers
    }
}

/// Blockers for files that are replaced (`existing`: the file and its
/// folder, when the file exists) and files that may be created (`created`:
/// the nearest folder above that exists, which must take what is created
/// below it).
pub(crate) fn not_writable(existing: &[PathBuf], created: &[PathBuf]) -> Vec<Blocker> {
    let mut checked: Vec<PathBuf> = Vec::new();
    let mut blockers = Vec::new();
    let mut check = |path: &Path| {
        if !checked.iter().any(|c| c == path) {
            checked.push(path.to_path_buf());
            if !writable(path) {
                blockers.push(Blocker::NotWritable {
                    path: path.to_path_buf(),
                });
            }
        }
    };
    for file in existing.iter().filter(|f| f.exists()) {
        check(file);
        if let Some(dir) = file.parent() {
            check(dir);
        }
    }
    for file in created {
        if let Some(existing) = file.ancestors().skip(1).find(|d| d.exists()) {
            check(existing);
        }
    }
    blockers
}

fn writable(path: &Path) -> bool {
    rustix::fs::access(path, rustix::fs::Access::WRITE_OK).is_ok()
}

/// True while a downloaded bundle has never been opened. A bundle with no
/// quarantine attribute gets no first-launch check and is safe to patch.
fn awaiting_first_launch(app: &Path) -> bool {
    let Ok(Some(value)) = xattr::get(app, QUARANTINE_ATTR) else {
        return false;
    };
    quarantine_awaits_launch(&value)
}

fn quarantine_awaits_launch(value: &[u8]) -> bool {
    let text = String::from_utf8_lossy(value);
    let flags = text.split(';').next().unwrap_or_default();
    match u32::from_str_radix(flags, 16) {
        Ok(flags) => flags & QUARANTINE_USER_APPROVED == 0,
        Err(_) => false,
    }
}

/// Lists running executables, so patching can refuse while a bundle is in
/// use. Injectable so tests decide what runs.
pub trait ProcessProbe: Send + Sync {
    fn executables(&self) -> std::result::Result<Vec<PathBuf>, String>;
}

/// [`ProcessProbe`] backed by `ps`. CrossOver's app and the wineserver of
/// any running bottle show with their path inside the bundle.
#[derive(Debug, Default, Clone, Copy)]
pub struct Ps;

impl ProcessProbe for Ps {
    fn executables(&self) -> std::result::Result<Vec<PathBuf>, String> {
        let output = Command::new(PS)
            .args(["-axww", "-o", "comm="])
            .output()
            .map_err(|e| format!("ps could not be started: {e}"))?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
        }
        Ok(String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(|l| PathBuf::from(l.trim()))
            .collect())
    }
}

/// Made-up CrossOver bundles.
#[cfg(test)]
pub(crate) mod testing {
    use std::fs;
    use std::path::Path;

    use crate::macho::testing::image;
    use crate::patch::testing::VENDOR;
    use crate::sites::testing::{win32u_data, winemac_text};

    /// A CrossOver-shaped bundle at `app`. Its Wine is a build the engine
    /// knows when `known`, otherwise one it does not.
    pub(crate) fn crossover_bundle(app: &Path, known: bool) {
        let mut info = plist::Dictionary::new();
        info.insert(
            "CFBundleIdentifier".into(),
            "com.codeweavers.CrossOver".into(),
        );
        info.insert("CFBundleVersion".into(), "27.0.0.1".into());
        fs::create_dir_all(app.join("Contents")).unwrap();
        plist::Value::Dictionary(info)
            .to_file_xml(app.join("Contents/Info.plist"))
            .unwrap();
        let unix = app.join("Contents/SharedSupport/CrossOver/lib/wine/x86_64-unix");
        fs::create_dir_all(&unix).unwrap();
        let (winemac, win32u) = if known {
            (winemac_text(), win32u_data())
        } else {
            (vec![0x90; 128], vec![0x90; 128])
        };
        fs::write(unix.join("winemac.so"), image(&winemac, VENDOR)).unwrap();
        fs::write(unix.join("win32u.so"), image(&win32u, VENDOR)).unwrap();
    }
}

#[cfg(test)]
mod tests;

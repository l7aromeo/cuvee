//! CrossOver installs: finding and validating the bundle, the binaries the
//! engine patches in it, and the conditions under which it must not.

use crate::fsx::fs;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::OnceLock;

use crate::app_management;
use crate::error::{Blocker, Error, Result};
use crate::identity::GpuIdentity;
use crate::patch::{Files, Site, Target};
use crate::paths::Paths;
use crate::runner::{Arch, RunnerKind};
use crate::sites;

/// Bundle identifier of CrossOver and CrossOver Preview alike.
const BUNDLE_ID: &str = "com.codeweavers.CrossOver";
/// Bundle names looked for in each applications folder.
const DEFAULT_BUNDLES: [&str; 2] = ["CrossOver.app", "CrossOver Preview.app"];
/// Where CrossOver keeps Wine and its graphics libraries inside the bundle.
const SHARED_SUPPORT: &str = "Contents/SharedSupport/CrossOver";
/// [`SHARED_SUPPORT`], for test files placed in a made-up bundle.
#[cfg(any(test, feature = "test-support"))]
pub(crate) const SHARED_SUPPORT_DIR: &str = SHARED_SUPPORT;
/// Library folders: CrossOver 27 uses `lib`, 26 and earlier `lib64`.
const LIB_DIRS: [&str; 2] = ["lib", "lib64"];
/// Wine's x86_64 Unix-side libraries, relative to a library folder.
const WINE_UNIX: &str = "wine/x86_64-unix";
/// Wine's arm64 Unix-side libraries, which CrossOver 27's arm64 bottles
/// run; an install without them runs Intel bottles only.
const WINE_ARM64_UNIX: &str = "wine/aarch64-unix";
/// The variable CrossOver's Wine reads the path of GPTK's libd3dshared
/// from, named in the library that loads D3DMetal for a bottle.
pub(crate) const GPTK_HOOK: &[u8] = b"CX_APPLEGPTK_LIBD3DSHARED_PATH";
/// The library of the arm64 Wine that loads D3DMetal for Arm bottles, in
/// CrossOver builds that do; others name no GPTK there.
pub(crate) const ARM_GPTK_HOOK_LIBRARY: &str = "cxcompatdb.so";
/// Wine's folder of one build's Unix side, inside `lib/wine`, with the
/// name of its processor: x86_64, whose ntdll.so every install has, or
/// arm64, which CrossOver 27 adds.
const fn unix_dir(arch: Arch) -> (&'static str, &'static str) {
    match arch {
        Arch::Intel => ("x86_64-unix", "x86_64"),
        Arch::Arm => ("aarch64-unix", "arm64"),
    }
}
/// The Windows side of each build, holding dbghelp.dll and
/// winegstreamer.dll, with the kind of bottle whose games load it: an Arm
/// bottle's x86 games run on the ARM64X DLLs.
const WINDOWS_DIRS: [(&str, &str, Arch); 3] = [
    ("i386-windows", "i386", Arch::Intel),
    ("x86_64-windows", "x86_64", Arch::Intel),
    ("aarch64-windows", "arm64", Arch::Arm),
];
/// Wine's Unix-side library that every process of a Wine runs on, and that
/// three switches of the Game compatibility row edit.
const NTDLL: &str = "ntdll.so";
/// The Windows-side library that reads the loader's path for debuggers.
const DBGHELP: &str = "dbghelp.dll";
/// Folders macOS keeps removed files in until they are deleted: the user's
/// own, and one on every other volume.
const TRASHES: [&str; 2] = [".Trash", ".Trashes"];
/// What names a file of Wine's arm64 build apart from its x86_64 twin.
pub(crate) const ARM64_LABEL: &str = " (arm64)";
/// CrossOver's launcher script, relative to its shared support folder.
const LAUNCHER: &str = "bin/wine";
/// [`LAUNCHER`], for the launcher placed in a made-up bundle.
#[cfg(any(test, feature = "test-support"))]
pub(crate) const LAUNCHER_FILE: &str = LAUNCHER;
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrossOverInstall {
    pub app: PathBuf,
    /// The bundle's name without `.app`, such as `CrossOver Preview`.
    pub name: String,
    /// CFBundleVersion, such as `27.0.0.41303`.
    pub version: String,
    /// Wine's x86_64 Unix libraries (winemac.so, win32u.so).
    pub wine_unix_dir: Option<PathBuf>,
    /// Wine's arm64 Unix libraries, present where the install runs arm64
    /// bottles.
    pub wine_arm64_unix_dir: Option<PathBuf>,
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
    bundles(paths)
        .filter_map(|app| inspect(&app).ok())
        .collect()
}

/// Each folder where CrossOver is looked for by its usual names.
pub(crate) fn bundles(paths: &Paths) -> impl Iterator<Item = PathBuf> + '_ {
    paths
        .applications
        .iter()
        .flat_map(|dir| DEFAULT_BUNDLES.iter().map(move |name| dir.join(name)))
        .filter(|app| app.is_dir())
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
        wine_arm64_unix_dir: lib_dirs
            .iter()
            .map(|d| d.join(WINE_ARM64_UNIX))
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

pub(crate) fn read_plist(path: &Path) -> Option<plist::Value> {
    plist::Value::from_file(path).ok()
}

pub(crate) fn plist_string(info: &plist::Value, key: &str) -> Option<String> {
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
    /// Whether this CrossOver loads D3DMetal in Arm bottles, read from
    /// disk: its arm64 Wine's library names GPTK's variable.
    pub(crate) fn d3dmetal_in_arm(&self) -> bool {
        self.wine_arm64_unix_dir
            .as_ref()
            .and_then(|dir| fs::read(dir.join(ARM_GPTK_HOOK_LIBRARY)).ok())
            .is_some_and(|data| data.windows(GPTK_HOOK.len()).any(|w| w == GPTK_HOOK))
    }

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
        layouts: Vec<Vec<Site>>,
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
            layouts,
            keep,
        }
    }

    /// winemac.so and win32u.so, which every bottle of the install shares:
    /// the x86_64 ones Intel bottles run, then the arm64 ones arm64 bottles
    /// run, where the install has them.
    pub(crate) fn wine_targets(
        &self,
        paths: &Paths,
        identity: &GpuIdentity,
    ) -> Result<Vec<Target>> {
        let x86_64 = self
            .wine_unix_dir
            .clone()
            .unwrap_or_else(|| self.app.join(SHARED_SUPPORT).join("lib").join(WINE_UNIX));
        let earlier = &RunnerKind::CrossOver.earlier(identity);
        let mut targets = Vec::new();
        let dirs = std::iter::once((x86_64, "")).chain(
            self.wine_arm64_unix_dir
                .clone()
                .map(|dir| (dir, ARM64_LABEL)),
        );
        for (dir, arch) in dirs {
            for (name, layouts) in [
                ("winemac.so", sites::winemac_layouts(identity, earlier)?),
                ("win32u.so", vec![sites::win32u(identity, earlier)?]),
            ] {
                let binary = dir.join(name);
                targets.push(self.target(
                    paths,
                    &format!("{name}{arch}"),
                    Files {
                        binary: binary.clone(),
                        companions: vec![],
                    },
                    binary,
                    layouts,
                ));
            }
        }
        Ok(targets)
    }

    /// Wine's folder of builds, `lib/wine` (or `lib64/wine`).
    fn wine_dir(&self) -> PathBuf {
        self.wine_unix_dir
            .as_deref()
            .and_then(Path::parent)
            .map_or_else(
                || self.app.join(SHARED_SUPPORT).join("lib").join("wine"),
                Path::to_path_buf,
            )
    }

    /// Wine's ntdll.so for `arch`, which several switches edit, with where
    /// its original is kept.
    fn ntdll(&self, paths: &Paths, arch: Arch) -> crate::ntdll::Ntdll {
        let (dir, name) = unix_dir(arch);
        let installed = self.wine_dir().join(dir).join(NTDLL);
        crate::ntdll::Ntdll {
            arch,
            label: format!("{NTDLL} ({name})"),
            keep: self.kept(paths, &installed),
            installed,
        }
    }

    /// The files that hide WINELOADER from games: ntdll.so of each Unix
    /// build and dbghelp.dll of each Windows build, the x86_64 ntdll.so
    /// always and the others when present, and the launcher script. No
    /// earlier tool kept originals of them, so only Cuvee's own count.
    pub(crate) fn wineloader_files(&self, paths: &Paths) -> crate::wineloader::Files {
        let shared = self.app.join(SHARED_SUPPORT);
        let wine = self.wine_dir();
        let mut ntdlls = vec![self.ntdll(paths, Arch::Intel)];
        ntdlls.extend(Some(self.ntdll(paths, Arch::Arm)).filter(|n| n.installed.exists()));
        let binaries = WINDOWS_DIRS
            .into_iter()
            .map(|(dir, arch, _)| (wine.join(dir).join(DBGHELP), arch))
            .filter(|(binary, _)| binary.exists())
            .map(|(binary, arch)| Target {
                legacy: vec![],
                ..self.target(
                    paths,
                    &format!("{DBGHELP} ({arch})"),
                    Files {
                        binary: binary.clone(),
                        companions: vec![],
                    },
                    binary,
                    crate::wineloader::dbghelp_layouts(),
                )
            })
            .collect();
        let installed = shared.join(LAUNCHER);
        crate::wineloader::Files {
            ntdlls,
            binaries,
            script: crate::script::Script {
                keep: self.kept(paths, &installed),
                installed,
            },
        }
    }

    /// The folder of Wine's Unix side for `arch`, where the switches that
    /// load Cuvee's library write, installed from `bundled` and
    /// `bundled_d3dmetal`, the app's own copies (see `library::Folder`).
    pub(crate) fn library_folder(
        &self,
        paths: &Paths,
        arch: Arch,
        bundled: Option<PathBuf>,
        bundled_d3dmetal: Option<PathBuf>,
    ) -> crate::library::Folder {
        crate::library::Folder::of(self.ntdll(paths, arch), bundled, bundled_d3dmetal)
    }

    /// The builds of winegstreamer.dll the switch that fixes in-game videos
    /// changes: the x86_64 one always, the others when present. No earlier
    /// tool kept originals of them, so only Cuvee's own count. With them,
    /// the launcher that gets the decoder plugin's line, kept as the other
    /// launcher patches keep it, the plugin, `plugin` being the app's own
    /// copy, and the kinds of bottle the runner has Wine for.
    pub(crate) fn video_decoder_files(
        &self,
        paths: &Paths,
        plugin: Option<PathBuf>,
    ) -> crate::video_decoder::Files {
        use crate::video_decoder::{DLL, Files as Decoder, OtherDll, sites};
        let target = |(dir, arch, _): (&str, &str, Arch), layouts| {
            let binary = self.wine_dir().join(dir).join(DLL);
            let files = Files {
                binary: binary.clone(),
                companions: vec![],
            };
            Target {
                legacy: vec![],
                ..self.target(paths, &format!("{DLL} ({arch})"), files, binary, layouts)
            }
        };
        let launcher = self.launcher_env_files(paths);
        let [i386, x86_64, arm64] = WINDOWS_DIRS;
        // The arm64 DLL holds the code twice, in shapes not read yet.
        let others = [
            OtherDll {
                kind: i386.2,
                target: target(i386, sites::i386()),
            },
            OtherDll {
                kind: arm64.2,
                target: target(arm64, Vec::new()),
            },
        ];
        Decoder {
            x86_64: target(x86_64, sites::x86_64()),
            others: others
                .into_iter()
                .filter(|b| b.target.installed.binary.exists())
                .collect(),
            script: launcher.script,
            plugin: crate::gst_plugin::Plugin::under(&paths.home, plugin),
            wines: launcher.kinds,
        }
    }

    /// The launcher script the patch that starts launcher apps with the
    /// bottle's variables changes, with where its original is kept: the
    /// same as the WINELOADER patch's, so both edit it from one original.
    pub(crate) fn launcher_env_files(&self, paths: &Paths) -> crate::launcher_env::Files {
        let installed = self.app.join(SHARED_SUPPORT).join(LAUNCHER);
        let wines = [
            (Arch::Intel, &self.wine_unix_dir),
            (Arch::Arm, &self.wine_arm64_unix_dir),
        ];
        crate::launcher_env::Files {
            script: crate::script::Script {
                keep: self.kept(paths, &installed),
                installed,
            },
            kinds: wines
                .into_iter()
                .filter(|(_, dir)| dir.is_some())
                .map(|(kind, _)| kind)
                .collect(),
        }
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
        let kind = RunnerKind::CrossOver;
        // 4.0b3, then 3.0, then 4.0b4. No earlier tool is known to have
        // patched 3.0 or 4.0b4, so their layouts take only Cuvee's other
        // cards as earlier forms.
        let own = kind.earlier_own(identity);
        let layouts = vec![
            sites::d3dmetal(identity, &kind.earlier(identity))?,
            sites::d3dmetal_3(identity, &own)?,
            sites::d3dmetal_4b4(identity, &own)?,
        ];
        Ok(self.target(paths, "D3DMetal", installed, framework, layouts))
    }

    /// Blockers for the app or a Windows process of its Wine running, or
    /// for that not being known: the part of [`Self::blockers`] that
    /// changes while the window is open.
    pub(crate) fn running(&self, processes: &dyn ProcessProbe) -> Vec<Blocker> {
        let mut blockers = Vec::new();
        match processes.executables() {
            Ok(running) if !self.own(&running).is_empty() => {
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
        extend_new(&mut blockers, wine_in(processes, &self.app));
        blockers
    }

    /// Those of `executables` that are this install's own programs: its
    /// app, its launchers and the wineserver of each running bottle.
    pub(crate) fn own(&self, executables: &[PathBuf]) -> Vec<PathBuf> {
        executables
            .iter()
            .filter(|exe| exe.starts_with(&self.app))
            .cloned()
            .collect()
    }

    /// Reasons patching this install must not start now.
    pub(crate) fn blockers(
        &self,
        processes: &dyn ProcessProbe,
        targets: &[Target],
    ) -> Vec<Blocker> {
        let mut blockers = self.running(processes);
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
/// below it). A refusal inside an app bundle that macOS's App Management
/// made is reported once per bundle, as that.
pub(crate) fn not_writable(existing: &[PathBuf], created: &[PathBuf]) -> Vec<Blocker> {
    let mut checked: Vec<PathBuf> = Vec::new();
    let mut blockers = Vec::new();
    let mut check = |path: &Path| {
        if !checked.iter().any(|c| c == path) {
            checked.push(path.to_path_buf());
            if let Err(errno) = writable(path) {
                let blocker =
                    match app_management::refusing_bundle(path, errno == rustix::io::Errno::PERM) {
                        Some(app) => Blocker::NeedsAppManagement { app },
                        None => Blocker::NotWritable {
                            path: path.to_path_buf(),
                        },
                    };
                if !blockers.contains(&blocker) {
                    blockers.push(blocker);
                }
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

fn writable(path: &Path) -> std::result::Result<(), rustix::io::Errno> {
    rustix::fs::access(path, rustix::fs::Access::WRITE_OK)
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

/// A Windows process of some Wine. Wine names it by its Windows path, such
/// as `C:\windows\system32\winedevice.exe`, so the runner or bottle it
/// belongs to is told by the files it has open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WineProcess {
    pub pid: u32,
    /// Its file name, such as `winedevice.exe`.
    pub name: String,
    /// Its Windows path as `ps` lists it, such as
    /// `C:\windows\system32\winedevice.exe`.
    pub path: String,
    /// Every file and folder it has open or mapped, its working folder
    /// included.
    pub files: Vec<PathBuf>,
}

impl WineProcess {
    /// Whether it has a file open under `dir`.
    pub fn uses(&self, dir: &Path) -> bool {
        self.files.iter().any(|file| file.starts_with(dir))
    }

    /// Whether the Wine it runs on has been removed, so it was left behind:
    /// every ntdll.so it has open is deleted or in a Trash. Any Wine counts,
    /// one Cuvee does not know too.
    ///
    /// Each process of a Wine loads ntdll.so from that Wine before it takes
    /// the Windows name it is listed by. `lsof` then follows the file to
    /// where it is moved, and goes on naming the last place of a deleted
    /// one. A process with no ntdll.so listed, as one that is ending, or
    /// whose file cannot be looked for, is not taken as left behind.
    pub(crate) fn left_behind(&self) -> bool {
        let mut wines = self
            .files
            .iter()
            .filter(|file| file.file_name().is_some_and(|name| name == NTDLL));
        wines.next().is_some_and(|ntdll| is_removed(ntdll)) && wines.all(|ntdll| is_removed(ntdll))
    }

    /// What to tell someone about it when it was left behind by a runner
    /// since removed.
    pub fn leftover_message(&self) -> String {
        format!(
            "A Wine process from a runner that is no longer installed is still running ({}, pid {}). Force Quit it in Activity Monitor.",
            self.name, self.pid
        )
    }
}

/// What `lsof` begins a character with that it cannot write as it is.
const ESCAPE: u8 = b'\\';

/// Whether `file`, as `lsof` names it, was deleted or lies in a Trash. One
/// that cannot be looked for counts as still there: its folder may not be
/// entered, or its name is not written out.
fn is_removed(file: &Path) -> bool {
    if file.as_os_str().as_encoded_bytes().contains(&ESCAPE) {
        return false;
    }
    file.components()
        .any(|part| TRASHES.iter().any(|trash| part.as_os_str() == *trash))
        || matches!(file.try_exists(), Ok(false))
}

/// What a Force Quit of one leftover Wine process or crash handler came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuitOutcome {
    /// It was signalled and has ended.
    Quit,
    /// It had ended before it could be signalled.
    Gone,
    /// The pid is a process of a Wine that is still installed, or of one
    /// that could not be told, so it was not signalled.
    NotLeftover,
    /// It could not be signalled, or was and is still running. `why` is the
    /// whole sentence.
    Failed { why: String },
    /// It is no longer what it was listed as, so it was not signalled.
    /// `why` is the whole sentence.
    LeftRunning { why: String },
}

/// One pid a Force Quit was asked for, and what came of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuitResult {
    pub pid: u32,
    /// Its file name, such as `winedevice.exe`, when a listing showed it.
    pub name: Option<String>,
    pub outcome: QuitOutcome,
}

impl QuitResult {
    /// The process as a sentence names it: its name and pid, or the pid
    /// alone when no listing showed it.
    pub(crate) fn label(pid: u32, name: Option<&str>) -> String {
        match name {
            Some(name) => format!("{name} (pid {pid})"),
            None => format!("pid {pid}"),
        }
    }

    /// What to tell someone about it.
    pub fn message(&self) -> String {
        let label = QuitResult::label(self.pid, self.name.as_deref());
        match &self.outcome {
            QuitOutcome::Quit => format!("{label} has ended."),
            QuitOutcome::Gone => format!("{label} had already ended."),
            QuitOutcome::NotLeftover => format!(
                "pid {} is no longer a leftover Wine process, so it was left running.",
                self.pid
            ),
            QuitOutcome::Failed { why } | QuitOutcome::LeftRunning { why } => why.clone(),
        }
    }
}

/// Lists running processes, so patching can refuse while a runner or a
/// bottle is in use, and ends leftover Wine processes and crash handlers
/// when asked.
/// Injectable so tests decide what runs and no test signals a real process.
pub trait ProcessProbe: Send + Sync {
    fn executables(&self) -> std::result::Result<Vec<PathBuf>, String>;

    /// The Windows processes running, each with the files it has open.
    fn wine_processes(&self) -> std::result::Result<Vec<WineProcess>, String>;

    /// Ends process `pid` at once, as Activity Monitor's Force Quit does.
    fn force_quit(&self, pid: u32) -> std::result::Result<(), String>;

    /// Every process of the user, each with the files it has open, whatever
    /// program it is. A probe that cannot tell says so, and then no crash
    /// handler is offered.
    fn open_files(&self) -> std::result::Result<OpenFiles, String> {
        Err("the open files of every process cannot be listed here".into())
    }
}

/// The files each process has open, by pid.
pub type OpenFiles = std::collections::BTreeMap<u32, Vec<PathBuf>>;

/// `inner`, asked at most once for each list: every runner of one check
/// sees the same processes, and `ps` and `lsof` run once for all of them.
pub(crate) struct ReadOnce<'a> {
    inner: &'a dyn ProcessProbe,
    executables: OnceLock<std::result::Result<Vec<PathBuf>, String>>,
    wine_processes: OnceLock<std::result::Result<Vec<WineProcess>, String>>,
    open_files: OnceLock<std::result::Result<OpenFiles, String>>,
}

impl<'a> ReadOnce<'a> {
    pub(crate) fn new(inner: &'a dyn ProcessProbe) -> ReadOnce<'a> {
        ReadOnce {
            inner,
            executables: OnceLock::new(),
            wine_processes: OnceLock::new(),
            open_files: OnceLock::new(),
        }
    }
}

impl ProcessProbe for ReadOnce<'_> {
    fn executables(&self) -> std::result::Result<Vec<PathBuf>, String> {
        self.executables
            .get_or_init(|| self.inner.executables())
            .clone()
    }

    fn wine_processes(&self) -> std::result::Result<Vec<WineProcess>, String> {
        self.wine_processes
            .get_or_init(|| self.inner.wine_processes())
            .clone()
    }

    fn force_quit(&self, pid: u32) -> std::result::Result<(), String> {
        self.inner.force_quit(pid)
    }

    fn open_files(&self) -> std::result::Result<OpenFiles, String> {
        self.open_files
            .get_or_init(|| self.inner.open_files())
            .clone()
    }
}

/// Adds each of `more` not in `blockers` yet: ps failing for both checks of
/// one folder is one reason, not two.
pub(crate) fn extend_new(blockers: &mut Vec<Blocker>, more: Vec<Blocker>) {
    for blocker in more {
        if !blockers.contains(&blocker) {
            blockers.push(blocker);
        }
    }
}

/// A blocker for each Windows process with a file open under `dir`, or one
/// saying the processes could not be listed.
pub(crate) fn wine_in(processes: &dyn ProcessProbe, dir: &Path) -> Vec<Blocker> {
    match processes.wine_processes() {
        Ok(found) => found
            .into_iter()
            .filter(|process| process.uses(dir))
            .map(|process| Blocker::InUse {
                app: dir.to_path_buf(),
                pid: process.pid,
                name: process.name,
            })
            .collect(),
        Err(why) => vec![Blocker::CannotCheckRunning {
            app: dir.to_path_buf(),
            why,
        }],
    }
}

/// `(pid, path, name)` of each Windows process in `ps -o pid=,comm=`
/// output: a `comm` that starts with a drive letter and `:\`.
fn windows_processes(ps: &str) -> Vec<(u32, String, String)> {
    ps.lines()
        .filter_map(|line| {
            let (pid, comm) = line.trim_start().split_once(char::is_whitespace)?;
            let comm = comm.trim();
            let mut chars = comm.chars();
            let drive = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
                && chars.next() == Some(':')
                && chars.next() == Some('\\');
            let name = comm.rsplit('\\').next()?;
            if !drive || name.is_empty() {
                return None;
            }
            Some((pid.parse().ok()?, comm.to_owned(), name.to_owned()))
        })
        .collect()
}

/// The absolute paths each process has open, from `lsof -F pn` output: a
/// `p<pid>` line, then an `n<name>` line per file.
fn open_files(lsof: &str) -> OpenFiles {
    let mut files = std::collections::BTreeMap::new();
    let mut pid = None;
    for line in lsof.lines() {
        if let Some(number) = line.strip_prefix('p') {
            pid = number.parse::<u32>().ok();
        } else if let (Some(pid), Some(name)) = (pid, line.strip_prefix('n'))
            && name.starts_with('/')
        {
            files
                .entry(pid)
                .or_insert_with(Vec::new)
                .push(PathBuf::from(name));
        }
    }
    files
}

/// [`ProcessProbe`] backed by `ps`. CrossOver's app and the wineserver of
/// any running bottle show with their path inside the bundle; a Windows
/// process shows by its Windows path, so `lsof` lists the files it has
/// open.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Ps;

impl ProcessProbe for Ps {
    fn executables(&self) -> std::result::Result<Vec<PathBuf>, String> {
        let output = crate::fsx::command_listing_processes(crate::fsx::PS)
            .and_then(|mut ps| ps.args(["-axww", "-o", "comm="]).output())
            .map_err(|e| format!("ps could not be started: {e}"))?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
        }
        Ok(String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(|l| PathBuf::from(l.trim()))
            .collect())
    }

    fn wine_processes(&self) -> std::result::Result<Vec<WineProcess>, String> {
        listed_wine_processes(
            || {
                crate::fsx::command_listing_processes(crate::fsx::PS)
                    .and_then(|mut ps| ps.args(["-axww", "-o", "pid=,comm="]).output())
                    .map_err(|e| format!("ps could not be started: {e}"))
            },
            |pids| {
                crate::fsx::command_listing_processes(crate::fsx::LSOF)
                    .and_then(|mut lsof| lsof.args(["-n", "-P", "-F", "pn", "-p", pids]).output())
                    .map_err(|e| format!("lsof could not be started: {e}"))
            },
        )
    }

    fn open_files(&self) -> std::result::Result<OpenFiles, String> {
        let uid = rustix::process::getuid().as_raw().to_string();
        listed_open_files(
            crate::fsx::command_listing_processes(crate::fsx::LSOF)
                .and_then(|mut lsof| lsof.args(["-n", "-P", "-F", "pn", "-u", &uid]).output())
                .map_err(|e| format!("lsof could not be started: {e}")),
        )
    }

    fn force_quit(&self, pid: u32) -> std::result::Result<(), String> {
        signalled(
            crate::fsx::command_ending_processes(crate::fsx::KILL)
                .and_then(|mut kill| kill.args(["-KILL", &pid.to_string()]).output())
                .map_err(|e| format!("kill could not be started: {e}")),
        )
    }
}

/// Whether `kill` delivered its signal: it exits 0 only when it did, and
/// says why not on stderr.
fn signalled(output: std::result::Result<Output, String>) -> std::result::Result<(), String> {
    let output = output?;
    if output.status.success() {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    if why.is_empty() {
        Err(format!("kill failed ({})", output.status))
    } else {
        Err(why)
    }
}

/// The files `lsof` lists for each process. Only a listing that ran to its
/// end counts: one cut short may leave out the process that matters.
fn listed_open_files(
    output: std::result::Result<Output, String>,
) -> std::result::Result<OpenFiles, String> {
    Ok(open_files(&listed("lsof", output?)?))
}

/// The Windows processes `ps` lists, each with the files `lsof`, given
/// their pids joined by commas, lists for it.
///
/// `lsof` fails when a process it is asked about has ended, so after a
/// failure `ps` is asked again: a process it no longer lists has ended and
/// is left out. A process still running always has files `lsof` can list,
/// so one it still lists that `lsof` printed nothing for was not read, and
/// the listing fails rather than read as fewer processes.
fn listed_wine_processes(
    ps: impl Fn() -> std::result::Result<Output, String>,
    lsof: impl FnOnce(&str) -> std::result::Result<Output, String>,
) -> std::result::Result<Vec<WineProcess>, String> {
    let mut found = windows_processes(&listed("ps", ps()?)?);
    if found.is_empty() {
        return Ok(Vec::new());
    }
    let pids: Vec<String> = found.iter().map(|(pid, ..)| pid.to_string()).collect();
    let output = lsof(&pids.join(","))?;
    let mut files = open_files(&String::from_utf8_lossy(&output.stdout));
    if !output.status.success() {
        let running: std::collections::BTreeSet<u32> = windows_processes(&listed("ps", ps()?)?)
            .into_iter()
            .map(|(pid, ..)| pid)
            .collect();
        found.retain(|(pid, ..)| running.contains(pid));
        if found.iter().any(|(pid, ..)| !files.contains_key(pid)) {
            return Err(failure("lsof", &output));
        }
    }
    Ok(found
        .into_iter()
        .map(|(pid, path, name)| WineProcess {
            pid,
            name,
            path,
            files: files.remove(&pid).unwrap_or_default(),
        })
        .collect())
}

/// What `program` printed, when it ran to its end.
fn listed(program: &str, output: Output) -> std::result::Result<String, String> {
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(failure(program, &output))
    }
}

/// Why `program` failed: what it said, or its exit status when it said
/// nothing.
fn failure(program: &str, output: &Output) -> String {
    let why = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    if why.is_empty() {
        format!("{program} failed ({})", output.status)
    } else {
        why
    }
}

/// Made-up CrossOver bundles.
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
    use crate::fsx::fs;
    use std::path::Path;

    use crate::macho::testing::image;
    use crate::patch::testing::VENDOR;
    use crate::sites::testing::{win32u_data, winemac_text};

    /// A probe listing no executables and these Windows processes, or
    /// failing to list them.
    pub(crate) struct WineRunning(pub std::result::Result<Vec<super::WineProcess>, String>);

    impl super::ProcessProbe for WineRunning {
        fn executables(&self) -> std::result::Result<Vec<std::path::PathBuf>, String> {
            Ok(Vec::new())
        }

        fn wine_processes(&self) -> std::result::Result<Vec<super::WineProcess>, String> {
            self.0.clone()
        }

        fn force_quit(&self, pid: u32) -> std::result::Result<(), String> {
            Err(format!("no test of this probe quits pid {pid}"))
        }
    }

    /// A leftover winedevice.exe with `files` open.
    pub(crate) fn winedevice(pid: u32, files: &[&Path]) -> super::WineProcess {
        super::WineProcess {
            pid,
            name: "winedevice.exe".into(),
            path: r"C:\windows\system32\winedevice.exe".into(),
            files: files.iter().map(|f| f.to_path_buf()).collect(),
        }
    }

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

    /// Gives the bundle at `app` CrossOver 27's arm64 Wine, a build the
    /// engine knows; returns its folder.
    pub(crate) fn with_arm64_wine(app: &Path) -> std::path::PathBuf {
        use crate::macho::{CPU_TYPE_ARM64, testing::for_cpu};
        use crate::sites::testing::winemac_arm64_text;
        let unix = app.join("Contents/SharedSupport/CrossOver/lib/wine/aarch64-unix");
        fs::create_dir_all(&unix).unwrap();
        let arm64 = |text: &[u8]| for_cpu(image(text, VENDOR), CPU_TYPE_ARM64);
        fs::write(unix.join("winemac.so"), arm64(&winemac_arm64_text(0))).unwrap();
        fs::write(unix.join("win32u.so"), arm64(&win32u_data())).unwrap();
        unix
    }
}

mod sample;

#[cfg(test)]
pub(crate) use sample::CANNOT_END;
pub(crate) use sample::SampleProcesses;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use sample::{PROCESSES_FILE, Running, testing as sample_testing};

#[cfg(test)]
mod tests;

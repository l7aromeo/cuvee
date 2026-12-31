//! The sample disks: made-up runners, bottles and kept files that sample
//! mode's engine reads as it reads a Mac. `xtask sample-disk` builds one
//! per scenario; the tests here read each with the engine.
//!
//! A disk is built in three passes. The vendor's files are written first,
//! from the same made-up builders the engine's tests use, and every Mach-O
//! among them is signed ad hoc with codesign, as macOS requires of the
//! real ones. Then the engine itself, confined to the disk and offline,
//! makes what Cuvee would have made: patched files, kept originals and
//! installed builds. Last come the marks a run leaves no trace of, such as
//! a bundle never opened. Nothing is written outside the disk.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use crate::crossover::{PROCESSES_FILE, Running, WineProcess, sample_testing};
use crate::dxmt::nvapi::testing::Dll;
use crate::dxmt::payload::testing::{write_32, write_64, write_arm64};
use crate::dxmt::payload::{
    AARCH64_UNIX, AARCH64_WINDOWS, I386_WINDOWS, X86_64_UNIX, X86_64_WINDOWS,
};
use crate::games_see::testing::{
    CrossOverAt, crossover_sites, last_other, placeholder, put, put_some, system32, unknown_build,
};
use crate::github::testing::{
    ARTIFACT_ARM64, ARTIFACT_X86, ARTIFACT_X86_64, answer_at, commit_archive_at, release_archive_at,
};
use crate::github::{DxmtBuild, DxmtCommitBuild, DxmtRelease, ReleaseAsset, RunArtifact};
use crate::gptk::install::testing::{DLSS, Gptk};
use crate::jobs::{CancelToken, JobSink, TargetOutcome};
use crate::macho::testing::{image, unsigned};
use crate::macho::{CPU_TYPE_ARM64, FAT_MAGIC, MH_MAGIC_64};
use crate::patch::testing::VENDOR;
use crate::patch::{Codesign, Signer};
use crate::paths::{Paths, SAMPLE_MARK, SAMPLE_MARKER};
use crate::sample_launch::SAMPLE_LOCKS;
use crate::signing::testing::foreign_identity;
use crate::sites::testing::{D3dmetalBuild, d3dmetal_image, win32u_data, winemac_text};
use crate::{
    Arch, Card, Engine, RunnerKind, ShaderCacheSize, digest, library, rosetta_cpu, sites,
    video_decoder, wineloader,
};

/// Every scenario a disk is built for, by the name `--sample=` takes.
pub const SCENARIOS: [&str; 35] = [
    "typical",
    "fresh",
    "allStates",
    "nvapiLeftAsIs",
    "nvapiNoCard",
    "unsupportedBuild",
    "bottlesWaiting",
    "dxmtUnlisted",
    "putBack",
    "putBackWaiting",
    "empty",
    "noBottles",
    "noDXMTBottle",
    "yaaglOnly",
    "offline",
    "dxmtD3D12",
    "dxmtFromMain",
    "dxmtSameCode",
    "twoCrossOvers",
    "armBottles",
    "cpuNotSigned",
    "videoNotSigned",
    "videoEarlier",
    "shaderLimitGone",
    "shaderIntelOnly",
    "shaderNotInArm",
    "shaderNoRosetta",
    "shaderLowSpace",
    "crashHandlers",
    "rayTracingNeedsGptk",
    "rayTracingD3DMetalReplaced",
    "rayTracingIntelOnly",
    "frameGenerationEarlier",
    "frameGenerationNoRelease",
    "everythingOn",
];

/// The file among the sample disks that a build of them holds an
/// exclusive lock on, from removing a disk to the end of its build, so two
/// builds never work on the disks at once. Its name starts with no process
/// id, so the tests' sweep of that folder leaves it alone.
pub const BUILD_LOCK: &str = ".build.lock";

/// Where [`BUILD_LOCK`] is: `$TMPDIR/cuvee-tests/sample/.build.lock`.
pub fn build_lock() -> PathBuf {
    crate::paths::sample_disks().join(BUILD_LOCK)
}

/// Builds the disk of `scenario` at `root`, a folder in
/// `$TMPDIR/cuvee-tests/sample` that does not exist yet or is empty.
/// Confines this process's writes to `root` for good, as sample mode does:
/// one process builds one disk.
pub fn build(scenario: &str, root: &Path) -> Result<(), String> {
    let make: fn(&Disk) = match scenario {
        "typical" => typical,
        "fresh" => fresh,
        "allStates" => all_states,
        "nvapiLeftAsIs" => nvapi_left_as_is,
        "nvapiNoCard" => nvapi_no_card,
        "unsupportedBuild" => unsupported_build,
        "bottlesWaiting" => bottles_waiting::bottles_waiting,
        "dxmtUnlisted" => dxmt_unlisted::dxmt_unlisted,
        "putBack" => put_back::put_back,
        "putBackWaiting" => put_back::put_back_waiting,
        "empty" => without_crossover::empty,
        "noBottles" => variants::no_bottles,
        "noDXMTBottle" => variants::no_dxmt_bottle,
        "yaaglOnly" => without_crossover::yaagl_only,
        "offline" => variants::offline,
        "dxmtD3D12" => variants::dxmt_d3d12,
        "dxmtFromMain" => variants::dxmt_from_main,
        "dxmtSameCode" => variants::dxmt_same_code,
        "twoCrossOvers" => variants::two_crossovers,
        "armBottles" => arm_bottles::arm_bottles,
        "cpuNotSigned" => variants::cpu_not_signed,
        "videoNotSigned" => variants::video_not_signed,
        "videoEarlier" => variants::video_earlier,
        "shaderLimitGone" => shaders::limit_gone,
        "shaderIntelOnly" => shaders::intel_only,
        "shaderNotInArm" => shaders::not_in_arm,
        "shaderNoRosetta" => shaders::no_rosetta,
        "shaderLowSpace" => shaders::low_space,
        "crashHandlers" => crash_handlers::crash_handlers,
        "rayTracingNeedsGptk" => ray_tracing::needs_gptk,
        "rayTracingD3DMetalReplaced" => ray_tracing::d3dmetal_replaced,
        "rayTracingIntelOnly" => ray_tracing::intel_only,
        "frameGenerationEarlier" => ray_tracing::frame_generation_earlier,
        "frameGenerationNoRelease" => ray_tracing::frame_generation_no_release,
        "everythingOn" => everything_on::everything_on,
        _ => {
            return Err(format!(
                "no sample scenario is called {scenario}; there are {}",
                SCENARIOS.join(", ")
            ));
        }
    };
    let disk = Disk::new(root)?;
    make(&disk);
    disk.hand_picked_edition();
    disk.declare_locks();
    if !disk.offline.get() {
        disk.list_on_github();
    }
    Ok(())
}

/// Takes away the disk at `root`, its locked folders and files included.
/// Refused unless `root` holds the sample disk's marker, so no other
/// folder is ever removed.
pub fn remove(root: &Path) -> Result<(), String> {
    let marker = root.join(SAMPLE_MARKER);
    if std::fs::read(&marker).ok().as_deref() != Some(SAMPLE_MARK.as_bytes()) {
        return Err(format!(
            "{} holds no sample disk's marker, so it is left alone",
            root.display()
        ));
    }
    unlock(root);
    std::fs::remove_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))
}

/// Gives the owner read, write and search on `path` and every folder below
/// it, so the whole tree can be removed: a file goes with its folder,
/// whatever its own permissions. A link is never followed, since what it
/// leads to may be elsewhere.
fn unlock(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_symlink()) {
        return;
    }
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(UNLOCKED_DIR));
    for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
        unlock(&entry.path());
    }
}

/// The CrossOver bundles a Mac has, by the names the engine looks for.
const CROSSOVER: &str = "CrossOver";
const CROSSOVER_PREVIEW: &str = "CrossOver Preview";
/// CrossOver versions as their Info.plist states them: the Preview that
/// ships D3DMetal 4.0b3, the one that ships 4.0b4, the release Cuvee
/// supports, and a later build whose Wine Cuvee does not know.
const PREVIEW_VERSION: &str = "27.0.0.41303";
const PREVIEW_4B4_VERSION: &str = "27.0.0.41428";
const RELEASE_VERSION: &str = "26.3.0.39832";
const LATER_VERSION: &str = "27.1.0.41720";
/// Wine's versions in those builds, and in Yaagl's.
const PREVIEW_WINE: &str = "11.21";
const RELEASE_WINE: &str = "11.0";
const LATER_WINE: &str = "11.24";
const YAAGL_WINE: &str = "11.8";
/// D3DMetal's versions, as its framework's Info.plist states them.
const D3DMETAL_4B3: &str = "4.0b3";
const D3DMETAL_4B4: &str = "4.0b4";
const D3DMETAL_3: &str = "3.0";
/// D3DMetal's framework in a GPTK folder, its binary's name, and what its
/// Info.plist says of it.
const D3DMETAL_FRAMEWORK: &str = "external/D3DMetal.framework";
const D3DMETAL: &str = "D3DMetal";
const D3DMETAL_ID: &str = "com.apple.D3DMetal";
const FRAMEWORK_TYPE: &str = "FMWK";
/// The GPTK folders, current and fallback.
const APPLE_GPTK: &str = "apple_gptk";
const APPLE_GPTK3: &str = "apple_gptk3";
/// Yaagl's editions, each a data folder and a launcher app of one name.
const YAAGL_OS: &str = "Yaagl OS";
const YAAGL_ZZZ: &str = "Yaagl ZZZ OS";
const YAAGL_HSR: &str = "Yaagl HSR";
/// A Yaagl edition's data folder outside the folders Cuvee looks in,
/// relative to the disk's home: `--sample-hand-picked` adds it as Add
/// Runner would. SampleWorld.handPickedPath names the same folder.
const HAND_PICKED_EDITION: &str = "Games/Yaagl Elsewhere";
/// The Wine build Yaagl's editions run, as the launcher names it.
const YAAGL_WINE_TAG: &str = "11.8-dxmt-signed-experimental";
/// A bottle's settings and the lines choosing its graphics backend.
const BOTTLE_CONF: &str = "cxbottle.conf";
/// A bottle's user registry, which Wine writes when it makes the bottle
/// and Cuvee adds its root to so the bottle trusts Cuvee's signature.
const USER_REG: &str = "user.reg";
/// What Wine first writes there.
const BOTTLE_USER_REG: &str = "WINE REGISTRY Version 2
;; All keys relative to REGISTRY\\\\User\\\\S-1-5-21-0-0-0-1000

#arch=win64

[Environment] 1794223111
\"TEMP\"=\"C:\\\\temp\"
";
/// What a bottle's settings name an Intel bottle's processor.
const INTEL_WINE_ARCH: &str = "win64";
const D3DMETAL_ENV: &str = "\"CX_GRAPHICS_BACKEND\" = \"d3dmetal\"\n";
const DXMT_ENV: &str = "\"CX_GRAPHICS_BACKEND\" = \"dxmt\"\n";
const WINED3D_ENV: &str = "\"CX_GRAPHICS_BACKEND\" = \"wined3d\"\n";
/// DXMT's NVIDIA switch, on.
const NVEXT_ENV: &str = "\"DXMT_ENABLE_NVEXT\" = \"1\"\n";
/// D3DMetal's identity of the bottle's own: a device and a name no card
/// Cuvee offers has.
const OWN_DEVICE_ENV: &str =
    "\"D3DM_DEVICE_ID\" = \"0x1234\"\n\"D3DM_DEVICE_DESCRIPTION\" = \"Made-up GPU\"\n";
/// One of the two settings D3DMetal's identity takes, alone.
const DEVICE_ALONE_ENV: &str = "\"D3DM_DEVICE_ID\" = \"0x2684\"\n";
/// What macOS writes on a downloaded bundle never opened: flags without
/// the user-approved bit, a time and the app that downloaded it.
const QUARANTINED: &[u8] = b"0081;00000000;Safari;";
const QUARANTINE_ATTR: &str = "com.apple.quarantine";
/// Code in which no site of winemac.so is found, all no-ops: a Wine build
/// Cuvee does not know.
const UNKNOWN_CODE: [u8; 128] = [0x90; 128];
/// The entry a later Wine's ntdll.so holds where CrossOver's names
/// WINELOADER: a build whose table Cuvee does not know.
const LATER_LOADER_ENTRY: &[u8] = b"WINELOADERPATH";
/// What someone else left where Cuvee's library would go.
const NOT_A_LIBRARY: &[u8] = b"not Cuvee's library\n";
/// What a folder is given back before the disk is taken away.
const UNLOCKED_DIR: u32 = 0o755;
/// Read and search only, so writing into a folder fails.
const READ_ONLY_DIR: u32 = 0o555;
/// Read only.
const READ_ONLY_FILE: u32 = 0o444;
/// Nothing for anyone, so reading fails.
const UNREADABLE_FILE: u32 = 0o000;
/// The DXMT release Cuvee installs on the disks: its tag, archive and the
/// date GitHub gives it.
const DXMT_TAG: &str = "v0.80";
/// A DXMT release as GitHub lists it: the tag, when it was published, the
/// commit it was made from and GitHub's id of its archive, which any number
/// does for.
type ListedRelease = (&'static str, &'static str, &'static str, u64);
/// The releases GitHub lists for DXMT on every disk, newest first. The
/// first is [`DXMT_TAG`], the one disks keep.
const DXMT_RELEASES: [ListedRelease; 3] = [
    (
        DXMT_TAG,
        "2026-04-23T10:52:06Z",
        "589adb70c4e2f1a3b5d6978801f2e3c4d5a6b7c8",
        300,
    ),
    (
        "v0.74",
        "2026-02-10T09:12:44Z",
        "cc59982e7d1b0a4f3c6e5d8b9a7f0c1e2d3b4a5f",
        301,
    ),
    (
        "v0.71",
        "2025-12-02T15:03:27Z",
        "71c0de4b8a9f7e6d5c3b2a1f0e9d8c7b6a5f4e3d",
        302,
    ),
];
/// The release DXMT made of the newest of [`DXMT_MAIN_BUILDS`], listed
/// first on a disk where it did.
const DXMT_RELEASE_OF_MAIN: ListedRelease =
    ("v0.81", "2026-12-01T08:16:17Z", DXMT_MAIN_BUILDS[0].0, 303);
/// Two device drivers a removed CrossOver left running in the D3DMetal
/// bottle, as on the developer Mac, by their made-up pids.
const LEFTOVER_DRIVERS: [u32; 2] = [102_535, 192_902];
/// A leftover a Force Quit cannot end, beside one it can.
const STUCK_LEFTOVER: u32 = 103_310;
/// A closed game's crash handler left beside the running CrossOver.
const ALL_STATES_HANDLER: u32 = 104_031;
/// The CrossOver the leftovers came from, no longer on the disk.
const REMOVED_CROSSOVER: &str = "CrossOver 25";
/// The last commits on DXMT's `main` whose builds GitHub lists on every
/// disk, newest first: the commit, its title, when its CI run started and
/// the run's id.
pub(crate) const DXMT_MAIN_BUILDS: [(&str, &str, &str, u64); 3] = [
    (
        "f0f9000c3a41d2be97f0e8a6d1c5b4a3e2f10987",
        "d3d11: handle typeless depth formats in CopyResource",
        "2026-11-30T06:58:10Z",
        19_820_001,
    ),
    (
        "9b2e41a7d0c3f5e6b8a9c1d2e3f405162738495a",
        "winemetal: fix leak of command buffers on device loss",
        "2026-11-27T11:40:02Z",
        19_760_412,
    ),
    (
        "c47d8e2f1a0b9c8d7e6f5a4b3c2d1e0f9a8b7c6d",
        "nvext: report driver version from NVAPI query",
        "2026-11-24T18:21:55Z",
        19_702_377,
    ),
];
/// The one build of [`DXMT_MAIN_BUILDS`] whose run built no Arm side, as
/// DXMT's runs before it did, so it is offered for Intel bottles only.
pub(crate) const DXMT_MAIN_BUILD_INTEL_ONLY: &str = DXMT_MAIN_BUILDS[2].0;
/// The folder a main build's CI artifact zips, as meson installs it.
const ARTIFACT_ROOT: &str = "install";
/// When DXMT's own copies of the listed main builds expire, as GitHub
/// writes it. Builds install from the mirror's copies, which stay, so
/// nothing decides or shows anything by this date: a disk built after it
/// shows the same.
const MAIN_ARTIFACTS_EXPIRE: &str = "2027-02-28T06:58:10Z";

/// A sample disk being built.
struct Disk {
    root: PathBuf,
    paths: Paths,
    /// Where the build keeps what it makes on the way; taken away at the
    /// end.
    scratch: PathBuf,
    /// The DXMT release this disk keeps in Downloads, which GitHub lists
    /// in place of a shipped [`DXMT_TAG`].
    kept_release: RefCell<Option<DxmtRelease>>,
    /// Commits of [`DXMT_MAIN_BUILDS`] GitHub no longer lists on this
    /// disk.
    unlisted: RefCell<Vec<&'static str>>,
    /// Whether GitHub lists [`DXMT_RELEASE_OF_MAIN`] on this disk.
    main_released: Cell<bool>,
    /// The main builds' CI artifacts, made once so that what a disk keeps
    /// is what GitHub lists on it.
    main_artifacts: RefCell<Option<MainArtifacts>>,
    /// Whether GitHub answers nothing on this disk, as when offline.
    offline: Cell<bool>,
    /// The permissions opening the disk sets, in order: each a path below
    /// the root and its mode.
    locks: RefCell<Vec<(PathBuf, u32)>>,
}

impl Disk {
    fn new(root: &Path) -> Result<Disk, String> {
        std::fs::create_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))?;
        let empty = std::fs::read_dir(root)
            .map_err(|e| format!("{}: {e}", root.display()))?
            .next()
            .is_none();
        if !empty {
            return Err(format!("{} is not empty", root.display()));
        }
        std::fs::write(root.join(SAMPLE_MARKER), SAMPLE_MARK)
            .map_err(|e| format!("{}: {e}", root.display()))?;
        let libraries = Arch::ALL
            .map(|arch| {
                (
                    crate::engine::sample_library(arch),
                    library::testing::current(arch),
                )
            })
            .into_iter()
            .chain([
                (
                    crate::engine::SAMPLE_D3DMETAL_LIBRARY,
                    unsigned(&library::testing::d3dmetal()),
                ),
                (
                    crate::engine::SAMPLE_GST_PLUGIN,
                    crate::gst_plugin::testing::current(),
                ),
            ]);
        for (place, data) in libraries {
            let file = root.join(place);
            std::fs::create_dir_all(file.parent().unwrap_or(root))
                .and_then(|()| std::fs::write(&file, data))
                .map_err(|e| format!("{}: {e}", file.display()))?;
        }
        let paths = Paths::sample(root).map_err(|e| e.to_string())?;
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let scratch = root.join(".building");
        Ok(Disk {
            root,
            paths,
            scratch,
            kept_release: RefCell::new(None),
            unlisted: RefCell::new(Vec::new()),
            main_released: Cell::new(false),
            main_artifacts: RefCell::new(None),
            offline: Cell::new(false),
            locks: RefCell::new(Vec::new()),
        })
    }

    /// `data` at `path`, making its folders; `path` is on the disk.
    fn write(&self, path: &Path, data: &[u8]) {
        assert!(
            path.starts_with(&self.root),
            "{} is not on the disk",
            path.display()
        );
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, data).unwrap();
    }

    fn app(&self, name: &str) -> PathBuf {
        self.paths.applications[0].join(format!("{name}.app"))
    }

    fn bottle(&self, name: &str) -> PathBuf {
        self.paths.bottle_dir.join(name)
    }

    fn yaagl(&self, name: &str) -> PathBuf {
        self.paths.application_support.join(name)
    }

    /// A CrossOver bundle as its vendor ships it.
    fn crossover(&self, spec: &CrossOverSpec) -> PathBuf {
        let app = self.app(spec.name);
        let mut info = plist::Dictionary::new();
        info.insert(
            "CFBundleIdentifier".into(),
            "com.codeweavers.CrossOver".into(),
        );
        info.insert("CFBundleVersion".into(), spec.version.into());
        let mut plist = Vec::new();
        plist::Value::Dictionary(info)
            .to_writer_xml(&mut plist)
            .unwrap();
        self.write(&app.join("Contents/Info.plist"), &plist);
        let at = CrossOverAt(&app);
        let (winemac, win32u) = if spec.known_wine {
            (winemac_text(), win32u_data())
        } else {
            (UNKNOWN_CODE.to_vec(), win32u_data())
        };
        self.write(&at.unix("winemac.so"), &image(&winemac, VENDOR));
        self.write(&at.unix("win32u.so"), &image(&win32u, VENDOR));
        let entry = if spec.known_wine {
            wineloader::testing::SHIPPED
        } else {
            LATER_LOADER_ENTRY
        };
        let code = if spec.known_wine {
            rosetta_cpu::sites::testing::text(&crate::ntdll::testing::layout_27())
        } else {
            UNKNOWN_CODE.to_vec()
        };
        self.write(
            &at.unix("ntdll.so"),
            &crossover_ntdll(spec.wine, entry, &code),
        );
        if spec.known_wine {
            video_decoder::testing::put_in(&app, false);
        } else {
            let unknown = video_decoder::testing::unknown(crate::pe::testing::AMD64);
            video_decoder::testing::put(&app, X86_64_WINDOWS, &unknown);
        }
        crate::gst_plugin::testing::put_launcher(&app);
        for (folder, d3dmetal) in spec.gptk {
            self.gptk(&at.lib().join(folder), d3dmetal);
        }
        if let Some(nvapi) = &spec.dxmt {
            self.vendor_dxmt(&at.lib().join("dxmt"), nvapi);
        }
        app
    }

    /// Gives the CrossOver at `app` CrossOver 27's arm64 Wine, its ntdll.so
    /// with `room` bytes for load commands, or with plenty.
    fn arm_wine(&self, app: &Path, room: Option<usize>) {
        let unix = crate::crossover::testing::with_arm64_wine(app);
        let ntdll = crate::macho::testing::for_cpu(
            crossover_ntdll(PREVIEW_WINE, wineloader::testing::SHIPPED, &UNKNOWN_CODE),
            CPU_TYPE_ARM64,
        );
        let ntdll = match room {
            Some(room) => crate::ntdll::testing::with_room(&ntdll, room),
            None => ntdll,
        };
        self.write(&unix.join("ntdll.so"), &ntdll);
    }

    /// A GPTK folder as CrossOver ships it, its D3DMetal `d3dmetal` in a
    /// framework codesign signs as a bundle, as the engine does.
    fn gptk(&self, dir: &Path, d3dmetal: &D3dmetal) {
        let tree = shipped_gptk(d3dmetal);
        std::fs::create_dir_all(dir).unwrap();
        tree.write(dir);
        let framework = dir.join(D3DMETAL_FRAMEWORK);
        // codesign writes the framework's own when it signs it.
        std::fs::remove_dir_all(framework.join("Versions/A/_CodeSignature")).unwrap();
        let mut info = plist::Dictionary::new();
        for (key, value) in [
            ("CFBundleExecutable", D3DMETAL),
            ("CFBundleIdentifier", D3DMETAL_ID),
            ("CFBundlePackageType", FRAMEWORK_TYPE),
            ("CFBundleShortVersionString", d3dmetal.version()),
        ] {
            info.insert(key.into(), value.into());
        }
        let mut plist = Vec::new();
        plist::Value::Dictionary(info)
            .to_writer_xml(&mut plist)
            .unwrap();
        self.write(&framework.join("Versions/A/Resources/Info.plist"), &plist);
        std::os::unix::fs::symlink("Versions/Current/Resources", framework.join("Resources"))
            .unwrap();
    }

    /// A DXMT folder as a runner's vendor ships it, its NVAPI `nvapi`.
    fn vendor_dxmt(&self, dir: &Path, nvapi: &Dll) {
        write_64(dir, false);
        write_32(dir);
        self.write(
            &dir.join(X86_64_WINDOWS).join("nvapi64.dll"),
            &nvapi.bytes(),
        );
        self.write(&dir.join(X86_64_UNIX).join("winemetal.so"), &winemetal());
    }

    /// A Yaagl edition as its launcher sets it up, running DXMT when `dxmt`
    /// and D3DMetal otherwise.
    fn yaagl_edition(&self, name: &str, dxmt: bool) -> PathBuf {
        let data = self.yaagl(name);
        self.yaagl_data(&data);
        let backend = if dxmt { "dxmt" } else { "d3dmetal" };
        self.write(
            &self.app(name).join(crate::yaagl::launcher::RESOURCES),
            format!("var w=[{{id:\"{YAAGL_WINE_TAG}\",renderBackend:\"{backend}\"}}];").as_bytes(),
        );
        data
    }

    /// A Yaagl edition's data folder at `data`, as its launcher sets it up.
    fn yaagl_data(&self, data: &Path) {
        crate::games_see::testing::yaagl(data);
        self.write(
            &data.join("wine/lib/wine/x86_64-unix/ntdll.so"),
            &ntdll(YAAGL_WINE),
        );
        self.write(
            &data.join(".storage/wine_tag.neustorage"),
            YAAGL_WINE_TAG.as_bytes(),
        );
    }

    /// The Yaagl edition at [`HAND_PICKED_EDITION`], as shipped and
    /// signed: written last, so it is there whatever the scenario made.
    fn hand_picked_edition(&self) {
        let data = self.paths.home.join(HAND_PICKED_EDITION);
        self.yaagl_data(&data);
        sign_below(&data);
    }

    /// A CrossOver bottle with `env` in its environment and CrossOver's
    /// placeholder for NVAPI in system32.
    fn crossover_bottle(&self, name: &str, env: &str) -> PathBuf {
        self.crossover_bottle_on(INTEL_WINE_ARCH, name, env)
    }

    /// A CrossOver bottle as [`Disk::crossover_bottle`] makes one, whose
    /// Wine runs on `wine_arch` as its settings name it.
    fn crossover_bottle_on(&self, wine_arch: &str, name: &str, env: &str) -> PathBuf {
        let dir = self.bottle(name);
        self.write(
            &dir.join(BOTTLE_CONF),
            format!("[Bottle]\n\"WineArch\" = \"{wine_arch}\"\n\n[EnvironmentVariables]\n{env}")
                .as_bytes(),
        );
        self.write(&dir.join(USER_REG), BOTTLE_USER_REG.as_bytes());
        self.write(&system32(&dir).join("nvapi64.dll"), &placeholder());
        dir
    }

    /// Signs every Mach-O on the disk ad hoc, as a vendor's are signed,
    /// once without the made-up signature codesign refuses. D3DMetal's
    /// framework verifies with its binary signed so; the engine signs the
    /// whole framework when it patches it.
    fn sign_vendor_files(&self) {
        sign_below(&self.root);
    }

    /// The engine sample mode runs, over this disk.
    fn engine(&self) -> Engine {
        Engine::sample(&self.root).unwrap()
    }

    /// A DXMT release made of `nvapi`, kept in Downloads by `engine` as an
    /// install that downloaded it keeps it.
    fn keep_dxmt(&self, engine: &Engine, nvapi: &Dll) -> DxmtBuild {
        let (release, archive) = self.dxmt_release(DXMT_RELEASES[0], nvapi);
        *self.kept_release.borrow_mut() = Some(release.clone());
        let build = DxmtBuild::Release(release);
        engine.keep_dxmt(&build, &[archive]).unwrap();
        build
    }

    /// A DXMT release made of `nvapi`, listed as `listed` gives it, and
    /// its archive, which GitHub serves on this disk.
    fn dxmt_release(&self, listed: ListedRelease, nvapi: &Dll) -> (DxmtRelease, Vec<u8>) {
        let (tag, published, commit, id) = listed;
        let archive = self.dxmt_archive(tag, nvapi);
        let release = DxmtRelease {
            tag: tag.into(),
            published: published.into(),
            commit: Some(commit.into()),
            // No answer of GitHub's holds it: the engine works it out.
            built: published.into(),
            prerelease: false,
            asset: ReleaseAsset {
                id,
                name: crate::github::testing::builtin_archive_name(tag),
                size: archive.len() as u64,
                sha256: Some(digest::sha256_hex(&archive)),
            },
        };
        self.write(&release_archive_at(&self.root, &release), &archive);
        (release, archive)
    }

    /// The build of `commit`, one of [`DXMT_MAIN_BUILDS`], kept in
    /// Downloads by `engine` as an install that downloaded it keeps it.
    fn keep_main_build(&self, engine: &Engine, commit: &str) -> DxmtBuild {
        let artifacts = self.commit_archives();
        let &row = DXMT_MAIN_BUILDS
            .iter()
            .find(|(sha, ..)| *sha == commit)
            .unwrap_or_else(|| panic!("{commit} is no build GitHub lists"));
        let build = main_build(row, &artifacts);
        let mut archives = vec![artifacts.x86_64, artifacts.x86];
        if build.arm64.is_some() {
            archives.push(artifacts.arm64);
        }
        let build = DxmtBuild::Commit(build);
        engine.keep_dxmt(&build, &archives).unwrap();
        build
    }

    /// Leaves the build of `commit`, one of [`DXMT_MAIN_BUILDS`], out of
    /// what GitHub lists on this disk.
    fn unlist(&self, commit: &'static str) {
        assert!(
            DXMT_MAIN_BUILDS.iter().any(|(sha, ..)| *sha == commit),
            "{commit} is no build GitHub lists"
        );
        self.unlisted.borrow_mut().push(commit);
    }

    /// GitHub's answers about DXMT as this disk holds them: every release
    /// of [`DXMT_RELEASES`], the one kept as it was kept and the others as
    /// DXMT ships them, after [`DXMT_RELEASE_OF_MAIN`] where DXMT made it,
    /// and the builds of [`DXMT_MAIN_BUILDS`] not unlisted.
    fn list_on_github(&self) {
        let kept = self.kept_release.borrow().clone();
        let newest = self.main_released.get().then_some(DXMT_RELEASE_OF_MAIN);
        let releases: Vec<DxmtRelease> = newest
            .into_iter()
            .chain(DXMT_RELEASES)
            .map(|listed| match &kept {
                Some(release) if release.tag == listed.0 => release.clone(),
                _ => self.dxmt_release(listed, &Dll::shipped()).0,
            })
            .collect();
        let unlisted = self.unlisted.borrow();
        let artifacts = self.commit_archives();
        let commits: Vec<DxmtCommitBuild> = DXMT_MAIN_BUILDS
            .iter()
            .filter(|(sha, ..)| !unlisted.contains(sha))
            .map(|&row| main_build(row, &artifacts))
            .collect();
        for build in &commits {
            self.write(
                &commit_archive_at(&self.root, build, ARTIFACT_X86_64),
                &artifacts.x86_64,
            );
            self.write(
                &commit_archive_at(&self.root, build, ARTIFACT_X86),
                &artifacts.x86,
            );
            if build.arm64.is_some() {
                self.write(
                    &commit_archive_at(&self.root, build, ARTIFACT_ARM64),
                    &artifacts.arm64,
                );
            }
        }
        for (path, answer) in crate::github::testing::answers(&releases, &commits) {
            self.write(&answer_at(&self.root, &path), &answer);
        }
    }

    /// A DXMT release's archive, packed as DXMT packs one, its NVAPI
    /// `nvapi` and its winemetal.so a Mach-O codesign signs.
    fn dxmt_archive(&self, tag: &str, nvapi: &Dll) -> Vec<u8> {
        let tree = self.scratch.join("dxmt-release");
        let top = tree.join(tag);
        write_64(&top, false);
        write_32(&top);
        self.write(
            &top.join(X86_64_WINDOWS).join("nvapi64.dll"),
            &nvapi.bytes(),
        );
        self.write(&top.join(X86_64_UNIX).join("winemetal.so"), &winemetal());
        let archive = self
            .scratch
            .join(crate::github::testing::builtin_archive_name(tag));
        let status = Command::new("/usr/bin/tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(&tree)
            .arg(tag)
            .status()
            .unwrap();
        assert!(status.success(), "tar packed no archive");
        let bytes = std::fs::read(&archive).unwrap();
        std::fs::remove_dir_all(&self.scratch).unwrap();
        bytes
    }

    /// A main build's CI artifacts, 64-bit, 32-bit and Arm, as DXMT's CI
    /// uploads them: its NVAPIs as DXMT ships them and winemetal.so files
    /// codesign signs. Every main build on a disk is made of the same ones,
    /// the Arm one left out of those without it.
    fn commit_archives(&self) -> MainArtifacts {
        self.main_artifacts
            .borrow_mut()
            .get_or_insert_with(|| self.make_commit_archives())
            .clone()
    }

    fn make_commit_archives(&self) -> MainArtifacts {
        let x86_64 = self.artifact_zip("x86_64", |root| {
            write_64(root, true);
            self.write(
                &root.join(X86_64_WINDOWS).join("nvapi64.dll"),
                &Dll::shipped().bytes(),
            );
            self.write(&root.join(X86_64_UNIX).join("winemetal.so"), &winemetal());
        });
        let x86 = self.artifact_zip("x86", write_32);
        let arm64 = self.artifact_zip("arm64", |root| {
            write_arm64(root);
            self.write(
                &root.join(AARCH64_WINDOWS).join("nvapi64.dll"),
                &Dll::arm64x().bytes(),
            );
            self.write(
                &root.join(AARCH64_UNIX).join("winemetal.so"),
                &winemetal_arm64(),
            );
        });
        std::fs::remove_dir_all(&self.scratch).unwrap();
        MainArtifacts { x86_64, x86, arm64 }
    }

    /// One half of a main build as DXMT's CI uploads it: a zip of meson's
    /// install folder, which `tree` fills.
    fn artifact_zip(&self, half: &str, tree: impl FnOnce(&Path)) -> Vec<u8> {
        let dir = self.scratch.join(half);
        let root = dir.join(ARTIFACT_ROOT);
        std::fs::create_dir_all(&root).unwrap();
        tree(&root);
        let zip = dir.join(format!("{half}.zip"));
        let status = Command::new("/usr/bin/ditto")
            .arg("-c")
            .arg("-k")
            .arg(&root)
            .arg(&zip)
            .status()
            .unwrap();
        assert!(status.success(), "ditto packed no zip");
        std::fs::read(zip).unwrap()
    }

    /// Declares what runs on the disk, as macOS would list it.
    /// Leaves `path` for opening the disk to set to `mode`: the disk itself
    /// stays readable, so each launch can copy it.
    fn lock(&self, path: &Path, mode: u32) {
        let below = path.strip_prefix(&self.root).unwrap().to_path_buf();
        self.locks.borrow_mut().push((below, mode));
    }

    /// Writes the locks [`Disk::lock`] left, if any, to the disk's
    /// [`SAMPLE_LOCKS`].
    fn declare_locks(&self) {
        let locks = self.locks.borrow();
        if !locks.is_empty() {
            self.write(
                &self.root.join(SAMPLE_LOCKS),
                serde_json::to_string(&*locks).unwrap().as_bytes(),
            );
        }
    }

    fn processes(&self, running: &Running) {
        self.write(
            &self.root.join(PROCESSES_FILE),
            &sample_testing::declaration(running, &self.root),
        );
    }

    /// A Windows process named `name` that the removed CrossOver left
    /// running in the bottle `bottle`.
    fn leftover(&self, pid: u32, name: &str, bottle: &str) -> WineProcess {
        let wine = self
            .app(REMOVED_CROSSOVER)
            .join("Contents/SharedSupport/CrossOver/lib/wine");
        WineProcess {
            pid,
            name: name.into(),
            path: name.into(),
            files: vec![
                wine.join("x86_64-unix/ntdll.so"),
                wine.join("x86_64-windows").join(name),
                self.bottle(bottle).join("drive_c/windows"),
            ],
        }
    }

    /// Marks the bundle at `app` as downloaded and never opened.
    fn never_opened(&self, app: &Path) {
        xattr::set(app, QUARANTINE_ATTR, QUARANTINED).unwrap();
    }
}

/// How a made-up CrossOver is shipped.
struct CrossOverSpec<'a> {
    name: &'a str,
    version: &'a str,
    wine: &'a str,
    /// Whether its Wine is a build the engine knows.
    known_wine: bool,
    gptk: &'a [(&'a str, D3dmetal)],
    /// DXMT's NVAPI, when it ships DXMT.
    dxmt: Option<Dll>,
}

/// A D3DMetal as Apple ships it, or one the engine knows no sites of.
#[derive(Clone, Copy)]
enum D3dmetal {
    Known(D3dmetalBuild),
    Unknown,
}

impl D3dmetal {
    fn bytes(self) -> Vec<u8> {
        match self {
            D3dmetal::Known(build) => d3dmetal_image(build, 0, 0),
            D3dmetal::Unknown => unknown_build(),
        }
    }

    /// Whether the `libd3dshared.dylib` beside it opens another library.
    fn opens_another(self) -> bool {
        match self {
            D3dmetal::Known(D3dmetalBuild::V4b3 | D3dmetalBuild::V4b4) => true,
            D3dmetal::Known(D3dmetalBuild::V3) | D3dmetal::Unknown => false,
        }
    }

    fn version(self) -> &'static str {
        match self {
            D3dmetal::Known(D3dmetalBuild::V4b3) => D3DMETAL_4B3,
            D3dmetal::Known(D3dmetalBuild::V4b4) => D3DMETAL_4B4,
            D3dmetal::Known(D3dmetalBuild::V3) | D3dmetal::Unknown => D3DMETAL_3,
        }
    }
}

/// Signs every Mach-O below `dir`, thin or universal, ad hoc, once without
/// the made-up signature codesign refuses.
fn sign_below(dir: &Path) {
    for file in files(dir) {
        let data = std::fs::read(&file).unwrap();
        let magic = [MH_MAGIC_64.to_le_bytes(), FAT_MAGIC.to_be_bytes()];
        if !magic.iter().any(|magic| data.starts_with(magic)) {
            continue;
        }
        std::fs::write(&file, unsigned(&data)).unwrap();
        Codesign
            .sign(&file, None)
            .unwrap_or_else(|why| panic!("{}: {why}", file.display()));
    }
}

/// ntdll.so of Wine `version`: a Mach-O carrying Wine's build id.
fn ntdll(version: &str) -> Vec<u8> {
    image(format!("wine-{version}\0").as_bytes(), VENDOR)
}

/// CrossOver's ntdll.so of Wine `version`: `code`, and Wine's build id
/// beside the names `add_dynamic_environment` sets, with `entry` among
/// them.
fn crossover_ntdll(version: &str, entry: &[u8], code: &[u8]) -> Vec<u8> {
    let cstrings = [
        wineloader::testing::cstrings(entry),
        format!("wine-{version}\0").into_bytes(),
    ]
    .concat();
    crate::macho::testing::image_of(&[
        ("__TEXT", "__text", code),
        ("__TEXT", "__cstring", &cstrings),
    ])
}

/// Hides WINELOADER in the CrossOver at `runner`, as the switch does.
fn hide_wineloader(engine: &Engine, runner: &Path) {
    let record = Record::default();
    engine.set_wineloader_hidden(runner, true, &record).unwrap();
    record.done("hiding WINELOADER");
}

/// Has the CrossOver at `runner` start its launcher apps with the bottle's
/// variables, as the switch does.
fn start_with_variables(engine: &Engine, runner: &Path) {
    let record = Record::default();
    engine.set_launcher_env(runner, true, &record).unwrap();
    record.done("starting launcher apps with the bottle's variables");
}

/// Fills in the CPU features for the CrossOver at `runner`, as the switch
/// does.
fn fill_in_cpu_features(engine: &Engine, runner: &Path) {
    let record = Record::default();
    engine.set_cpu_features(runner, true, &record).unwrap();
    record.done("filling in CPU features");
}

/// Has the games of the CrossOver at `runner` keep `size` of compiled
/// shaders, as the switch does.
fn keep_more_shaders(engine: &Engine, runner: &Path, size: ShaderCacheSize) {
    let record = Record::default();
    engine
        .set_shader_cache(runner, Some(size), &record)
        .unwrap();
    record.done("keeping more compiled shaders");
}

/// Fixes ray tracing crashes for the CrossOver at `runner`, as the switch
/// does.
fn fix_ray_tracing(engine: &Engine, runner: &Path) {
    let record = Record::default();
    engine.set_ray_tracing(runner, true, &record).unwrap();
    record.done("fixing ray tracing crashes");
}

/// Turns on multi frame generation for the CrossOver at `runner`, as the
/// switch does, as if on the macOS it needs, so the disk is the same
/// whatever macOS builds it.
fn turn_on_frame_generation(disk: &Disk, runner: &Path) {
    let engine = disk
        .engine()
        .with_macos_major(Some(crate::engine::METALFX_MACOS));
    let record = Record::default();
    engine.set_frame_generation(runner, true, &record).unwrap();
    record.done("turning on multi frame generation");
}

/// Fixes in-game videos for the CrossOver at `runner`, as the switch does.
fn fix_videos(engine: &Engine, runner: &Path) {
    let record = Record::default();
    engine.set_video_decoder(runner, true, &record).unwrap();
    record.done("fixing in-game videos");
}

/// winemetal.so: a Mach-O codesign signs.
fn winemetal() -> Vec<u8> {
    unsigned(&image(b"winemetal", VENDOR))
}

/// Where a Mach-O header names its processor.
const CPU_TYPE_FIELD: std::ops::Range<usize> = 4..8;

/// [`winemetal`] for Arm bottles: the same image, for arm64.
fn winemetal_arm64() -> Vec<u8> {
    let mut data = winemetal();
    data[CPU_TYPE_FIELD].copy_from_slice(&CPU_TYPE_ARM64.to_le_bytes());
    data
}

/// Every file below `dir`, links left out.
fn files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => found.extend(files(&path)),
            Ok(meta) if meta.is_file() => found.push(path),
            _ => {}
        }
    }
    found
}

/// A main build's CI artifacts.
#[derive(Clone)]
struct MainArtifacts {
    x86_64: Vec<u8>,
    x86: Vec<u8>,
    arm64: Vec<u8>,
}

/// The build of `row`, one of [`DXMT_MAIN_BUILDS`], as GitHub lists it
/// when its CI artifacts, which the mirror holds, are `artifacts`: the Arm
/// one but for [`DXMT_MAIN_BUILD_INTEL_ONLY`].
fn main_build(row: (&str, &str, &str, u64), artifacts: &MainArtifacts) -> DxmtCommitBuild {
    let (sha, title, date, run_id) = row;
    let artifact = |zip: &[u8]| RunArtifact {
        size: zip.len() as u64,
        sha256: digest::sha256_hex(zip),
        expired: false,
        expires: MAIN_ARTIFACTS_EXPIRE.into(),
    };
    DxmtCommitBuild {
        sha: sha.into(),
        title: title.into(),
        date: date.into(),
        run_id,
        x86_64: artifact(&artifacts.x86_64),
        x86: artifact(&artifacts.x86),
        arm64: (sha != DXMT_MAIN_BUILD_INTEL_ONLY).then(|| artifact(&artifacts.arm64)),
    }
}

/// A job's outcomes and log, for saying why one went wrong.
#[derive(Default)]
struct Record {
    lines: Mutex<Vec<String>>,
    wrong: Mutex<Vec<String>>,
}

impl Record {
    /// Panics with the log when a target ended other than done.
    fn done(self, what: &str) {
        let wrong = self.wrong.into_inner().unwrap();
        assert!(
            wrong.is_empty(),
            "{what}: {}\n{}",
            wrong.join("; "),
            self.lines.into_inner().unwrap().join("\n")
        );
    }
}

impl JobSink for Record {
    fn step(&self, text: &str) {
        self.lines.lock().unwrap().push(text.to_owned());
    }

    fn log(&self, line: &str) {
        self.lines.lock().unwrap().push(line.to_owned());
    }

    fn target_finished(&self, path: &Path, outcome: &TargetOutcome) {
        if !matches!(outcome, TargetOutcome::Done | TargetOutcome::Unchanged) {
            self.wrong
                .lock()
                .unwrap()
                .push(format!("{}: {outcome:?}", path.display()));
        }
    }
}

/// Gives the runner at `runner` the identity of `card` with the engine.
fn apply_identity(engine: &Engine, runner: &Path, card: Card) {
    let record = Record::default();
    engine.apply_identity(runner, &[], card, &record).unwrap();
    record.done(&format!("the identity of {}", runner.display()));
}

/// Gives the bottle at `dir` the identity of `card` with the engine.
fn set_bottle_identity(engine: &Engine, dir: &Path, card: Card) {
    let bottle = engine.bottle_at(dir).unwrap();
    engine
        .set_bottle_identity(&bottle, RunnerKind::CrossOver.identity(card))
        .unwrap();
}

/// Installs `build` into the runner at `runner` for `card` with the
/// engine, without Direct3D 12.
fn install_dxmt(engine: &Engine, build: &DxmtBuild, runner: &Path, card: Card) {
    install_dxmt_with(engine, build, runner, card, false);
}

/// Installs `build` into the runner at `runner` for `card` with the
/// engine, with Direct3D 12 when `d3d12`.
fn install_dxmt_with(engine: &Engine, build: &DxmtBuild, runner: &Path, card: Card, d3d12: bool) {
    let record = Record::default();
    engine
        .install_dxmt(
            Some(build),
            &[(runner.to_path_buf(), card)],
            None,
            d3d12,
            &record,
            &CancelToken::new(),
        )
        .unwrap();
    record.done(&format!("DXMT into {}", runner.display()));
}

/// Installs `build`, whose NVAPI Cuvee cannot make tell `card`, into the
/// runner at `runner`: DXMT goes in, and the install is partly done.
fn install_dxmt_untold(engine: &Engine, build: &DxmtBuild, runner: &Path, card: Card) {
    let record = Record::default();
    engine
        .install_dxmt(
            Some(build),
            &[(runner.to_path_buf(), card)],
            None,
            false,
            &record,
            &CancelToken::new(),
        )
        .unwrap();
    let wrong = record.wrong.into_inner().unwrap();
    assert!(
        matches!(wrong.as_slice(), [one] if one.contains("PartlyDone")
            && one.contains("its NVAPI could not be made to tell games")),
        "{wrong:?}"
    );
}

/// A CrossOver whose Wine holds the earlier scripts' identity, which kept no
/// original. They knew no D3DMetal 4.0b4, so its GPTK folders are as
/// shipped.
fn with_earlier_wine(disk: &Disk, name: &str) -> PathBuf {
    let app = shipped_crossover_with(disk, name, D3dmetalBuild::V4b4);
    put_earlier_wine(&app);
    app
}

/// [`with_earlier_wine`] with D3DMetal 4.0b3 as the current one, which holds
/// the scripts' identity too.
fn with_earlier_identity(disk: &Disk, name: &str) -> PathBuf {
    let app = shipped_crossover(disk, name);
    put_earlier_wine(&app);
    put(
        &CrossOverAt(&app).d3dmetal(APPLE_GPTK),
        &crossover_sites(sites::d3dmetal),
        last_other,
    );
    app
}

/// Puts the earlier scripts' identity into the Wine of the CrossOver at
/// `app`.
fn put_earlier_wine(app: &Path) {
    let at = CrossOverAt(app);
    put(
        &at.unix("winemac.so"),
        &crossover_sites(sites::winemac),
        last_other,
    );
    put(
        &at.unix("win32u.so"),
        &crossover_sites(sites::win32u),
        last_other,
    );
}

/// CrossOver as shipped, with both GPTK folders and DXMT. Its current
/// D3DMetal, 4.0b3, is too old for the fix of ray tracing crashes.
fn shipped_crossover(disk: &Disk, name: &str) -> PathBuf {
    shipped_crossover_with(disk, name, D3dmetalBuild::V4b3)
}

/// [`shipped_crossover`] with `d3dmetal` as its current D3DMetal, in the
/// version that ships it: 4.0b4 takes the fix, and holds code for Arm
/// bottles too.
fn shipped_crossover_with(disk: &Disk, name: &str, d3dmetal: D3dmetalBuild) -> PathBuf {
    disk.crossover(&CrossOverSpec {
        name,
        version: match d3dmetal {
            D3dmetalBuild::V4b4 => PREVIEW_4B4_VERSION,
            D3dmetalBuild::V4b3 | D3dmetalBuild::V3 => PREVIEW_VERSION,
        },
        wine: PREVIEW_WINE,
        known_wine: true,
        gptk: &[
            (APPLE_GPTK, D3dmetal::Known(d3dmetal)),
            (APPLE_GPTK3, D3dmetal::Known(D3dmetalBuild::V3)),
        ],
        dxmt: Some(Dll::shipped()),
    })
}

/// The made-up GPTK tree CrossOver ships, holding `d3dmetal`.
fn shipped_gptk(d3dmetal: &D3dmetal) -> Gptk<'static> {
    Gptk {
        modules: Some(foreign_identity()),
        d3dmetal: d3dmetal.bytes(),
        opens_another: d3dmetal.opens_another(),
        dlss: DLSS,
        variant: 1,
    }
}

/// The scenario most tests run: CrossOver Preview, its Wine patched by the
/// earlier scripts, with Cuvee's DXMT, one Yaagl edition patched by Cuvee
/// and one as shipped, and a D3DMetal and a DXMT bottle.
fn typical(disk: &Disk) {
    typical_preview(disk);
}

/// [`typical`], giving CrossOver Preview's app.
fn typical_preview(disk: &Disk) -> PathBuf {
    let typical = Typical::write(disk, TYPICAL_BOTTLES);
    let engine = disk.engine();
    typical.patch(&engine);
    let build = disk.keep_dxmt(&engine, &Dll::shipped());
    install_dxmt(&engine, &build, &typical.preview, Card::Rtx5090);
    leftover_drivers(disk);
    typical.preview
}

/// A bottle by its name and the lines of its environment.
type BottleSpec<'a> = (&'a str, &'a [&'a str]);

/// typical's bottles.
const TYPICAL_BOTTLES: &[BottleSpec] = &[
    ("D3DMetal", &[D3DMETAL_ENV]),
    ("DXMT", &[DXMT_ENV, NVEXT_ENV]),
];

/// typical's vendor files, which scenarios like it share: CrossOver
/// Preview with the earlier scripts' identity in its Wine, two Yaagl
/// editions and `bottles`, all signed.
struct Typical {
    preview: PathBuf,
    /// The Yaagl edition Cuvee patches.
    patched: PathBuf,
    bottles: Vec<PathBuf>,
}

impl Typical {
    fn write(disk: &Disk, bottles: &[BottleSpec]) -> Typical {
        let preview = with_earlier_wine(disk, CROSSOVER_PREVIEW);
        let typical = Typical::beside(disk, preview, bottles);
        disk.sign_vendor_files();
        typical
    }

    /// The Yaagl editions and `bottles` beside the CrossOver Preview at
    /// `preview`, unsigned.
    fn beside(disk: &Disk, preview: PathBuf, bottles: &[BottleSpec]) -> Typical {
        let patched = disk.yaagl_edition(YAAGL_OS, true);
        disk.yaagl_edition(YAAGL_ZZZ, true);
        let bottles = bottles
            .iter()
            .map(|(name, env)| disk.crossover_bottle(name, &env.concat()))
            .collect();
        Typical {
            preview,
            patched,
            bottles,
        }
    }

    /// What Cuvee gave typical before its DXMT: the Yaagl edition the RTX
    /// 4090 and every bottle the RTX 5090.
    fn patch(&self, engine: &Engine) {
        apply_identity(engine, &self.patched, Card::Rtx4090);
        for bottle in &self.bottles {
            set_bottle_identity(engine, bottle, Card::Rtx5090);
        }
    }
}

/// The two drivers the removed CrossOver left running in the D3DMetal
/// bottle, as on the developer Mac.
fn leftover_drivers(disk: &Disk) {
    disk.processes(&Running {
        windows: LEFTOVER_DRIVERS
            .map(|pid| disk.leftover(pid, "winedevice.exe", "D3DMetal"))
            .to_vec(),
        ..Running::default()
    });
}

/// A Mac fresh from installing CrossOver: two installs as shipped, one
/// never opened, and one bottle.
fn fresh(disk: &Disk) {
    let crossover = shipped_crossover(disk, CROSSOVER);
    shipped_crossover(disk, CROSSOVER_PREVIEW);
    disk.crossover_bottle("Steam", D3DMETAL_ENV);
    disk.sign_vendor_files();
    disk.never_opened(&crossover);
}

/// Every state a runner and a bottle can be in, side by side: WINELOADER
/// hidden in CrossOver's ntdll.so, now unsigned, and in CrossOver
/// Preview's ntdll.so but not its launcher, which is an older one without
/// the line the launcher variables go after, nor the lines Cuvee's WMV and
/// WMA decoder goes after. In-game videos are fixed in CrossOver, the
/// x86_64 DLL under a signature that no longer fits, and in CrossOver
/// Preview for 64-bit games alone, before its launcher was put back.
/// CrossOver runs beside a closed game's crash handler, and a removed
/// CrossOver left two processes running.
fn all_states(disk: &Disk) {
    let crossover = with_earlier_identity(disk, CROSSOVER);
    let preview = shipped_crossover(disk, CROSSOVER_PREVIEW);
    let at = CrossOverAt(&preview);
    put(
        &at.unix("winemac.so"),
        &crossover_sites(sites::winemac),
        crate::games_see::testing::current,
    );
    put_some(
        &at.d3dmetal(APPLE_GPTK),
        &crossover_sites(sites::d3dmetal),
        crate::games_see::testing::current,
        1,
    );
    let yaagl = disk.yaagl_edition(YAAGL_OS, false);
    std::fs::remove_dir_all(yaagl.join("dxmt")).unwrap();
    disk.crossover_bottle("D3DMetal", &format!("{D3DMETAL_ENV}{OWN_DEVICE_ENV}"));
    let locked = disk.crossover_bottle("Locked", &format!("{D3DMETAL_ENV}{DEVICE_ALONE_ENV}"));
    disk.crossover_bottle("DXMT", &format!("{DXMT_ENV}{NVEXT_ENV}"));
    disk.crossover_bottle("Old Games", WINED3D_ENV);
    let broken = disk.crossover_bottle("Broken", D3DMETAL_ENV);
    disk.sign_vendor_files();
    let engine = disk.engine();
    apply_identity(&engine, &yaagl, Card::Rtx4090);
    let build = disk.keep_dxmt(&engine, &Dll::shipped());
    install_dxmt(&engine, &build, &preview, Card::Rtx4090);
    // WINELOADER hidden and CPU features filled in, then CrossOver's
    // ntdll.so left unsigned, CrossOver Preview's launcher put back as an
    // older build shipped it and its library one an earlier Cuvee wrote.
    hide_wineloader(&engine, &crossover);
    fill_in_cpu_features(&engine, &crossover);
    let ntdll = CrossOverAt(&crossover).unix("ntdll.so");
    std::fs::write(&ntdll, unsigned(&std::fs::read(&ntdll).unwrap())).unwrap();
    hide_wineloader(&engine, &preview);
    fix_videos(&engine, &preview);
    let i386 = video_decoder::testing::i386();
    video_decoder::testing::put(&preview, I386_WINDOWS, &i386);
    wineloader::testing::put_launcher(&preview);
    fill_in_cpu_features(&engine, &preview);
    let library = CrossOverAt(&preview).unix("cuvee.dylib");
    std::fs::write(&library, library::testing::earlier(Arch::Intel)).unwrap();
    fix_videos(&engine, &crossover);
    let unsigned = video_decoder::testing::x86_64_changed_in_place();
    video_decoder::testing::put(&crossover, X86_64_WINDOWS, &unsigned);
    disk.lock(&locked.join(BOTTLE_CONF), READ_ONLY_FILE);
    disk.lock(&locked, READ_ONLY_DIR);
    disk.lock(&broken.join(BOTTLE_CONF), UNREADABLE_FILE);
    disk.processes(&Running {
        runners: [crossover.clone()].into(),
        windows: vec![
            disk.leftover(LEFTOVER_DRIVERS[0], "winedevice.exe", "D3DMetal"),
            disk.leftover(STUCK_LEFTOVER, "services.exe", "D3DMetal"),
            disk.windows_process(
                ALL_STATES_HANDLER,
                "crashpad_handler.exe",
                &crossover,
                "D3DMetal",
                (crash_handlers::D3DMETAL_SHADERS, crash_handlers::GAMES[0]),
            ),
        ],
        stuck: [STUCK_LEFTOVER].into(),
        ..Running::default()
    });
}

/// typical, with CrossOver Preview's Wine patched by Cuvee and its DXMT a
/// build of Cuvee's whose NVAPI names the card twice, which Cuvee leaves
/// as it is.
fn nvapi_left_as_is(disk: &Disk) {
    let preview = with_earlier_wine(disk, CROSSOVER_PREVIEW);
    let patched = disk.yaagl_edition(YAAGL_OS, true);
    disk.yaagl_edition(YAAGL_ZZZ, true);
    disk.crossover_bottle("D3DMetal", D3DMETAL_ENV);
    disk.crossover_bottle("DXMT", &format!("{DXMT_ENV}{NVEXT_ENV}"));
    disk.sign_vendor_files();
    let engine = disk.engine();
    apply_identity(&engine, &patched, Card::Rtx4090);
    apply_identity(&engine, &preview, Card::Rtx5090);
    let build = disk.keep_dxmt(&engine, &Dll::names_card_twice(b"RTX 4090"));
    install_dxmt_untold(&engine, &build, &preview, Card::Rtx5090);
}

/// CrossOver 26.3 as it ships, whose DXMT v0.72's NVAPI names no card.
fn nvapi_no_card(disk: &Disk) {
    disk.crossover(&CrossOverSpec {
        name: CROSSOVER,
        version: RELEASE_VERSION,
        wine: RELEASE_WINE,
        known_wine: true,
        gptk: &[(APPLE_GPTK, D3dmetal::Known(D3dmetalBuild::V3))],
        dxmt: Some(Dll::names_no_card()),
    });
    disk.sign_vendor_files();
}

/// A later CrossOver whose winemac.so, fallback D3DMetal, video decoder and
/// DXMT's NVAPI Cuvee does not know, so it leaves them as shipped, as it
/// does a file of someone else's where Cuvee's library would go.
fn unsupported_build(disk: &Disk) {
    let app = disk.crossover(&CrossOverSpec {
        name: CROSSOVER,
        version: LATER_VERSION,
        wine: LATER_WINE,
        known_wine: false,
        gptk: &[
            (APPLE_GPTK, D3dmetal::Known(D3dmetalBuild::V3)),
            (APPLE_GPTK3, D3dmetal::Unknown),
        ],
        dxmt: Some(Dll::names_card_twice(b"RTX 4090")),
    });
    disk.write(&CrossOverAt(&app).unix("cuvee.dylib"), NOT_A_LIBRARY);
    disk.crossover_bottle("D3DMetal", D3DMETAL_ENV);
    disk.crossover_bottle("DXMT", &format!("{DXMT_ENV}{NVEXT_ENV}"));
    disk.sign_vendor_files();
}

mod arm_bottles;
mod bottles_waiting;
mod crash_handlers;
mod dxmt_unlisted;
mod everything_on;
mod put_back;
mod ray_tracing;
mod shaders;
mod variants;
mod without_crossover;

#[cfg(test)]
mod tests;

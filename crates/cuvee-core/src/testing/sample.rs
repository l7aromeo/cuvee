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

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use crate::crossover::testing::WineRunning;
use crate::dxmt::nvapi::testing::Dll;
use crate::dxmt::payload::testing::{write_32, write_64};
use crate::dxmt::payload::{X86_64_UNIX, X86_64_WINDOWS};
use crate::games_see::testing::{
    CrossOverAt, crossover_sites, last_other, placeholder, put, put_some, system32, unknown_build,
};
use crate::github::{DxmtBuild, DxmtRelease, ReleaseAsset};
use crate::gptk::install::testing::{DLSS, Gptk};
use crate::jobs::{CancelToken, JobSink, TargetOutcome};
use crate::macho::MH_MAGIC_64;
use crate::macho::testing::{image, unsigned};
use crate::patch::testing::VENDOR;
use crate::patch::{Codesign, Signer};
use crate::paths::{Paths, SAMPLE_MARK, SAMPLE_MARKER};
use crate::signing::MemoryKeyStore;
use crate::signing::testing::foreign_identity;
use crate::sites::testing::{D3dmetalBuild, d3dmetal_image, win32u_data, winemac_text};
use crate::{Card, Engine, RunnerKind, digest, sites};

/// Every scenario a disk is built for, by the name `--sample=` takes.
pub const SCENARIOS: [&str; 6] = [
    "typical",
    "fresh",
    "allStates",
    "nvapiLeftAsIs",
    "nvapiNoCard",
    "unsupportedBuild",
];

/// Builds the disk of `scenario` at `root`, a folder in
/// [`crate::paths::sample_disks`] that does not exist yet or is empty.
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
        _ => {
            return Err(format!(
                "no sample scenario is called {scenario}; there are {}",
                SCENARIOS.join(", ")
            ));
        }
    };
    let disk = Disk::new(root)?;
    make(&disk);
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
/// CrossOver versions as their Info.plist states them: the Preview the
/// owner's Mac carries, the release Cuvee supports, and a later build
/// whose Wine Cuvee does not know.
const PREVIEW_VERSION: &str = "27.0.0.41303";
const RELEASE_VERSION: &str = "26.3.0.39832";
const LATER_VERSION: &str = "27.1.0.41720";
/// Wine's versions in those builds, and in Yaagl's.
const PREVIEW_WINE: &str = "11.21";
const RELEASE_WINE: &str = "11.0";
const LATER_WINE: &str = "11.24";
const YAAGL_WINE: &str = "11.8";
/// D3DMetal's versions, as its framework's Info.plist states them.
const D3DMETAL_4B3: &str = "4.0b3";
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
/// The Wine build Yaagl's editions run, as the launcher names it.
const YAAGL_WINE_TAG: &str = "11.8-dxmt-signed-experimental";
/// A bottle's settings and the lines choosing its graphics backend.
const BOTTLE_CONF: &str = "cxbottle.conf";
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
const DXMT_ARCHIVE: &str = "dxmt-v0.80-builtin.tar.gz";
const DXMT_PUBLISHED: &str = "2026-04-23T10:52:06Z";
/// GitHub's id of that archive; any number does.
const DXMT_ASSET_ID: u64 = 300;

/// A sample disk being built.
struct Disk {
    root: PathBuf,
    paths: Paths,
    /// Where the build keeps what it makes on the way; taken away at the
    /// end.
    scratch: PathBuf,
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
        let paths = Paths::sample(root).map_err(|e| e.to_string())?;
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let scratch = root.join(".building");
        Ok(Disk {
            root,
            paths,
            scratch,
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
        self.write(&at.unix("ntdll.so"), &ntdll(spec.wine));
        for (folder, d3dmetal) in spec.gptk {
            self.gptk(&at.lib().join(folder), d3dmetal);
        }
        if let Some(nvapi) = &spec.dxmt {
            self.vendor_dxmt(&at.lib().join("dxmt"), nvapi);
        }
        app
    }

    /// A GPTK folder as CrossOver ships it, its D3DMetal `d3dmetal` in a
    /// framework codesign signs as a bundle, as the engine does.
    fn gptk(&self, dir: &Path, d3dmetal: &D3dmetal) {
        let tree = Gptk {
            modules: Some(foreign_identity()),
            d3dmetal: d3dmetal.bytes(),
            dlss: DLSS,
            variant: 1,
        };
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
        crate::games_see::testing::yaagl(&data);
        self.write(
            &data.join("wine/lib/wine/x86_64-unix/ntdll.so"),
            &ntdll(YAAGL_WINE),
        );
        self.write(
            &data.join(".storage/wine_tag.neustorage"),
            YAAGL_WINE_TAG.as_bytes(),
        );
        let backend = if dxmt { "dxmt" } else { "d3dmetal" };
        self.write(
            &self.app(name).join(crate::yaagl::launcher::RESOURCES),
            format!("var w=[{{id:\"{YAAGL_WINE_TAG}\",renderBackend:\"{backend}\"}}];").as_bytes(),
        );
        data
    }

    /// A CrossOver bottle with `env` in its environment and CrossOver's
    /// placeholder for NVAPI in system32.
    fn crossover_bottle(&self, name: &str, env: &str) -> PathBuf {
        let dir = self.bottle(name);
        self.write(
            &dir.join(BOTTLE_CONF),
            format!("[Bottle]\n\"WineArch\" = \"win64\"\n\n[EnvironmentVariables]\n{env}")
                .as_bytes(),
        );
        self.write(&system32(&dir).join("nvapi64.dll"), &placeholder());
        dir
    }

    /// Signs every Mach-O on the disk ad hoc, as a vendor's are signed,
    /// once without the made-up signature codesign refuses. D3DMetal's
    /// framework verifies with its binary signed so; the engine signs the
    /// whole framework when it patches it.
    fn sign_vendor_files(&self) {
        for file in files(&self.root) {
            let data = std::fs::read(&file).unwrap();
            if data.get(..4) != Some(MH_MAGIC_64.to_le_bytes().as_slice()) {
                continue;
            }
            std::fs::write(&file, unsigned(&data)).unwrap();
            Codesign
                .sign(&file, None)
                .unwrap_or_else(|why| panic!("{}: {why}", file.display()));
        }
    }

    /// The engine sample mode runs, over this disk, with Cuvee's key in
    /// memory and no process running.
    fn engine(&self) -> Engine {
        Engine::sample(&self.root, nothing_runs())
            .unwrap()
            .with_key_store(Box::new(MemoryKeyStore::default()))
    }

    /// A DXMT release made of `nvapi`, kept in Downloads by `engine` as an
    /// install that downloaded it keeps it.
    fn keep_dxmt(&self, engine: &Engine, nvapi: &Dll) -> DxmtBuild {
        let archive = self.dxmt_archive(nvapi);
        let build = DxmtBuild::Release(DxmtRelease {
            tag: DXMT_TAG.into(),
            published: DXMT_PUBLISHED.into(),
            prerelease: false,
            asset: ReleaseAsset {
                id: DXMT_ASSET_ID,
                name: DXMT_ARCHIVE.into(),
                size: archive.len() as u64,
                sha256: Some(digest::sha256_hex(&archive)),
            },
        });
        engine.keep_dxmt(&build, &[archive]).unwrap();
        build
    }

    /// A DXMT release's archive, packed as DXMT packs one, its NVAPI
    /// `nvapi` and its winemetal.so a Mach-O codesign signs.
    fn dxmt_archive(&self, nvapi: &Dll) -> Vec<u8> {
        let tree = self.scratch.join("dxmt-release");
        let top = tree.join(DXMT_TAG);
        write_64(&top, false);
        write_32(&top);
        self.write(
            &top.join(X86_64_WINDOWS).join("nvapi64.dll"),
            &nvapi.bytes(),
        );
        self.write(&top.join(X86_64_UNIX).join("winemetal.so"), &winemetal());
        let archive = self.scratch.join(DXMT_ARCHIVE);
        let status = Command::new("/usr/bin/tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(&tree)
            .arg(DXMT_TAG)
            .status()
            .unwrap();
        assert!(status.success(), "tar packed no archive");
        let bytes = std::fs::read(&archive).unwrap();
        std::fs::remove_dir_all(&self.scratch).unwrap();
        bytes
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

    fn version(self) -> &'static str {
        match self {
            D3dmetal::Known(D3dmetalBuild::V4b3) => D3DMETAL_4B3,
            D3dmetal::Known(D3dmetalBuild::V3) | D3dmetal::Unknown => D3DMETAL_3,
        }
    }
}

/// ntdll.so of Wine `version`: a Mach-O carrying Wine's build id.
fn ntdll(version: &str) -> Vec<u8> {
    image(format!("wine-{version}\0").as_bytes(), VENDOR)
}

/// winemetal.so: a Mach-O codesign signs.
fn winemetal() -> Vec<u8> {
    unsigned(&image(b"winemetal", VENDOR))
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

/// A process probe for while a disk is built: no runner's process runs.
fn nothing_runs() -> Box<WineRunning> {
    Box::new(WineRunning(Ok(Vec::new())))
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
/// engine.
fn install_dxmt(engine: &Engine, build: &DxmtBuild, runner: &Path, card: Card) {
    let record = Record::default();
    engine
        .install_dxmt(
            Some(build),
            &[(runner.to_path_buf(), card)],
            &[],
            false,
            &record,
            &CancelToken::new(),
        )
        .unwrap();
    record.done(&format!("DXMT into {}", runner.display()));
}

/// A CrossOver as the owner's Mac has its Preview: Wine and the current
/// D3DMetal holding the earlier scripts' identity, which kept no
/// original, and the fallback D3DMetal as shipped.
fn with_earlier_identity(disk: &Disk, name: &str) -> PathBuf {
    let app = disk.crossover(&CrossOverSpec {
        name,
        version: PREVIEW_VERSION,
        wine: PREVIEW_WINE,
        known_wine: true,
        gptk: &[
            (APPLE_GPTK, D3dmetal::Known(D3dmetalBuild::V4b3)),
            (APPLE_GPTK3, D3dmetal::Known(D3dmetalBuild::V3)),
        ],
        dxmt: Some(Dll::shipped()),
    });
    let at = CrossOverAt(&app);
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
    put(
        &at.d3dmetal(APPLE_GPTK),
        &crossover_sites(sites::d3dmetal),
        last_other,
    );
    app
}

/// CrossOver as shipped, with both GPTK folders and DXMT.
fn shipped_crossover(disk: &Disk, name: &str) -> PathBuf {
    disk.crossover(&CrossOverSpec {
        name,
        version: PREVIEW_VERSION,
        wine: PREVIEW_WINE,
        known_wine: true,
        gptk: &[
            (APPLE_GPTK, D3dmetal::Known(D3dmetalBuild::V4b3)),
            (APPLE_GPTK3, D3dmetal::Known(D3dmetalBuild::V3)),
        ],
        dxmt: Some(Dll::shipped()),
    })
}

/// The scenario most tests run: CrossOver Preview patched by the earlier
/// scripts with Cuvee's DXMT, one Yaagl edition patched by Cuvee and one
/// as shipped, and a D3DMetal and a DXMT bottle.
fn typical(disk: &Disk) {
    let preview = with_earlier_identity(disk, CROSSOVER_PREVIEW);
    let patched = disk.yaagl_edition(YAAGL_OS, true);
    disk.yaagl_edition(YAAGL_ZZZ, true);
    let bottles = [
        disk.crossover_bottle("D3DMetal", D3DMETAL_ENV),
        disk.crossover_bottle("DXMT", &format!("{DXMT_ENV}{NVEXT_ENV}")),
    ];
    disk.sign_vendor_files();
    let engine = disk.engine();
    apply_identity(&engine, &patched, Card::Rtx4090);
    for bottle in &bottles {
        set_bottle_identity(&engine, bottle, Card::Rtx5090);
    }
    let build = disk.keep_dxmt(&engine, &Dll::shipped());
    install_dxmt(&engine, &build, &preview, Card::Rtx5090);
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

/// Every state a runner and a bottle can be in, side by side.
fn all_states(disk: &Disk) {
    with_earlier_identity(disk, CROSSOVER);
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
    lock(&locked.join(BOTTLE_CONF), READ_ONLY_FILE);
    lock(&locked, READ_ONLY_DIR);
    lock(&broken.join(BOTTLE_CONF), UNREADABLE_FILE);
}

/// typical, with CrossOver Preview's Wine patched by Cuvee and its DXMT a
/// build of Cuvee's whose NVAPI names the card twice, which Cuvee leaves
/// as it is.
fn nvapi_left_as_is(disk: &Disk) {
    let preview = with_earlier_identity(disk, CROSSOVER_PREVIEW);
    let patched = disk.yaagl_edition(YAAGL_OS, true);
    disk.yaagl_edition(YAAGL_ZZZ, true);
    disk.crossover_bottle("D3DMetal", D3DMETAL_ENV);
    disk.crossover_bottle("DXMT", &format!("{DXMT_ENV}{NVEXT_ENV}"));
    disk.sign_vendor_files();
    let engine = disk.engine();
    apply_identity(&engine, &patched, Card::Rtx4090);
    apply_identity(&engine, &preview, Card::Rtx5090);
    let build = disk.keep_dxmt(&engine, &Dll::names_card_twice(b"RTX 4090"));
    install_dxmt(&engine, &build, &preview, Card::Rtx5090);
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

/// A later CrossOver whose winemac.so, fallback D3DMetal and DXMT's NVAPI
/// Cuvee does not know, so it leaves them as shipped.
fn unsupported_build(disk: &Disk) {
    disk.crossover(&CrossOverSpec {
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
    disk.crossover_bottle("D3DMetal", D3DMETAL_ENV);
    disk.crossover_bottle("DXMT", &format!("{DXMT_ENV}{NVEXT_ENV}"));
    disk.sign_vendor_files();
}

/// Sets `path`'s permissions to `mode`.
fn lock(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(test)]
mod tests;

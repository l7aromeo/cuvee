//! Scenarios on copies of the real binaries, which cannot be committed.
//!
//! Inputs, each named by a variable and read only; a test copies what it
//! changes into a temporary folder first. None has a default, so no test
//! reaches a real install unless told where it is:
//! - `CUVEE_ORIGINALS`: folder with the untouched `winemac.so`, `win32u.so`,
//!   `D3DMetal` and `CodeResources` of CrossOver Preview 27.0.0.41303;
//! - `CUVEE_CROSSOVER_APP`: that CrossOver install, for its D3DMetal
//!   framework and its files as the first patch scripts left them, for
//!   its arm64 Wine (`lib/wine/aarch64-unix`), copied, and for what games
//!   see in it, read in place. The GPTK 4.0 beta 4 test takes any
//!   CrossOver 27 build as it ships, copying its `lib/apple_gptk` and, from
//!   27.0.0.41428 on, its `lib/apple_crossarchitecture`;
//! - `CUVEE_YAAGL_WINEMAC`: Yaagl's winemac.so, in its data folder, which
//!   what games see is read from in place;
//! - `CUVEE_YAAGL_APP`: Yaagl's launcher app, whose Wine build list is
//!   read in place;
//! - `CUVEE_USER_REG`: a Wine bottle's user.reg whose trusted roots Wine
//!   has saved;
//! - `CUVEE_BOTTLE`: a bottle of the CrossOver `CUVEE_CROSSOVER_APP` names,
//!   which what games see is read from in place;
//! - `CUVEE_DXMT_NVAPI`: the x86_64 `nvapi64.dll` of DXMT v0.80, as its
//!   release archive ships it or as the owner's local build, or of the
//!   f0f9000 build, read and patched in memory only;
//! - `CUVEE_DXMT_RELEASE`: a DXMT release archive, unpacked, read in place
//!   and gathered into a temporary folder; v0.81's arm64 `nvapi64.dll` in
//!   it is patched in memory only;
//! - `CUVEE_CROSSOVER_26_APP`: a CrossOver 26.3.0.39832 install (Wine 11.0,
//!   DXMT v0.72), whose Wine and DXMT files are read in place and patched in
//!   memory only, and whose `lib64/apple_gptk` (D3DMetal 3.0, as CrossOver
//!   ships it) is copied;
//! - `CUVEE_GPTK_IMAGE`: the `redist/lib` folder of Apple's mounted GPTK
//!   4.0 beta 4 image, read in place, which the GPTK test installs from;
//! - `CUVEE_GPTK_4B3`: the `apple_gptk` folder of a CrossOver with D3DMetal
//!   4.0 beta 3, such as the one Cuvee keeps of CrossOver Preview
//!   27.0.0.41303, read in place;
//! - `CUVEE_GST_PLUGIN`: the WMV and WMA decoder plugin `just gst-plugin`
//!   builds (`target/gst-plugin/libgstlibav.dylib`), installed into a
//!   temporary home while the video switch is tested on copies of each
//!   CrossOver's files;
//! - `CUVEE_LIBRARIES`: the folder `just cpu-dylib` leaves Cuvee's libraries
//!   in (`target/shim`), installed into a copy of the arm64 Wine of the
//!   CrossOver `CUVEE_CROSSOVER_APP` names, which is started for its version.
//!
//! The files that hide WINELOADER, the launcher the launcher variables go
//! in, the ntdll.so files the switches that load Cuvee's library edit and
//! the winegstreamer.dll builds that fix in-game videos are read in place
//! from both CrossOver installs, and changed and put back on copies.
//!
//! A test whose input is not set or missing prints `SKIPPED` and why, and
//! passes. So does one that needs a file as its maker shipped it and finds
//! it changed, as [`shipped`] tells: name a CrossOver Cuvee has not patched.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

use crate::testing::tempdir;

use crate::crossover::{CrossOverInstall, ProcessProbe};
use crate::macho;
use crate::patch::{Inspection, Site};
use crate::ray_tracing::d3dmetal::{D3dMetal, look};
use crate::{Engine, FileState, GpuIdentity, Outcome, Paths, Summary, sites};

mod shipped;
use shipped::as_shipped;

const ID: GpuIdentity = GpuIdentity::CROSSOVER;
const APP_NAME: &str = "CrossOver Preview.app";
const WINE_UNIX: &str = "Contents/SharedSupport/CrossOver/lib/wine/x86_64-unix";
const FRAMEWORK: &str =
    "Contents/SharedSupport/CrossOver/lib/apple_gptk/external/D3DMetal.framework";
const BINARIES: [&str; 4] = ["winemac.so", "win32u.so", "D3DMetal", "CodeResources"];

/// The path `var` names, or `$var` when it is not set, which [`have`]
/// reports as such.
fn input(var: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("${var}")))
}

fn originals() -> PathBuf {
    input("CUVEE_ORIGINALS")
}

fn real_app() -> PathBuf {
    input("CUVEE_CROSSOVER_APP")
}

fn yaagl_winemac() -> PathBuf {
    input("CUVEE_YAAGL_WINEMAC")
}

/// True when every path is absolute and exists; otherwise says which is
/// not.
fn have(test: &str, paths: &[PathBuf]) -> bool {
    if let Some(unset) = paths.iter().find(|p| !p.is_absolute()) {
        eprintln!(
            "SKIPPED {test}: {} is not an absolute path; set the variable it names (see crate::real)",
            unset.display()
        );
        return false;
    }
    match paths.iter().find(|p| !p.exists()) {
        Some(missing) => {
            eprintln!(
                "SKIPPED {test}: {} not found (see crate::real for the variables)",
                missing.display()
            );
            false
        }
        None => true,
    }
}

fn have_originals(test: &str) -> bool {
    let mut needed: Vec<PathBuf> = BINARIES.iter().map(|b| originals().join(b)).collect();
    needed.push(real_app().join(FRAMEWORK));
    have(test, &needed)
}

struct Idle;

impl ProcessProbe for Idle {
    fn executables(&self) -> Result<Vec<PathBuf>, String> {
        Ok(Vec::new())
    }
    fn wine_processes(&self) -> Result<Vec<crate::crossover::WineProcess>, String> {
        Ok(Vec::new())
    }
    fn force_quit(&self, pid: u32) -> std::result::Result<(), String> {
        Err(format!("no test of this probe quits pid {pid}"))
    }
}

/// A CrossOver-shaped bundle holding copies of the binaries, with keep and
/// legacy folders of its own.
struct Tree {
    dir: TempDir,
    engine: Engine,
    install: CrossOverInstall,
}

impl Tree {
    /// Bundle with the untouched originals.
    fn original() -> Tree {
        let from = originals();
        Tree::with(
            &from.join("winemac.so"),
            &from.join("win32u.so"),
            &from.join("D3DMetal"),
            &from.join("CodeResources"),
        )
    }

    /// Bundle with the files of the real install, as the first patch
    /// scripts left them.
    fn as_installed() -> Tree {
        let app = real_app();
        let framework = app.join(FRAMEWORK).join("Versions/A");
        Tree::with(
            &app.join(WINE_UNIX).join("winemac.so"),
            &app.join(WINE_UNIX).join("win32u.so"),
            &framework.join("D3DMetal"),
            &framework.join("_CodeSignature/CodeResources"),
        )
    }

    fn with(winemac: &Path, win32u: &Path, d3dmetal: &Path, resources: &Path) -> Tree {
        let dir = tempdir();
        let app = dir.path().join(APP_NAME);
        fs::create_dir_all(app.join(WINE_UNIX)).unwrap();
        fs::create_dir_all(app.join(FRAMEWORK).parent().unwrap()).unwrap();
        let mut info = plist::Dictionary::new();
        info.insert(
            "CFBundleIdentifier".into(),
            "com.codeweavers.CrossOver".into(),
        );
        info.insert("CFBundleVersion".into(), "27.0.0.41303".into());
        plist::Value::Dictionary(info)
            .to_file_xml(app.join("Contents/Info.plist"))
            .unwrap();
        let ditto = Command::new("/usr/bin/ditto")
            .arg(real_app().join(FRAMEWORK))
            .arg(app.join(FRAMEWORK))
            .status()
            .unwrap();
        assert!(ditto.success());
        fs::copy(winemac, app.join(WINE_UNIX).join("winemac.so")).unwrap();
        fs::copy(win32u, app.join(WINE_UNIX).join("win32u.so")).unwrap();
        fs::copy(d3dmetal, app.join(FRAMEWORK).join("Versions/A/D3DMetal")).unwrap();
        fs::copy(
            resources,
            app.join(FRAMEWORK)
                .join("Versions/A/_CodeSignature/CodeResources"),
        )
        .unwrap();
        // Wine's build id, for the runner view's Wine version.
        fs::copy(
            real_app().join(WINE_UNIX).join("ntdll.so"),
            app.join(WINE_UNIX).join("ntdll.so"),
        )
        .unwrap();
        let mut paths = Paths::under_home(&dir.path().join("home"));
        paths.legacy_keep_roots = vec![dir.path().join("legacy")];
        // Only this tree's bundle is found, never the real install.
        paths.applications = vec![dir.path().to_path_buf()];
        paths.bottle_dir = dir.path().join("Bottles");
        let engine = Engine::new(paths).with_process_probe(Box::new(Idle));
        let install = engine.inspect_crossover(&app).unwrap();
        Tree {
            dir,
            engine,
            install,
        }
    }

    fn app(&self) -> &Path {
        &self.install.app
    }

    fn file(&self, name: &str) -> PathBuf {
        match name {
            "D3DMetal" => self.app().join(FRAMEWORK).join("Versions/A/D3DMetal"),
            "CodeResources" => self
                .app()
                .join(FRAMEWORK)
                .join("Versions/A/_CodeSignature/CodeResources"),
            wine => self.app().join(WINE_UNIX).join(wine),
        }
    }

    fn kept(&self, name: &str) -> PathBuf {
        let relative = self
            .file(name)
            .strip_prefix(self.app())
            .unwrap()
            .to_path_buf();
        self.engine
            .paths()
            .originals("CrossOver Preview", &self.install.version)
            .join(relative)
    }

    fn read(&self, name: &str) -> Vec<u8> {
        fs::read(self.file(name)).unwrap()
    }

    fn snapshot(&self) -> Vec<Vec<u8>> {
        BINARIES.iter().map(|b| self.read(b)).collect()
    }

    fn apply_wine(&self) -> crate::Report {
        self.engine.apply_wine_identity(&self.install, &ID).unwrap()
    }

    fn restore_wine(&self) -> crate::Report {
        self.engine
            .restore_wine_identity(&self.install, &ID)
            .unwrap()
    }

    fn apply_d3dmetal(&self) -> crate::Report {
        self.engine
            .apply_d3dmetal_identity(&self.install, &self.install.gptk[0], &ID)
            .unwrap()
    }

    fn restore_d3dmetal(&self) -> crate::Report {
        self.engine
            .restore_d3dmetal_identity(&self.install, &self.install.gptk[0], &ID)
            .unwrap()
    }

    fn write_at(&self, name: &str, offset: usize, bytes: &[u8]) {
        let mut data = self.read(name);
        data[offset..offset + bytes.len()].copy_from_slice(bytes);
        fs::write(self.file(name), data).unwrap();
    }
}

fn original(name: &str) -> Vec<u8> {
    fs::read(originals().join(name)).unwrap()
}

fn at(data: &[u8], offset: usize, len: usize) -> &[u8] {
    &data[offset..offset + len]
}

fn verifies(path: &Path) -> bool {
    Command::new("/usr/bin/codesign")
        .arg("--verify")
        .arg(path)
        .status()
        .unwrap()
        .success()
}

fn count(haystack: &[u8], needle: &[u8]) -> usize {
    haystack
        .windows(needle.len())
        .filter(|w| *w == needle)
        .count()
}

fn outcomes(report: &crate::Report) -> Vec<Outcome> {
    report.files.iter().map(|f| f.outcome.clone()).collect()
}

#[test]
fn wine_apply_patches_wine_only_and_keeps_originals() {
    if !have_originals("wine_apply") {
        return;
    }
    let t = Tree::original();
    let report = t.apply_wine();
    assert_eq!(outcomes(&report), vec![Outcome::Patched, Outcome::Patched]);
    assert_eq!(report.summary, Summary::Patched);
    let winemac = t.read("winemac.so");
    assert_eq!(
        at(&winemac, 0x11438, 10),
        [0xC7, 0x83, 0x88, 0, 0, 0, 0xDE, 0x10, 0, 0]
    );
    assert_eq!(
        at(&winemac, 0x11442, 10),
        [0xC7, 0x83, 0x8C, 0, 0, 0, 0x85, 0x2B, 0, 0]
    );
    let win32u = t.read("win32u.so");
    assert_eq!(count(&win32u, b"32.0.19.9999\0"), 1);
    assert_eq!(count(&win32u, b"35.0.15.6094\0"), 0);
    assert!(verifies(&t.file("winemac.so")));
    assert!(verifies(&t.file("win32u.so")));
    assert_eq!(
        fs::read(t.kept("winemac.so")).unwrap(),
        original("winemac.so")
    );
    assert_eq!(
        fs::read(t.kept("win32u.so")).unwrap(),
        original("win32u.so")
    );
    assert_eq!(t.read("D3DMetal"), original("D3DMetal"));
    assert!(!t.kept("D3DMetal").exists());
}

#[test]
fn d3dmetal_apply_patches_nvapi_identity_and_branch() {
    if !have_originals("d3dmetal_apply") {
        return;
    }
    let t = Tree::original();
    let report = t.apply_d3dmetal();
    assert_eq!(outcomes(&report), vec![Outcome::Patched]);
    let d = t.read("D3DMetal");
    let driver = 99_999u32.to_le_bytes();
    assert_eq!(at(&d, 0x17C589, 4), driver);
    assert_eq!(at(&d, 0x17C5AE, 4), driver);
    assert_eq!(at(&d, 0x17C58F, 8), b"r999_99\0");
    assert_eq!(at(&d, 0x17C5B4, 8), b"r999_99\0");
    assert_eq!(at(&d, 0x17C5DB, 8), [0xB0, 0x01, 0, 0, 0x02, 0, 0, 0]);
    assert_eq!(at(&d, 0x17CC52, 8), b"RTX 5090");
    assert_eq!(at(&d, 0x4EF530, 8), u64::from(99_999u32).to_le_bytes());
    assert_eq!(at(&d, 0x484F8E, 13), b"32.0.19.9999\0");
    assert_eq!(at(&d, 0x4EF540, 8), 0x2B85u64.to_le_bytes());
    // The vendor table's own copy of the branch string stays as shipped.
    assert_eq!(at(&d, 0x484F9B, 8), b"r616_41\0");
    assert!(verifies(&t.app().join(FRAMEWORK)));
    assert_eq!(fs::read(t.kept("D3DMetal")).unwrap(), original("D3DMetal"));
    assert_eq!(
        fs::read(t.kept("CodeResources")).unwrap(),
        original("CodeResources")
    );
}

#[test]
fn second_apply_changes_nothing_and_restore_returns_originals() {
    if !have_originals("apply_restore") {
        return;
    }
    let t = Tree::original();
    t.apply_wine();
    t.apply_d3dmetal();
    let patched = t.snapshot();
    assert_eq!(
        outcomes(&t.apply_wine()),
        vec![Outcome::Unchanged, Outcome::Unchanged]
    );
    assert_eq!(outcomes(&t.apply_d3dmetal()), vec![Outcome::Unchanged]);
    assert_eq!(t.snapshot(), patched);

    let report = t.restore_wine();
    assert!(report.files.iter().all(|f| f.outcome
        == Outcome::Restored {
            signature_verified: true
        }));
    assert_eq!(report.summary, Summary::Original);
    assert_eq!(t.read("winemac.so"), original("winemac.so"));
    assert_eq!(t.read("win32u.so"), original("win32u.so"));
    assert_eq!(at(&t.read("D3DMetal"), 0x17CC52, 8), b"RTX 5090");

    let report = t.restore_d3dmetal();
    assert_eq!(
        outcomes(&report),
        vec![Outcome::Restored {
            signature_verified: true
        }]
    );
    assert_eq!(t.read("D3DMetal"), original("D3DMetal"));
    assert_eq!(t.read("CodeResources"), original("CodeResources"));

    assert_eq!(
        outcomes(&t.restore_wine()),
        vec![Outcome::Unchanged, Outcome::Unchanged]
    );
    assert_eq!(outcomes(&t.restore_d3dmetal()), vec![Outcome::Unchanged]);
}

#[test]
fn install_patched_with_the_earlier_identity_moves_to_current_and_restores_from_legacy() {
    if !have_originals("earlier_identity") {
        return;
    }
    let t = Tree::as_installed();
    let wine = t.engine.wine_identity_status(&t.install, &ID).unwrap();
    let states: Vec<_> = wine.files.iter().map(|f| f.before.clone()).collect();
    // winemac.so carries no driver version, so its earlier patch is the current one.
    assert_eq!(
        states,
        vec![FileState::Patched, FileState::PatchedEarlierIdentity]
    );
    assert_eq!(wine.summary, Summary::PatchedEarlierIdentity);
    let gptk = &t.install.gptk[0];
    let d3dm = t
        .engine
        .d3dmetal_identity_status(&t.install, gptk, &ID)
        .unwrap();
    assert_eq!(d3dm.files[0].before, FileState::PatchedEarlierIdentity);

    let report = t.apply_wine();
    assert_eq!(
        outcomes(&report),
        vec![Outcome::Unchanged, Outcome::Patched]
    );
    assert_eq!(report.summary, Summary::Patched);
    assert_eq!(t.apply_d3dmetal().summary, Summary::Patched);
    assert_eq!(at(&t.read("D3DMetal"), 0x17C58F, 8), b"r999_99\0");
    assert!(
        !t.engine.paths().keep_root.exists(),
        "a patched file was kept as an original"
    );

    // No original kept by the engine: restore reads the earlier tool's folder.
    let legacy = t.dir.path().join("legacy/CrossOver Preview");
    fs::create_dir_all(&legacy).unwrap();
    for name in BINARIES {
        fs::copy(originals().join(name), legacy.join(name)).unwrap();
    }
    assert_eq!(t.restore_wine().summary, Summary::Original);
    assert_eq!(t.restore_d3dmetal().summary, Summary::Original);
    assert_eq!(t.read("winemac.so"), original("winemac.so"));
    assert_eq!(t.read("D3DMetal"), original("D3DMetal"));
    assert_eq!(t.read("CodeResources"), original("CodeResources"));
    for name in BINARIES {
        assert_eq!(
            fs::read(legacy.join(name)).unwrap(),
            original(name),
            "{name} changed"
        );
    }
}

/// Sites of a real binary, located in the original.
fn real_sites(name: &str) -> Vec<Site> {
    let earlier = crate::identity::CROSSOVER_EARLIER;
    match name {
        "winemac.so" => sites::winemac(&ID, earlier),
        "win32u.so" => sites::win32u(&ID, earlier),
        _ => sites::d3dmetal(&ID, earlier),
    }
    .unwrap()
}

#[test]
fn same_build_rule_holds_for_the_real_install_and_catches_one_changed_byte() {
    let app = real_app();
    let installed = [
        ("winemac.so", app.join(WINE_UNIX).join("winemac.so")),
        ("win32u.so", app.join(WINE_UNIX).join("win32u.so")),
        ("D3DMetal", app.join(FRAMEWORK).join("Versions/A/D3DMetal")),
    ];
    if !have_originals("same_build")
        || !have(
            "same_build",
            &installed.iter().map(|(_, p)| p.clone()).collect::<Vec<_>>(),
        )
    {
        return;
    }
    for (name, path) in installed {
        let sites = real_sites(name);
        let kept = Inspection::of(original(name), &sites);
        let patched = Inspection::of(fs::read(&path).unwrap(), &sites);
        assert_eq!(kept.state, FileState::Original, "{name}");
        assert_ne!(
            patched.state,
            FileState::Original,
            "{name} is not patched in the install"
        );
        let mut masked = kept.site_ranges();
        masked.extend(patched.site_ranges());
        assert_eq!(
            macho::same_build(&kept.data, &patched.data, &masked),
            Ok(()),
            "{name}"
        );

        // One byte changed inside __text, away from every site.
        let text = macho::Image::parse(&patched.data)
            .unwrap()
            .section("__TEXT", "__text")
            .unwrap()
            .file_range();
        let spot = text.start + 0x100;
        assert!(masked.iter().all(|m| !m.contains(&spot)));
        let mut other = patched.data.clone();
        other[spot] ^= 0xFF;
        assert!(
            macho::same_build(&kept.data, &other, &masked).is_err(),
            "{name}"
        );
    }
}

#[test]
fn another_build_is_left_alone_and_nothing_is_kept() {
    if !have_originals("another_build") {
        return;
    }
    let t = Tree::original();
    t.write_at("winemac.so", 0x11440, &[0]); // inside the site
    fs::write(t.file("win32u.so"), b"not a mach-o file").unwrap();
    t.write_at("D3DMetal", 0x484F90, &[0]); // inside the driver string
    let before = t.snapshot();
    let mut reports = t.apply_wine().files;
    reports.extend(t.apply_d3dmetal().files);
    assert!(
        reports
            .iter()
            .all(|f| matches!(f.outcome, Outcome::Refused { .. })),
        "{reports:?}"
    );
    assert_eq!(t.snapshot(), before);
    assert!(!t.engine.paths().keep_root.exists());

    // Kept originals are never copied onto these builds either.
    for name in BINARIES {
        let kept = t.kept(name);
        fs::create_dir_all(kept.parent().unwrap()).unwrap();
        fs::copy(originals().join(name), kept).unwrap();
    }
    let mut reports = t.restore_wine().files;
    reports.extend(t.restore_d3dmetal().files);
    assert!(
        reports
            .iter()
            .all(|f| matches!(f.outcome, Outcome::Refused { .. })),
        "{reports:?}"
    );
    assert_eq!(t.snapshot(), before);
}

#[test]
fn restore_refuses_a_kept_file_that_is_not_an_original() {
    if !have_originals("kept_not_original") {
        return;
    }
    let t = Tree::original();
    t.apply_wine();
    fs::copy(t.file("winemac.so"), t.kept("winemac.so")).unwrap();
    let before = t.read("winemac.so");
    let report = t.restore_wine();
    let Outcome::Refused { reason } = &report.files[0].outcome else {
        panic!("restored a patched kept file: {report:?}");
    };
    assert!(reason.contains("not an original"), "{reason}");
    assert_eq!(t.read("winemac.so"), before);
}

#[test]
fn partly_patched_file_is_completed_and_the_kept_original_survives() {
    if !have_originals("partly_patched") {
        return;
    }
    let t = Tree::original();
    let kept = t.kept("D3DMetal");
    fs::create_dir_all(kept.parent().unwrap()).unwrap();
    fs::copy(originals().join("D3DMetal"), &kept).unwrap();
    t.write_at("D3DMetal", 0x17C589, &99_999u32.to_le_bytes()); // driver number only
    let report = t.apply_d3dmetal();
    assert_eq!(report.files[0].before, FileState::PartlyPatched);
    assert_eq!(report.files[0].outcome, Outcome::Patched);
    assert_eq!(at(&t.read("D3DMetal"), 0x17CC52, 8), b"RTX 5090");
    assert_eq!(fs::read(&kept).unwrap(), original("D3DMetal"));
}

#[test]
fn missing_files_are_reported() {
    if !have_originals("missing") {
        return;
    }
    let t = Tree::original();
    fs::remove_file(t.file("winemac.so")).unwrap();
    fs::remove_file(t.file("win32u.so")).unwrap();
    let report = t.apply_wine();
    assert!(report.files.iter().all(|f| f.before == FileState::Missing));
    assert_eq!(report.summary, Summary::Missing);
}

#[test]
fn signature_locator_finds_crossover_s_site_and_refuses_yaagl_s_build() {
    if !have(
        "signature",
        &[originals().join("winemac.so"), yaagl_winemac()],
    ) {
        return;
    }
    let sites = real_sites("winemac.so");
    let crossover = Inspection::of(original("winemac.so"), &sites);
    assert_eq!(crossover.state, FileState::Original);
    assert_eq!(crossover.site_ranges(), vec![0x11438..0x11438 + 86]);

    let yaagl = Inspection::of(fs::read(yaagl_winemac()).unwrap(), &sites);
    let FileState::Unrecognised { reason, .. } = yaagl.state else {
        panic!("accepted Yaagl's winemac.so: {:?}", yaagl.state);
    };
    assert!(reason.contains("code around it was not found"), "{reason}");
}

#[test]
fn same_named_bundles_of_different_builds_keep_their_own_originals() {
    if !have_originals("same_name") {
        return;
    }
    let first = Tree::original();
    let second = Tree::original();
    // The second is another build of another version, picked by hand from
    // elsewhere: one byte of code differs and its version says so.
    let text = macho::Image::parse(&original("winemac.so"))
        .unwrap()
        .section("__TEXT", "__text")
        .unwrap()
        .file_range();
    let byte = second.read("winemac.so")[text.start + 0x100];
    second.write_at("winemac.so", text.start + 0x100, &[byte ^ 0xFF]);
    let info = second.app().join("Contents/Info.plist");
    let mut plist = plist::Value::from_file(&info).unwrap();
    plist
        .as_dictionary_mut()
        .unwrap()
        .insert("CFBundleVersion".into(), "27.0.0.99999".into());
    plist.to_file_xml(&info).unwrap();
    let shared = Engine::new(first.engine.paths().clone()).with_process_probe(Box::new(Idle));
    let second_install = shared.inspect_crossover(second.app()).unwrap();
    let first_bytes = first.read("winemac.so");
    let second_bytes = second.read("winemac.so");
    assert_ne!(first_bytes, second_bytes);

    for install in [&first.install, &second_install] {
        let report = shared.apply_wine_identity(install, &ID).unwrap();
        assert_eq!(report.files[0].outcome, Outcome::Patched, "{report:?}");
    }
    for install in [&first.install, &second_install] {
        let report = shared.restore_wine_identity(install, &ID).unwrap();
        assert!(
            matches!(report.files[0].outcome, Outcome::Restored { .. }),
            "{report:?}"
        );
    }
    assert_eq!(first.read("winemac.so"), first_bytes);
    assert_eq!(second.read("winemac.so"), second_bytes);
}

#[test]
fn patched_file_left_unsigned_is_reported_and_repaired() {
    if !have_originals("unsigned") {
        return;
    }
    let t = Tree::original();
    // Patched bytes in place without a signature, as a stop between writing
    // and signing would leave them: winemac.so and the D3DMetal framework.
    for name in ["winemac.so", "D3DMetal"] {
        let sites = real_sites(name);
        let mut data = original(name);
        let inspection = Inspection::of(data.clone(), &sites);
        for (site, range) in sites.iter().zip(inspection.site_ranges()) {
            data[range].copy_from_slice(&site.current);
        }
        fs::write(t.file(name), data).unwrap();
    }
    assert!(!verifies(&t.file("winemac.so")));
    assert!(!verifies(&t.app().join(FRAMEWORK)));

    let wine = t.engine.wine_identity_status(&t.install, &ID).unwrap();
    assert_eq!(wine.files[0].before, FileState::PatchedUnsigned);
    assert_eq!(wine.summary, Summary::PatchedUnsigned);
    let gptk = &t.install.gptk[0];
    let d3dm = t
        .engine
        .d3dmetal_identity_status(&t.install, gptk, &ID)
        .unwrap();
    assert_eq!(d3dm.summary, Summary::PatchedUnsigned);

    let report = t.apply_wine();
    assert_eq!(report.files[0].outcome, Outcome::Resigned);
    assert_eq!(t.apply_d3dmetal().files[0].outcome, Outcome::Resigned);
    assert!(verifies(&t.file("winemac.so")));
    assert!(verifies(&t.app().join(FRAMEWORK)));
    assert_eq!(t.apply_d3dmetal().summary, Summary::Patched);
}

const D3DMETAL_BOTTLE: &str = "[EnvironmentVariables]\n\"CX_GRAPHICS_BACKEND\" = \"d3dmetal\"\n";
const DXMT_BOTTLE: &str =
    "[EnvironmentVariables]\n\"CX_GRAPHICS_BACKEND\" = \"dxmt\"\n\"DXMT_ENABLE_NVEXT\" = \"1\"\n";

impl Tree {
    fn bottles(&self) -> Vec<PathBuf> {
        [("D3DMetal", D3DMETAL_BOTTLE), ("DXMT", DXMT_BOTTLE)]
            .iter()
            .map(|(name, conf)| {
                let dir = self.dir.path().join("Bottles").join(name);
                fs::create_dir_all(&dir).unwrap();
                fs::write(dir.join("cxbottle.conf"), conf).unwrap();
                dir
            })
            .collect()
    }
}

fn conf(bottle: &Path) -> String {
    fs::read_to_string(bottle.join("cxbottle.conf")).unwrap()
}

#[test]
fn whole_apply_and_restore_jobs_on_a_copy() {
    if !have_originals("jobs") {
        return;
    }
    let t = Tree::original();
    let bottles = t.bottles();
    let report = t
        .engine
        .apply_identity(
            t.app(),
            &bottles,
            crate::Card::Rtx5090,
            &crate::jobs::NoSink,
        )
        .unwrap();
    assert_eq!(
        report.runner.outcome,
        crate::TargetOutcome::Done,
        "{report:?}"
    );
    assert_eq!(report.runner.wine.summary, Summary::Patched);
    assert_eq!(report.runner.gptk.len(), 1);
    assert_eq!(report.runner.gptk[0].report.summary, Summary::Patched);
    for b in &report.bottles {
        assert_eq!(b.outcome, crate::TargetOutcome::Done, "{b:?}");
        assert_eq!(b.identity, crate::BottleIdentity::Set);
    }
    assert!(conf(&bottles[0]).contains("\"D3DM_DEVICE_ID\" = \"0x2B85\""));
    assert!(conf(&bottles[1]).contains("dxgi.customDeviceId=2B85"));
    // A second apply does only what is missing: nothing.
    let again = t
        .engine
        .apply_identity(
            t.app(),
            &bottles,
            crate::Card::Rtx5090,
            &crate::jobs::NoSink,
        )
        .unwrap();
    assert_eq!(again.runner.outcome, crate::TargetOutcome::Unchanged);
    assert!(
        again
            .bottles
            .iter()
            .all(|b| b.outcome == crate::TargetOutcome::Unchanged)
    );

    let report = t
        .engine
        .restore_identity(t.app(), &bottles, &crate::jobs::NoSink)
        .unwrap();
    assert_eq!(
        report.runner.outcome,
        crate::TargetOutcome::Done,
        "{report:?}"
    );
    assert_eq!(report.runner.wine.summary, Summary::Original);
    assert!(
        report
            .bottles
            .iter()
            .all(|b| b.outcome == crate::TargetOutcome::Done)
    );
    assert_eq!(conf(&bottles[0]), D3DMETAL_BOTTLE);
    assert_eq!(conf(&bottles[1]), DXMT_BOTTLE);
    for name in BINARIES {
        assert_eq!(t.read(name), original(name), "{name}");
    }
}

#[test]
fn restore_keeps_bottles_while_another_install_still_reports_the_identity() {
    if !have_originals("family") {
        return;
    }
    let first = Tree::original();
    let second = Tree::original();
    let bottles = first.bottles();
    let mut paths = first.engine.paths().clone();
    paths.applications = vec![
        first.dir.path().to_path_buf(),
        second.dir.path().to_path_buf(),
    ];
    let engine = Engine::new(paths).with_process_probe(Box::new(Idle));
    engine
        .apply_identity(
            first.app(),
            &bottles,
            crate::Card::Rtx5090,
            &crate::jobs::NoSink,
        )
        .unwrap();
    engine
        .apply_identity(
            second.app(),
            &[],
            crate::Card::Rtx5090,
            &crate::jobs::NoSink,
        )
        .unwrap();
    let report = engine
        .restore_identity(first.app(), &bottles, &crate::jobs::NoSink)
        .unwrap();
    assert_eq!(report.runner.outcome, crate::TargetOutcome::Done);
    for b in &report.bottles {
        let crate::TargetOutcome::Refused { reason } = &b.outcome else {
            panic!("bottle stripped while another install reports the identity: {b:?}");
        };
        assert!(reason.contains("still reports"), "{reason}");
        assert_eq!(b.identity, crate::BottleIdentity::Set);
    }
}

/// D3DMetal 3.0 inside a GPTK folder, relative to it.
const D3DMETAL_3_BINARY: &str = "external/D3DMetal.framework/Versions/A/D3DMetal";
/// Where Preview keeps D3DMetal 3.0, and where CrossOver 26.3 does.
const PREVIEW_GPTK3: &str = "Contents/SharedSupport/CrossOver/lib/apple_gptk3";
const CROSSOVER_26_GPTK: &str = "Contents/SharedSupport/CrossOver/lib64/apple_gptk";
/// The build of CrossOver 26.3 the 26.3 tests were written against.
const CROSSOVER_26_VERSION: &str = "26.3.0.39832";

fn crossover_26_app() -> PathBuf {
    input("CUVEE_CROSSOVER_26_APP")
}

/// Copies the folder `from` to `to` with ditto, which keeps the
/// framework's links and signature.
fn ditto(from: &Path, to: &Path) {
    let status = Command::new("/usr/bin/ditto")
        .arg(from)
        .arg(to)
        .status()
        .unwrap();
    assert!(status.success());
}

/// D3DMetal 3.0 as Apple ships it: the bytes at every site, and the
/// default record's vendor, which no site touches.
fn assert_d3dmetal_3_original(d: &[u8]) {
    let driver = 56_109u32.to_le_bytes();
    assert_eq!(at(d, 0x12CA33, 4), driver);
    assert_eq!(at(d, 0x12CAEA, 4), driver);
    assert_eq!(at(d, 0x12CA39, 8), b"r560_88-");
    assert_eq!(at(d, 0x12CAF0, 8), b"r560_88-");
    assert_eq!(at(d, 0x12CA48, 4), b"-11\0");
    assert_eq!(at(d, 0x12CAFE, 4), b"-11\0");
    assert_eq!(at(d, 0x12DE85, 8), b"RTX 4090");
    assert_eq!(at(d, 0x325F7C, 13), b"30.0.15.1233\0");
    assert_eq!(at(d, 0x38B958, 8), 0x66AFu64.to_le_bytes());
    assert_eq!(at(d, 0x38B950, 8), 0x1002u64.to_le_bytes());
}

/// D3DMetal 3.0 made to report [`ID`]; the vendor stays Apple's.
fn assert_d3dmetal_3_patched(d: &[u8]) {
    let driver = 99_999u32.to_le_bytes();
    assert_eq!(at(d, 0x12CA33, 4), driver);
    assert_eq!(at(d, 0x12CAEA, 4), driver);
    // The branch, then its end store, NUL from the terminator on.
    assert_eq!(at(d, 0x12CA39, 8), b"r999_99\0");
    assert_eq!(at(d, 0x12CAF0, 8), b"r999_99\0");
    assert_eq!(at(d, 0x12CA48, 4), [0; 4]);
    assert_eq!(at(d, 0x12CAFE, 4), [0; 4]);
    assert_eq!(at(d, 0x12CC5D, 8), [0xB0, 0x01, 0, 0, 0x02, 0, 0, 0]);
    assert_eq!(at(d, 0x12DE85, 8), b"RTX 5090");
    assert_eq!(at(d, 0x325F7C, 13), b"32.0.19.9999\0");
    assert_eq!(at(d, 0x38B958, 8), 0x2B85u64.to_le_bytes());
    assert_eq!(at(d, 0x38B950, 8), 0x1002u64.to_le_bytes());
}

/// Where the disassembly of D3DMetal 4.0b3 and of 3.0 has each site, in
/// the order [`sites::d3dmetal`] and [`sites::d3dmetal_3`] list them.
const D3DMETAL_4_SITES: [usize; 9] = [
    0x17_C585, 0x17_C58D, 0x17_C5D9, 0x17_CC50, 0x17_C5AC, 0x17_C5B2, 0x4E_F530, 0x48_4F8E,
    0x4E_F540,
];
const D3DMETAL_3_SITES: [usize; 10] = [
    0x12_CA2F, 0x12_CA37, 0x12_CC5B, 0x12_DE83, 0x12_CAE8, 0x12_CAEE, 0x12_CA45, 0x12_CAFB,
    0x32_5F7C, 0x38_B958,
];

#[test]
fn d3dmetal_s_sites_are_found_by_their_code_where_the_disassembly_has_them() {
    let builds = [
        (
            originals().join("D3DMetal"),
            sites::d3dmetal(&ID, &[]).unwrap(),
            &D3DMETAL_4_SITES[..],
        ),
        (
            real_app().join(PREVIEW_GPTK3).join(D3DMETAL_3_BINARY),
            sites::d3dmetal_3(&ID, &[]).unwrap(),
            &D3DMETAL_3_SITES[..],
        ),
        (
            crossover_26_app()
                .join(CROSSOVER_26_GPTK)
                .join(D3DMETAL_3_BINARY),
            sites::d3dmetal_3(&ID, &[]).unwrap(),
            &D3DMETAL_3_SITES[..],
        ),
    ];
    for (path, sites, expected) in builds {
        if !have("d3dmetal_sites", std::slice::from_ref(&path))
            || !as_shipped("d3dmetal_sites", [&*path])
        {
            continue;
        }
        let inspection = Inspection::of(fs::read(&path).unwrap(), &sites);
        assert_eq!(inspection.state, FileState::Original, "{}", path.display());
        let starts: Vec<usize> = inspection.site_ranges().iter().map(|r| r.start).collect();
        assert_eq!(starts, expected, "{}", path.display());
    }
}

#[test]
fn runner_view_and_jobs_cover_d3dmetal_3_beside_4_0b3() {
    let gptk3 = real_app().join(PREVIEW_GPTK3);
    if !have_originals("runner_view") || !have("runner_view", std::slice::from_ref(&gptk3)) {
        return;
    }
    let t = Tree::original();
    let copy = t.app().join(PREVIEW_GPTK3);
    ditto(&gptk3, &copy);
    let original_3 = fs::read(copy.join(D3DMETAL_3_BINARY)).unwrap();
    assert_d3dmetal_3_original(&original_3);
    let runners = t.engine.runners();
    assert_eq!(runners.len(), 1);
    let r = &runners[0];
    assert_eq!(r.wine_version.as_deref(), Some("11.21"));
    assert_eq!(r.version.as_deref(), Some("27.0.0.41303"));
    assert_eq!(r.wine.summary, Summary::Original);
    let versions: Vec<_> = r.gptk.iter().map(|g| g.d3dmetal_version.clone()).collect();
    assert_eq!(
        versions,
        vec![Some("4.0b3".to_owned()), Some("3.0".to_owned())]
    );
    assert_eq!(r.gptk[0].identity.summary, Summary::Original);
    assert_eq!(r.gptk[1].identity.summary, Summary::Original);

    // The job covers both folders and keeps each original apart.
    let report = t
        .engine
        .apply_identity(t.app(), &[], crate::Card::Rtx5090, &crate::jobs::NoSink)
        .unwrap();
    assert_eq!(
        report.runner.outcome,
        crate::TargetOutcome::Done,
        "{report:?}"
    );
    assert_eq!(report.runner.gptk.len(), 2);
    assert!(
        report
            .runner
            .gptk
            .iter()
            .all(|g| g.report.summary == Summary::Patched),
        "{report:?}"
    );
    assert_d3dmetal_3_patched(&fs::read(copy.join(D3DMETAL_3_BINARY)).unwrap());
    assert!(verifies(&copy.join("external/D3DMetal.framework")));
    let kept = t
        .engine
        .paths()
        .originals("CrossOver Preview", &t.install.version)
        .join(PREVIEW_GPTK3)
        .join(D3DMETAL_3_BINARY);
    assert_eq!(fs::read(kept).unwrap(), original_3);
    assert_eq!(fs::read(t.kept("D3DMetal")).unwrap(), original("D3DMetal"));

    let report = t
        .engine
        .restore_identity(t.app(), &[], &crate::jobs::NoSink)
        .unwrap();
    assert_eq!(
        report.runner.outcome,
        crate::TargetOutcome::Done,
        "{report:?}"
    );
    assert_eq!(fs::read(copy.join(D3DMETAL_3_BINARY)).unwrap(), original_3);
    assert_eq!(t.read("D3DMetal"), original("D3DMetal"));
    assert!(verifies(&copy.join("external/D3DMetal.framework")));
}

/// A CrossOver 26.3-shaped bundle holding a copy of its GPTK folder alone,
/// found by an engine that sees only this bundle.
struct Tree26 {
    _dir: TempDir,
    engine: Engine,
    install: CrossOverInstall,
}

impl Tree26 {
    fn new() -> Tree26 {
        let dir = tempdir();
        let app = dir.path().join("CrossOver.app");
        let gptk = app.join(CROSSOVER_26_GPTK);
        fs::create_dir_all(gptk.parent().unwrap()).unwrap();
        let mut info = plist::Dictionary::new();
        info.insert(
            "CFBundleIdentifier".into(),
            "com.codeweavers.CrossOver".into(),
        );
        info.insert("CFBundleVersion".into(), CROSSOVER_26_VERSION.into());
        plist::Value::Dictionary(info)
            .to_file_xml(app.join("Contents/Info.plist"))
            .unwrap();
        ditto(&crossover_26_app().join(CROSSOVER_26_GPTK), &gptk);
        let mut paths = Paths::under_home(&dir.path().join("home"));
        paths.legacy_keep_roots = vec![dir.path().join("legacy")];
        paths.applications = vec![dir.path().to_path_buf()];
        paths.bottle_dir = dir.path().join("Bottles");
        let engine = Engine::new(paths).with_process_probe(Box::new(Idle));
        let install = engine.inspect_crossover(&app).unwrap();
        Tree26 {
            _dir: dir,
            engine,
            install,
        }
    }

    fn d3dmetal(&self) -> PathBuf {
        self.install
            .app
            .join(CROSSOVER_26_GPTK)
            .join(D3DMETAL_3_BINARY)
    }
}

#[test]
fn crossover_26_s_d3dmetal_3_is_patched_kept_and_restored() {
    let real = crossover_26_app();
    let gptk = real.join(CROSSOVER_26_GPTK);
    if !have("crossover_26", std::slice::from_ref(&gptk))
        || !as_shipped("crossover_26", [&*gptk.join(D3DMETAL_3_BINARY)])
    {
        return;
    }
    let real_version = crate::crossover::inspect(&real).unwrap().version;
    assert_eq!(
        real_version, CROSSOVER_26_VERSION,
        "the 26.3 tests know this build"
    );
    let t = Tree26::new();
    let original_3 = fs::read(t.d3dmetal()).unwrap();
    assert_d3dmetal_3_original(&original_3);
    let [gptk] = t.install.gptk.as_slice() else {
        panic!("{:?}", t.install.gptk);
    };
    assert_eq!(gptk.dir, t.install.app.join(CROSSOVER_26_GPTK));
    assert_eq!(gptk.d3dmetal_version.as_deref(), Some("3.0"));

    let report = t
        .engine
        .apply_d3dmetal_identity(&t.install, gptk, &ID)
        .unwrap();
    assert_eq!(outcomes(&report), vec![Outcome::Patched], "{report:?}");
    assert_d3dmetal_3_patched(&fs::read(t.d3dmetal()).unwrap());
    assert!(verifies(&gptk.dir.join("external/D3DMetal.framework")));
    let kept = t
        .engine
        .paths()
        .originals("CrossOver", CROSSOVER_26_VERSION)
        .join(CROSSOVER_26_GPTK)
        .join(D3DMETAL_3_BINARY);
    assert_eq!(fs::read(kept).unwrap(), original_3);
    let again = t
        .engine
        .apply_d3dmetal_identity(&t.install, gptk, &ID)
        .unwrap();
    assert_eq!(outcomes(&again), vec![Outcome::Unchanged], "{again:?}");

    let report = t
        .engine
        .restore_d3dmetal_identity(&t.install, gptk, &ID)
        .unwrap();
    assert_eq!(
        outcomes(&report),
        vec![Outcome::Restored {
            signature_verified: true
        }],
        "{report:?}"
    );
    assert_eq!(fs::read(t.d3dmetal()).unwrap(), original_3);
    assert!(verifies(&gptk.dir.join("external/D3DMetal.framework")));
}

#[test]
fn gptk_3_goes_into_crossover_26_and_restore_puts_crossover_s_own_back() {
    use crate::gptk::install::{self as gptk_install, Done, Work};
    use crate::gptk::tree::Manifest;
    use crate::gptk::{GptkVersion, Payload};
    use crate::patch::Codesign;

    let real = crossover_26_app().join(CROSSOVER_26_GPTK);
    if !have("gptk_into_26", std::slice::from_ref(&real))
        || !as_shipped("gptk_into_26", [&*real.join(D3DMETAL_3_BINARY)])
    {
        return;
    }
    let t = Tree26::new();
    let dir = t.install.app.join(CROSSOVER_26_GPTK);
    let shipped = Manifest::of_tree(&dir, None).unwrap();
    // An image laid out as Apple's, of 26.3's own files: Apple signed its
    // D3DMetal, and its DLLs are GPTK 3.0's set.
    let image = tempdir();
    for folder in ["external", "wine"] {
        ditto(
            &real.join(folder),
            &image.path().join("redist/lib").join(folder),
        );
    }
    let payload = Payload::open(image.path(), &Codesign).unwrap();
    assert!(!payload.nvngx_on_metalfx);

    let chain = crate::signing::testing::identity();
    let d3dmetal = |dir: &Path| gptk_install::d3dmetal_of(t.engine.paths(), &t.install, &ID, dir);
    let work = Work {
        paths: t.engine.paths(),
        install: &t.install,
        d3dmetal: &d3dmetal,
        signer: &Codesign,
        log: &|line: &str| eprintln!("gptk_into_26: {line}"),
    };
    let version = GptkVersion::parse("3.0").unwrap();
    let done = gptk_install::install(&work, &payload, &version, &Codesign, chain).unwrap();
    assert_eq!(done, Done::Changed);
    // 26.3's DLLs carry a signature already, so they go in as they are.
    let dlls = gptk_install::dlls(&dir, Some(chain.root()));
    assert_eq!(dlls.len(), 6, "{dlls:?}");
    assert!(
        dlls.iter()
            .all(|d| d.state == crate::authenticode::SignatureState::Others),
        "{dlls:?}"
    );
    // The new tree's D3DMetal 3.0 has the identity, signed, its vendor
    // Apple's.
    assert_d3dmetal_3_patched(&fs::read(t.d3dmetal()).unwrap());
    assert!(verifies(&dir.join("external/D3DMetal.framework")));
    assert_ne!(Manifest::of_tree(&dir, None).unwrap(), shipped);

    let done = gptk_install::restore(&work).unwrap();
    assert_eq!(done, Done::Changed);
    assert_eq!(Manifest::of_tree(&dir, None).unwrap(), shipped);
}

/// Apple's GPTK image's `redist/lib`, read in place.
fn gptk_image() -> PathBuf {
    input("CUVEE_GPTK_IMAGE")
}

/// Where a CrossOver 27 keeps the GPTK folder its Wine loads.
const CROSSOVER_27_GPTK: &str = "Contents/SharedSupport/CrossOver/lib/apple_gptk";

/// A CrossOver bundle of the build at `app` holding copies of its GPTK
/// folder at `gptk` and of the CrossArchitecture folder beside it, if any,
/// found by an engine that sees only this bundle.
struct GptkCopy {
    _dir: TempDir,
    engine: Engine,
    install: CrossOverInstall,
    gptk: PathBuf,
}

impl GptkCopy {
    fn new(app: &Path, gptk: &str) -> GptkCopy {
        let dir = tempdir();
        let copy = dir.path().join(app.file_name().unwrap());
        fs::create_dir_all(copy.join("Contents")).unwrap();
        fs::copy(
            app.join("Contents/Info.plist"),
            copy.join("Contents/Info.plist"),
        )
        .unwrap();
        let real = app.join(gptk);
        ditto(&real, &copy.join(gptk));
        let cross = crate::gptk::install::cross_dir(&real);
        if cross.is_dir() {
            ditto(&cross, &crate::gptk::install::cross_dir(&copy.join(gptk)));
        }
        let mut paths = Paths::under_home(&dir.path().join("home"));
        paths.legacy_keep_roots = vec![dir.path().join("legacy")];
        paths.applications = vec![dir.path().to_path_buf()];
        paths.bottle_dir = dir.path().join("Bottles");
        let engine = Engine::new(paths).with_process_probe(Box::new(Idle));
        let install = engine.inspect_crossover(&copy).unwrap();
        GptkCopy {
            _dir: dir,
            engine,
            gptk: copy.join(gptk),
            install,
        }
    }
}

/// Installs GPTK 4.0 beta 4 from Apple's image into a copy of the GPTK
/// folder at `gptk` in the CrossOver at `app`, checks what went in, and
/// restores, checking CrossOver's own folders are back whole.
fn gptk_4b4_into(test: &str, app: &Path, gptk: &str) {
    use crate::authenticode::SignatureState;
    use crate::gptk::install::{self as gptk_install, Done, Work, cross_dir};
    use crate::gptk::tree::Manifest;
    use crate::gptk::{GptkVersion, Payload};
    use crate::patch::Codesign;

    let image = gptk_image();
    if !have(test, &[app.join(gptk), image.clone()]) {
        return;
    }
    let Some(volume) = image
        .ancestors()
        .nth(2)
        .filter(|v| v.join("redist/lib") == image)
    else {
        println!("SKIPPED {test}: CUVEE_GPTK_IMAGE is not an image's redist/lib");
        return;
    };
    let t = GptkCopy::new(app, gptk);
    let cross = cross_dir(&t.gptk);
    let had_cross = cross.is_dir();
    let shipped = Manifest::of_tree(&t.gptk, None).unwrap();
    let shipped_cross = had_cross.then(|| Manifest::of_tree(&cross, None).unwrap());
    let payload = Payload::open(volume, &Codesign).unwrap();
    assert!(payload.arm, "beta 4 carries the Arm half");

    let chain = crate::signing::testing::identity();
    let d3dmetal = |dir: &Path| gptk_install::d3dmetal_of(t.engine.paths(), &t.install, &ID, dir);
    let work = Work {
        paths: t.engine.paths(),
        install: &t.install,
        d3dmetal: &d3dmetal,
        signer: &Codesign,
        log: &|line: &str| println!("{test}: {line}"),
    };
    let version = GptkVersion::parse("4.0 beta 4").unwrap();
    let done = gptk_install::install(&work, &payload, &version, &Codesign, chain).unwrap();
    assert_eq!(done, Done::Changed);

    // D3DMetal is universal, each slice's sites found once and patched,
    // and the framework is signed.
    let target = d3dmetal(&t.gptk).unwrap();
    let data = fs::read(&target.installed.binary).unwrap();
    let slices: Vec<_> = macho::slices(&data)
        .unwrap()
        .iter()
        .map(|s| s.cpu)
        .collect();
    let inspection = Inspection::of_layouts(data, &target.layouts);
    println!(
        "{test}: D3DMetal slices {slices:x?}, {:?}, {} sites",
        inspection.state,
        inspection.site_ranges().len()
    );
    assert_eq!(inspection.state, FileState::Patched);
    assert_eq!(slices.len(), 2);
    assert!(verifies(&t.gptk.join("external/D3DMetal.framework")));
    // Both halves' DLLs went in, signed by Cuvee where Apple left them
    // unsigned.
    let dlls = gptk_install::dlls(&t.gptk, Some(chain.root()));
    let labels: Vec<_> = dlls.iter().map(|d| d.label.as_str()).collect();
    println!("{test}: DLLs {labels:?}");
    assert!(
        labels.iter().any(|l| l.starts_with("aarch64-windows/")),
        "{labels:?}"
    );
    assert!(
        dlls.iter()
            .all(|d| matches!(d.state, SignatureState::Ours | SignatureState::Others)),
        "{dlls:?}"
    );
    // CrossArchitecture goes in only beside CrossOver's own.
    assert_eq!(cross.is_dir(), had_cross);
    if let Some(shipped_cross) = &shipped_cross {
        assert_ne!(&Manifest::of_tree(&cross, None).unwrap(), shipped_cross);
        assert!(verifies(
            &cross.join("external/CrossArchitecture.framework")
        ));
    }
    println!(
        "{test}: installed; CrossArchitecture {}",
        if had_cross { "replaced" } else { "left absent" }
    );

    let done = gptk_install::restore(&work).unwrap();
    assert_eq!(done, Done::Changed);
    assert_eq!(Manifest::of_tree(&t.gptk, None).unwrap(), shipped);
    assert_eq!(
        had_cross.then(|| Manifest::of_tree(&cross, None).unwrap()),
        shipped_cross
    );
    println!("{test}: restored; CrossOver's own folders are back whole");
}

#[test]
fn gptk_4b4_goes_into_crossover_26_and_restore_puts_crossover_s_own_back() {
    gptk_4b4_into("gptk_4b4_into_26", &crossover_26_app(), CROSSOVER_26_GPTK);
}

#[test]
fn gptk_4b4_goes_into_crossover_27_and_restore_puts_crossover_s_own_back() {
    gptk_4b4_into("gptk_4b4_into_27", &real_app(), CROSSOVER_27_GPTK);
}

fn yaagl_win32u() -> PathBuf {
    yaagl_winemac().with_file_name("win32u.so")
}

#[test]
fn yaagl_layout_is_found_in_yaagl_s_wine_and_refused_in_crossover_s() {
    if !have(
        "yaagl_layout",
        &[
            originals().join("winemac.so"),
            yaagl_winemac(),
            yaagl_win32u(),
        ],
    ) {
        return;
    }
    let sites = sites::yaagl_winemac(&GpuIdentity::YAAGL, &[]).unwrap();
    let yaagl = Inspection::of(fs::read(yaagl_winemac()).unwrap(), &sites);
    assert_eq!(yaagl.state, FileState::Original);
    assert_eq!(
        yaagl.site_ranges(),
        vec![0x144EF..0x144F1, 0x14502..0x14560]
    );
    let crossover = Inspection::of(original("winemac.so"), &sites);
    assert!(matches!(crossover.state, FileState::Unrecognised { .. }));
    let win32u = Inspection::of(
        fs::read(yaagl_win32u()).unwrap(),
        &sites::win32u(&GpuIdentity::YAAGL, &[]).unwrap(),
    );
    assert_eq!(win32u.state, FileState::Original);
    assert_eq!(win32u.site_ranges(), vec![0x1C6483..0x1C6483 + 13]);
}

fn yaagl_app() -> PathBuf {
    input("CUVEE_YAAGL_APP")
}

#[test]
fn yaagl_s_launcher_names_the_backend_of_its_wine_builds() {
    use crate::Backend;
    use crate::yaagl::launcher;
    let app = yaagl_app();
    if !have("yaagl_backend", &[app.join(launcher::RESOURCES)]) {
        return;
    }
    let apps = [app];
    assert_eq!(
        launcher::render_backend(&apps, "11.8-dxmt-signed-experimental"),
        Some(Backend::Dxmt)
    );
    assert_eq!(
        launcher::render_backend(&apps, "9.9-dxmt"),
        Some(Backend::Dxmt)
    );
    assert_eq!(launcher::render_backend(&apps, "no-such-build"), None);
}

#[test]
fn yaagl_s_runner_view_reads_its_launcher_beside_it() {
    let app = yaagl_app();
    let data = yaagl_winemac()
        .ancestors()
        .nth(5)
        .map(Path::to_path_buf)
        .unwrap_or_default();
    if !have("yaagl_view", &[app.clone(), data.join("wine")]) {
        return;
    }
    let home = tempdir();
    let mut paths = Paths::under_home(home.path());
    paths.applications = app.parent().map(Path::to_path_buf).into_iter().collect();
    let view = Engine::new(paths).inspect_runner(&data).unwrap();
    assert_eq!(view.kind, crate::RunnerKind::Yaagl);
    assert_eq!(view.wine.files.len(), 4, "{view:?}");
    assert!(view.render_backend.is_some(), "{view:?}");
}

#[test]
fn a_bottle_s_trusted_roots_read_as_wine_saved_them_and_a_root_comes_and_goes() {
    let Some(user_reg) = std::env::var_os("CUVEE_USER_REG").map(PathBuf::from) else {
        eprintln!("SKIPPED trusted_roots: CUVEE_USER_REG is not set (see crate::real)");
        return;
    };
    if !have("trusted_roots", std::slice::from_ref(&user_reg)) {
        return;
    }
    let original = fs::read(&user_reg).unwrap();
    let roots = crate::certstore::saved_roots(&original);
    assert!(
        !roots.is_empty(),
        "no trusted root keys in {}",
        user_reg.display()
    );
    for (name, holds) in &roots {
        assert!(
            holds,
            "{name}: its blob does not hold the certificate it names"
        );
    }

    let dir = tempdir();
    let trust = crate::certstore::RootTrust {
        user_reg: dir.path().join("user.reg"),
        added_record: dir.path().join("keep/trusted-roots"),
    };
    fs::write(&trust.user_reg, &original).unwrap();
    let root = crate::signing::testing::identity().root();
    assert_eq!(trust.set(root).outcome, Outcome::Patched);
    assert_eq!(trust.state(root), FileState::Patched);
    assert_eq!(trust.unset(root).outcome, Outcome::Removed);
    assert_eq!(fs::read(&trust.user_reg).unwrap(), original);
}

/// DXMT v0.80's `nvapi64.dll` as the owner's earlier scripts signed it
/// ("DXMT Code Signing"); the same file without that signature; and that
/// one at Cuvee's identity, which is the owner's probed file without the
/// signature.
const NVAPI_V080_SIGNED: &str = "a910e3fd4426c873326d30d38960fb0bc9d703790031de554edf34fd3b27b506";
const NVAPI_V080: &str = "6bacbc99fd9ddb377d33aad5faa8e69d55b442d426da1f35fa3990d6ed73d7bc";
const NVAPI_V080_PATCHED: &str = "73bb617adffcf5751323e13fac3ba9a9d09a220976df12a32e85a81c05721130";

#[test]
fn dxmt_v0_80_nvapi_is_patched_at_its_three_places_to_the_probed_file() {
    use crate::dxmt::nvapi::{self, NvapiState};
    let Some(path) = std::env::var_os("CUVEE_DXMT_NVAPI").map(PathBuf::from) else {
        eprintln!("SKIPPED dxmt_nvapi: CUVEE_DXMT_NVAPI is not set (see crate::real)");
        return;
    };
    if !have("dxmt_nvapi", std::slice::from_ref(&path)) {
        return;
    }
    let mut data = fs::read(&path).unwrap();
    if crate::digest::sha256_hex(&data) == NVAPI_V080_SIGNED {
        assert_eq!(nvapi::inspect(&data, &ID), NvapiState::Original);
        assert_eq!(
            nvapi::patch(&data, &ID).unwrap_err(),
            "it is signed, and a change would break its signature"
        );
        data = crate::authenticode::without_signature(&data).unwrap();
    }
    if crate::digest::sha256_hex(&data) != NVAPI_V080 {
        eprintln!(
            "SKIPPED dxmt_nvapi: {} is not DXMT v0.80's nvapi64.dll",
            path.display()
        );
        return;
    }
    assert_eq!(nvapi::inspect(&data, &ID), NvapiState::Original);
    let patched = nvapi::patch(&data, &ID).unwrap();
    let changed: Vec<usize> = (0..data.len())
        .filter(|&at| data[at] != patched[at])
        .collect();
    // "RTX 4090", the architecture pair and "r{}_000", where the probe
    // found them.
    let places = [0x207C..0x2084, 0x13B2..0x13BA, 0x10C04A..0x10C052];
    assert!(
        changed
            .iter()
            .all(|at| places.iter().any(|place| place.contains(at)))
    );
    assert_eq!(crate::digest::sha256_hex(&patched), NVAPI_V080_PATCHED);
    assert_eq!(nvapi::inspect(&patched, &ID), NvapiState::Patched);
    assert_eq!(nvapi::patch(&data, &GpuIdentity::YAAGL).unwrap(), data);
}

/// DXMT v0.80's `x86_64-windows/nvapi64.dll` as its release archive
/// (`dxmt-v0.80-builtin.tar.gz`) ships it, unsigned, and that file at
/// Cuvee's identity. Its GetArchInfo loads the architecture from `.rdata`.
const NVAPI_V080_RELEASE: &str = "7c37b66a88aa1fdb08c6035a7fe738af1c1b5eea53af78c4812498d22bef8bc3";
const NVAPI_V080_RELEASE_PATCHED: &str =
    "2bfb6dd7ac828e3cda5fe81b6cf40e2eed2b8e592f9d4dbf8b3d06fea470ce56";

#[test]
fn dxmt_v0_80_release_nvapi_is_patched_at_the_constant_get_arch_info_loads() {
    use crate::dxmt::nvapi::{self, NvapiIdentity, NvapiState};
    use crate::identity::{CROSSOVER_IDENTITIES, Card, YAAGL_IDENTITIES};
    let Some(path) = std::env::var_os("CUVEE_DXMT_NVAPI").map(PathBuf::from) else {
        eprintln!("SKIPPED dxmt_nvapi_release: CUVEE_DXMT_NVAPI is not set (see crate::real)");
        return;
    };
    if !have("dxmt_nvapi_release", std::slice::from_ref(&path)) {
        return;
    }
    let data = fs::read(&path).unwrap();
    if crate::digest::sha256_hex(&data) != NVAPI_V080_RELEASE {
        eprintln!(
            "SKIPPED dxmt_nvapi_release: {} is not DXMT v0.80's released nvapi64.dll",
            path.display()
        );
        return;
    }
    assert_eq!(nvapi::inspect(&data, &ID), NvapiState::Original);
    let patched = nvapi::patch(&data, &ID).unwrap();
    let changed: Vec<usize> = (0..data.len())
        .filter(|&at| data[at] != patched[at])
        .collect();
    // GetFullName's immediate, the branch format and the constant
    // GetArchInfo loads, where the disassembly found them.
    let places = [0x21DC..0x21E4, 0x103ADD..0x103AE5, 0x107F20..0x107F28];
    assert!(
        changed
            .iter()
            .all(|at| places.iter().any(|place| place.contains(at)))
    );
    assert!(
        places
            .iter()
            .all(|place| changed.iter().any(|at| place.contains(at)))
    );
    assert_eq!(
        crate::digest::sha256_hex(&patched),
        NVAPI_V080_RELEASE_PATCHED
    );
    assert_eq!(nvapi::inspect(&patched, &ID), NvapiState::Patched);
    for identities in [&CROSSOVER_IDENTITIES, &YAAGL_IDENTITIES] {
        for card in Card::ALL {
            let patched = nvapi::patch(&data, &identities[card.index()]).unwrap();
            assert_eq!(
                nvapi::tells(&patched, identities),
                NvapiIdentity::Patched { card }
            );
        }
    }
}

/// The f0f9000 build's `x86_64-windows/nvapi64.dll` as DXMT's CI builds
/// it, unsigned, and that file at Cuvee's identity. A copy Cuvee installed
/// is signed, and stripping a signature leaves the PE checksum signing
/// wrote, so only the build's own file has this hash.
const NVAPI_F0F9000: &str = "6f72fd07adc66d4d09c59b44687ac2ce63299b5c6b2687fda5a9b36240bb0efd";
const NVAPI_F0F9000_PATCHED: &str =
    "a4d3081929cfa839ac4c31691df27df6837faaf7217302614ce1c73bcbfa403c";

#[test]
fn dxmt_f0f9000_nvapi_is_patched_at_both_name_places() {
    use crate::dxmt::nvapi::{self, NvapiState};
    let Some(path) = std::env::var_os("CUVEE_DXMT_NVAPI").map(PathBuf::from) else {
        eprintln!("SKIPPED dxmt_nvapi_f0f9000: CUVEE_DXMT_NVAPI is not set (see crate::real)");
        return;
    };
    if !have("dxmt_nvapi_f0f9000", std::slice::from_ref(&path)) {
        return;
    }
    let data = fs::read(&path).unwrap();
    if crate::digest::sha256_hex(&data) != NVAPI_F0F9000 {
        eprintln!(
            "SKIPPED dxmt_nvapi_f0f9000: {} is not DXMT f0f9000's nvapi64.dll",
            path.display()
        );
        return;
    }
    assert_eq!(nvapi::inspect(&data, &ID), NvapiState::Original);
    let patched = nvapi::patch(&data, &ID).unwrap();
    let changed: Vec<usize> = (0..data.len())
        .filter(|&at| data[at] != patched[at])
        .collect();
    // GetFullName's immediate, the architecture pair in GetArchInfo, the
    // branch format and the full name's end in .rdata, where the
    // disassembly found them.
    let places = [
        0x2674..0x267C,
        0x25A0..0x25A8,
        0xB1288..0xB1290,
        0xB1307..0xB130F,
    ];
    assert!(
        changed
            .iter()
            .all(|at| places.iter().any(|place| place.contains(at)))
    );
    assert!(changed.iter().any(|&at| places[0].contains(&at)));
    assert!(changed.iter().any(|&at| places[3].contains(&at)));
    assert_eq!(crate::digest::sha256_hex(&patched), NVAPI_F0F9000_PATCHED);
    assert_eq!(nvapi::inspect(&patched, &ID), NvapiState::Patched);
}

/// SHA-256 of CrossOver 26.3.0.39832's winemac.so and win32u.so as
/// CodeWeavers ships them.
const CROSSOVER_26_WINEMAC: &str =
    "a46e1c63a5096210626d64ef6c62ddea7632f95dbcf437b1a3bf006d43dcf532";
const CROSSOVER_26_WIN32U: &str =
    "2381102e5ee638ccd3f1d5ba3f22d5c7643a357127227027c876a246f541db08";

#[test]
fn crossover_26_wine_is_its_own_known_build() {
    let test = "crossover_26_wine";
    let dir = crossover_26_app().join(WINE_UNIX);
    let (winemac, win32u) = (dir.join("winemac.so"), dir.join("win32u.so"));
    if !have(test, &[winemac.clone(), win32u.clone()]) {
        return;
    }
    let (winemac, win32u) = (fs::read(&winemac).unwrap(), fs::read(&win32u).unwrap());
    if crate::digest::sha256_hex(&winemac) != CROSSOVER_26_WINEMAC
        || crate::digest::sha256_hex(&win32u) != CROSSOVER_26_WIN32U
    {
        eprintln!("SKIPPED {test}: its Wine is not CrossOver 26.3.0.39832's as shipped");
        return;
    }
    // winemac.so: judged by 26.3's layout, the second, and patched there.
    let layouts = sites::winemac_layouts(&ID, &[]).unwrap();
    let seen = Inspection::of_layouts(winemac.clone(), &layouts);
    assert_eq!(seen.state, FileState::Original);
    assert_eq!(seen.layout, 1);
    let mut patched = winemac;
    for (site, range) in layouts[1].iter().zip(seen.site_ranges()) {
        patched[range].copy_from_slice(&site.current);
    }
    let again = Inspection::of_layouts(patched, &layouts);
    assert_eq!((again.state, again.layout), (FileState::Patched, 1));
    // win32u.so: its one site, as in Preview.
    let sites = sites::win32u(&ID, &[]).unwrap();
    assert_eq!(Inspection::of(win32u, &sites).state, FileState::Original);
}

/// Checks the arm64 winemac.so at `file`, patched at `site` for
/// `identity`: disassembled, the site copies the name and stores the ids,
/// and its branch lands on the instruction right after it, whose first
/// instruction is the loop's `tbnz` as shipped. Prints the listing.
fn check_arm64_site(test: &str, file: &Path, site: std::ops::Range<usize>, identity: &GpuIdentity) {
    let patched = fs::read(file).unwrap();
    let text = macho::Image::parse(&patched).unwrap();
    let text = text.section("__TEXT", "__text").unwrap();
    let address = |offset: usize| offset as u64 - u64::from(text.offset) + text.addr;
    let otool = Command::new("/usr/bin/otool")
        .arg("-tv")
        .arg(file)
        .output()
        .unwrap();
    let listing = String::from_utf8(otool.stdout).unwrap();
    let at = |offset: usize| format!("{:016x}\t", address(offset));
    let from = |offset: usize| -> Vec<&str> {
        listing
            .lines()
            .skip_while(|line| !line.starts_with(&at(offset)))
            .collect()
    };
    // Eight instructions, then the name otool reads as instructions too.
    let code = &from(site.start)[..8];
    let after = from(site.end)[0];
    let name = identity.winemac_name().unwrap();
    eprintln!(
        "{test}: {:?} ({} bytes with its NUL), the site's code and the instruction after it:",
        identity.name,
        identity.name.len() + 1
    );
    for line in code.iter().chain([&after]) {
        eprintln!("  {line}");
    }
    let expected = [
        "ldr\tq0, ".to_owned(),
        "stur\tq0, [x26, #0x8]".to_owned(),
        "ldr\tx10, ".to_owned(),
        "str\tx10, [x26, #0x18]".to_owned(),
        format!("mov\tw10, #{:#x}", identity.vendor_id),
        format!("mov\tw11, #{:#x}", identity.device_id),
        "stp\tw10, w11, [x26, #0x88]".to_owned(),
        format!("b\t{:#x}", address(site.end)),
    ];
    for (line, want) in code.iter().zip(&expected) {
        assert!(line.contains(want.as_str()), "{line:?} lacks {want:?}");
    }
    assert!(after.contains("tbnz\tw24, #0x0"), "{after}");
    assert_eq!(&patched[site.end - name.len()..site.end], name.as_slice());
}

/// SHA-256 of CrossOver Preview 27.0.0.41303's arm64 winemac.so and
/// win32u.so as CodeWeavers ships them.
const ARM64_WINEMAC: &str = "1b7e0ef5a407c7b2b64d668eebf8a18a30eec9dcb42840a4d34aeec87de6489d";
const ARM64_WIN32U: &str = "a71559d86bba3965ead5609ec1d80f9ff8dfd26810391bebf9a0a50ad5111a18";
const ARM64_UNIX: &str = "Contents/SharedSupport/CrossOver/lib/wine/aarch64-unix";

#[test]
fn crossover_27_arm64_wine_is_patched_on_a_copy_and_put_back() {
    let test = "crossover_27_arm64_wine";
    let real = real_app().join(ARM64_UNIX);
    let (winemac, win32u) = (real.join("winemac.so"), real.join("win32u.so"));
    if !have(test, &[winemac.clone(), win32u.clone()]) {
        return;
    }
    let shipped = (fs::read(&winemac).unwrap(), fs::read(&win32u).unwrap());
    if crate::digest::sha256_hex(&shipped.0) != ARM64_WINEMAC
        || crate::digest::sha256_hex(&shipped.1) != ARM64_WIN32U
    {
        eprintln!("SKIPPED {test}: its arm64 Wine is not Preview 27.0.0.41303's as shipped");
        return;
    }
    let dir = tempdir();
    let app = dir.path().join(APP_NAME);
    let unix = app.join(ARM64_UNIX);
    fs::create_dir_all(&unix).unwrap();
    fs::create_dir_all(app.join(WINE_UNIX)).unwrap();
    let mut info = plist::Dictionary::new();
    info.insert(
        "CFBundleIdentifier".into(),
        "com.codeweavers.CrossOver".into(),
    );
    info.insert("CFBundleVersion".into(), "27.0.0.41303".into());
    plist::Value::Dictionary(info)
        .to_file_xml(app.join("Contents/Info.plist"))
        .unwrap();
    fs::copy(&winemac, unix.join("winemac.so")).unwrap();
    fs::copy(&win32u, unix.join("win32u.so")).unwrap();
    let mut paths = Paths::under_home(&dir.path().join("home"));
    paths.applications = vec![dir.path().to_path_buf()];
    let engine = Engine::new(paths).with_process_probe(Box::new(Idle));
    let install = engine.inspect_crossover(&app).unwrap();

    // Judged by the arm64 layout, the third, and patched there and signed.
    let layouts = sites::winemac_layouts(&ID, &[]).unwrap();
    let seen = Inspection::of_layouts(shipped.0.clone(), &layouts);
    assert_eq!((seen.state.clone(), seen.layout), (FileState::Original, 2));
    let site = seen.site_ranges()[0].clone();
    let report = engine.apply_wine_identity(&install, &ID).unwrap();
    let arm64: Vec<_> = report
        .files
        .iter()
        .filter(|f| f.label.ends_with("(arm64)"))
        .map(|f| (f.label.as_str(), f.after.clone()))
        .collect();
    assert_eq!(
        arm64,
        [
            ("winemac.so (arm64)", FileState::Patched),
            ("win32u.so (arm64)", FileState::Patched)
        ]
    );
    let patched = fs::read(unix.join("winemac.so")).unwrap();
    assert_eq!(&patched[site.clone()], layouts[2][0].current.as_slice());

    check_arm64_site(test, &unix.join("winemac.so"), site, &ID);

    // Restore puts both files back as shipped.
    engine.restore_wine_identity(&install, &ID).unwrap();
    assert_eq!(fs::read(unix.join("winemac.so")).unwrap(), shipped.0);
    assert_eq!(fs::read(unix.join("win32u.so")).unwrap(), shipped.1);
}

#[test]
fn crossover_27_arm64_winemac_tells_every_card_as_the_x86_64_one_does() {
    use crate::identity::Card;
    use crate::runner::RunnerKind;
    let test = "crossover_27_arm64_winemac_cards";
    let arm64 = real_app().join(ARM64_UNIX).join("winemac.so");
    if !have(test, std::slice::from_ref(&arm64)) {
        return;
    }
    let arm64 = fs::read(&arm64).unwrap();
    if crate::digest::sha256_hex(&arm64) != ARM64_WINEMAC {
        eprintln!("SKIPPED {test}: its arm64 winemac.so is not Preview 27.0.0.41303's as shipped");
        return;
    }
    let dir = tempdir();
    let file = dir.path().join("winemac.so");
    for card in Card::ALL {
        let identity = RunnerKind::CrossOver.identity(card);
        let layouts = sites::winemac_layouts(identity, &[]).unwrap();
        let name = identity.winemac_name().unwrap();
        // arm64: the 56 bytes of the arm64 layout, checked disassembled.
        let seen = Inspection::of_layouts(arm64.clone(), &layouts);
        assert_eq!(seen.layout, 2);
        let site = seen.site_ranges()[0].clone();
        let mut patched = arm64.clone();
        patched[site.clone()].copy_from_slice(&layouts[2][0].current);
        fs::write(&file, &patched).unwrap();
        check_arm64_site(test, &file, site.clone(), identity);
        let told_arm64 = &patched[site.end - name.len()..site.end];
        // x86_64: the same 24 bytes, as the three immediates the x86_64
        // layout's code writes in order.
        let code = &layouts[0][0].current;
        let mut from = 0;
        let mut told_x86_64 = Vec::new();
        for chunk in name.chunks(8) {
            let at = code[from..]
                .windows(chunk.len())
                .position(|window| window == chunk)
                .unwrap()
                + from;
            told_x86_64.extend_from_slice(&code[at..at + chunk.len()]);
            from = at + chunk.len();
        }
        assert_eq!(told_arm64, told_x86_64.as_slice(), "{card:?}");
        assert_eq!(&told_arm64[..identity.name.len()], identity.name.as_bytes());
    }
}

/// SHA-256 of DXMT v0.81's arm64 nvapi64.dll as its release archive ships
/// it, and of the one CrossOver Preview 27.0.0.41303 ships, signed, in
/// `lib/dxmt/aarch64-windows`. Both are ARM64X images.
const DXMT_081_ARM64_NVAPI: &str =
    "5be41672657f59f735c811f1677cd270ffcb1b80b1f74020c04882361cfeac0b";
const PREVIEW_ARM64_NVAPI: &str =
    "98208b2141fa97431588f4aade97e684d231e6b77c84965a653cc551650ce8cb";

/// Patches `data`, an ARM64X nvapi64.dll as DXMT ships it, in memory to
/// every card of every runner kind: each of its three places changes in
/// both views, and nothing else.
fn arm64_nvapi_takes_every_card(test: &str, data: &[u8]) {
    use crate::dxmt::nvapi::{self, NvapiIdentity, NvapiState};
    use crate::identity::Card;
    use crate::runner::RunnerKind;
    assert!(crate::pe::Image::parse(data).unwrap().is_arm64x());
    for runner in RunnerKind::ALL {
        for card in Card::ALL {
            let identity = runner.identity(card);
            assert_eq!(nvapi::inspect(data, identity), NvapiState::Original);
            let patched = nvapi::patch(data, identity).unwrap();
            // An identity DXMT already answers with changes nothing.
            let state = if patched == data {
                NvapiState::Original
            } else {
                NvapiState::Patched
            };
            assert_eq!(nvapi::inspect(&patched, identity), state);
            assert_eq!(
                nvapi::tells(&patched, runner.identities()),
                NvapiIdentity::Patched { card }
            );
            // Changed bytes come in runs, one per place and view, so each
            // run's new bytes are written twice; a place whose bytes are
            // DXMT's for this card changes none.
            let mut runs: Vec<std::ops::Range<usize>> = Vec::new();
            for at in (0..data.len()).filter(|&at| data[at] != patched[at]) {
                match runs.last_mut() {
                    Some(run) if at - run.end < 16 => run.end = at + 1,
                    _ => runs.push(at..at + 1),
                }
            }
            let written: Vec<&[u8]> = runs.iter().map(|run| &patched[run.clone()]).collect();
            assert!(written.len() <= 6, "{test}: {runs:?} changed for {card:?}");
            for run in &written {
                let copies = written.iter().filter(|other| other == &run).count();
                assert_eq!(copies, 2, "{test}: {runs:?} changed for {card:?}");
            }
        }
    }
    eprintln!("{test}: every card of every runner kind written in both views");
}

#[test]
fn dxmt_0_81_arm64_nvapi_is_patched_in_both_views() {
    let test = "dxmt_0_81_arm64_nvapi";
    let Some(release) = std::env::var_os("CUVEE_DXMT_RELEASE").map(PathBuf::from) else {
        eprintln!("SKIPPED {test}: CUVEE_DXMT_RELEASE is not set (see crate::real)");
        return;
    };
    let path = release.join("v0.81/aarch64-windows/nvapi64.dll");
    if !have(test, std::slice::from_ref(&path)) {
        return;
    }
    let data = fs::read(&path).unwrap();
    if crate::digest::sha256_hex(&data) != DXMT_081_ARM64_NVAPI {
        eprintln!("SKIPPED {test}: it is not DXMT v0.81's arm64 nvapi64.dll as shipped");
        return;
    }
    arm64_nvapi_takes_every_card(test, &data);
}

#[test]
fn crossover_27_arm64_dxmt_nvapi_is_found_and_left_signed() {
    use crate::dxmt::nvapi::{self, NvapiIdentity, NvapiState};
    use crate::identity::Card;
    use crate::runner::RunnerKind;
    let test = "crossover_27_arm64_dxmt_nvapi";
    let path =
        real_app().join("Contents/SharedSupport/CrossOver/lib/dxmt/aarch64-windows/nvapi64.dll");
    if !have(test, std::slice::from_ref(&path)) {
        return;
    }
    let data = fs::read(&path).unwrap();
    if crate::digest::sha256_hex(&data) != PREVIEW_ARM64_NVAPI {
        eprintln!("SKIPPED {test}: it is not Preview 27.0.0.41303's as shipped");
        return;
    }
    // CodeWeavers signs it, so Cuvee finds its places and leaves it as
    // shipped; a DXMT Cuvee installs brings its own.
    let crossover = RunnerKind::CrossOver;
    assert_eq!(
        nvapi::inspect(&data, crossover.identity(Card::DEFAULT)),
        NvapiState::Original
    );
    assert_eq!(
        nvapi::tells(&data, crossover.identities()),
        NvapiIdentity::AsShipped {
            why: nvapi::AS_SHIPPED.into()
        }
    );
    assert_eq!(
        nvapi::patch(&data, crossover.identity(Card::Rtx5090)).unwrap_err(),
        "it is signed, and a change would break its signature"
    );
    eprintln!("{test}: its places are found in both views, and it is signed");
}

/// SHA-256 of CrossOver 26.3.0.39832's DXMT nvapi64.dll, DXMT v0.72's, as
/// CodeWeavers ships it.
const CROSSOVER_26_NVAPI: &str = "ee4cddfa6a06dee0184cee02dd6c9f3d7ab43381e2f2b110905298128c78cf21";

#[test]
fn crossover_26_dxmt_nvapi_tells_no_card() {
    use crate::dxmt::nvapi::{self, NvapiIdentity, NvapiState};
    let test = "crossover_26_dxmt_nvapi";
    let path = crossover_26_app()
        .join("Contents/SharedSupport/CrossOver/lib/dxmt/x86_64-windows/nvapi64.dll");
    if !have(test, std::slice::from_ref(&path)) {
        return;
    }
    let data = fs::read(&path).unwrap();
    if crate::digest::sha256_hex(&data) != CROSSOVER_26_NVAPI {
        eprintln!("SKIPPED {test}: its nvapi64.dll is not CrossOver 26.3's as shipped");
        return;
    }
    assert_eq!(nvapi::inspect(&data, &ID), NvapiState::TellsNoCard);
    assert_eq!(
        nvapi::tells(&data, crate::RunnerKind::CrossOver.identities()),
        NvapiIdentity::NoCard
    );
    assert!(nvapi::patch(&data, &ID).is_err());
}

/// What games see in a real runner, read in place: no binary is partly
/// patched, and Wine's device list is told or says why with one of the
/// engine's sentences. A D3DMetal build without known sites says so.
fn games_see_in_place(test: &str, runner: &Path) -> Vec<crate::LayerReport> {
    let home = tempdir();
    let engine = Engine::new(Paths::under_home(home.path()));
    let layers = engine
        .games_see(runner, crate::Card::DEFAULT)
        .unwrap()
        .layers;
    for row in &layers {
        eprintln!("{test}: {row:?}");
        let why = row.why_unknown.as_deref().unwrap_or_default();
        assert!(!why.contains("partly patched"), "{test}: {why}");
    }
    let wine = layers[0].why_unknown.as_deref().unwrap_or_default();
    assert!(!wine.contains(": "), "{test}: {wine}");
    layers
}

#[test]
fn games_see_on_crossover_26() {
    let test = "games_see_on_crossover_26";
    if !have(test, &[crossover_26_app()]) {
        return;
    }
    let layers = games_see_in_place(test, &crossover_26_app());
    if !as_shipped(test, layers.iter().filter_map(|l| l.source.as_deref())) {
        return;
    }
    // Its Wine is read by 26.3's layout, as shipped: the Apple GPU.
    assert!(layers[0].mac_gpu, "{:?}", layers[0]);
    let nvapi = layers
        .iter()
        .find(|r| r.layer == crate::Layer::Nvapi && r.backend == Some(crate::Backend::Dxmt))
        .expect("a DXMT NVAPI row");
    assert_eq!(nvapi.card, None);
    assert_eq!(
        nvapi.why_unknown.as_deref(),
        Some("This NVAPI names no card, so games take the card from DXGI.")
    );
    // Judged against the default card: short of it, and Cuvee's DXMT is
    // the fix.
    assert_eq!(nvapi.verdict, crate::Verdict::Other);
    assert_eq!(nvapi.tells.as_deref(), Some("no card"));
    assert!(!nvapi.old_driver);
    assert_eq!(
        nvapi.short_of_card.as_deref(),
        Some("DXMT's NVAPI names no card, not the RTX 4090.")
    );
    assert_eq!(nvapi.remedies, [crate::Remedy::Dxmt]);
    // D3DMetal 3.0's DXGI holds a device but no vendor at the runner, whose
    // vendor each bottle sets: it tells the device it read.
    let dxgi = layers
        .iter()
        .find(|r| r.layer == crate::Layer::Dxgi && r.backend == Some(crate::Backend::D3DMetal))
        .expect("a D3DMetal DXGI row");
    assert_eq!(dxgi.tells.as_deref(), Some("device 66AF"));
}

#[test]
fn games_see_on_crossover() {
    if have("games_see_on_crossover", &[real_app()]) {
        let layers = games_see_in_place("games_see_on_crossover", &real_app());
        let dxgi = |folder: &str| {
            let binary = real_app()
                .join("Contents/SharedSupport/CrossOver/lib")
                .join(folder)
                .join(D3DMETAL_3_BINARY);
            layers
                .iter()
                .find(|r| r.layer == crate::Layer::Dxgi && r.source.as_ref() == Some(&binary))
                .unwrap_or_else(|| panic!("{folder} has a DXGI row"))
                .clone()
        };
        // Counted in the disassembly: the loop over each build's list runs
        // 0xD80 / 0x40 times in 4.0b3, which 27.0.0.41303 ships, 0x930 /
        // 0x38 times in 4.0b4, which 27.0.0.41428 ships, and 0xCA8 / 0x48
        // times in 3.0.
        let version = crate::crossover::inspect(&real_app()).unwrap().version;
        let named = match version.as_str() {
            "27.0.0.41303" => 54,
            "27.0.0.41428" => 42,
            other => {
                println!("SKIPPED games_see_on_crossover: no count of named games for {other}");
                return;
            }
        };
        let current = dxgi("apple_gptk");
        assert_eq!(current.named_games.map(|games| games.len()), Some(named));
        assert_eq!(
            current.device_id, None,
            "4.0's device depends on the bottle"
        );
        let v3 = dxgi("apple_gptk3");
        assert_eq!(v3.named_games.map(|games| games.len()), Some(45));
        let binary = v3.source.expect("a D3DMetal row names its file");
        if as_shipped("games_see_on_crossover, 3.0's device", [&*binary]) {
            assert_eq!(v3.device_id, Some(0x66AF), "3.0's one device, unpatched");
        }
    }
}

#[test]
fn games_see_on_yaagl() {
    let winemac = yaagl_winemac();
    if have("games_see_on_yaagl", std::slice::from_ref(&winemac)) {
        // winemac.so is at <data>/wine/lib/wine/x86_64-unix/winemac.so.
        let data = winemac.ancestors().nth(5).unwrap().to_path_buf();
        assert_eq!(games_see_in_place("games_see_on_yaagl", &data).len(), 3);
    }
}

#[test]
fn games_see_on_a_bottle() {
    let bottle = input("CUVEE_BOTTLE");
    if have("games_see_on_a_bottle", &[bottle.clone(), real_app()]) {
        let home = tempdir();
        let mut paths = Paths::under_home(home.path());
        paths.applications = vec![real_app().parent().unwrap().to_path_buf()];
        let layers = Engine::new(paths)
            .games_see_bottle(&bottle, &real_app(), crate::Card::Rtx5090)
            .unwrap()
            .layers;
        for row in &layers {
            eprintln!("games_see_on_a_bottle: {row:?}");
            let why = row.why_unknown.as_deref().unwrap_or_default();
            assert!(!why.contains("partly patched"), "{why}");
        }
        assert_eq!(
            layers.iter().map(|r| r.layer).collect::<Vec<_>>(),
            [
                crate::Layer::WineDevices,
                crate::Layer::Dxgi,
                crate::Layer::Nvapi
            ]
        );
    }
}

/// A copy of `target`'s file under `root`, at the same place relative to
/// `app`, with its original kept under `root/keep`.
fn copied(target: &crate::patch::Target, app: &Path, root: &Path) -> crate::patch::Target {
    let place = |base: &str| {
        root.join(base)
            .join(target.installed.binary.strip_prefix(app).unwrap())
    };
    let binary = place("copy");
    fs::create_dir_all(binary.parent().unwrap()).unwrap();
    fs::copy(&target.installed.binary, &binary).unwrap();
    crate::patch::Target {
        label: target.label.clone(),
        installed: crate::patch::Files {
            binary: binary.clone(),
            companions: vec![],
        },
        sign_path: binary,
        layouts: target.layouts.clone(),
        keep: crate::patch::Files {
            binary: place("keep"),
            companions: vec![],
        },
        legacy: vec![],
    }
}

/// A copy of `ntdll`, of the CrossOver at `app`, under `root`, with its
/// kept original to be under `root` too and with every edit undone.
fn copied_ntdll(ntdll: &crate::ntdll::Ntdll, app: &Path, root: &Path) -> crate::ntdll::Ntdll {
    let place = |base: &str| {
        root.join(base)
            .join(ntdll.installed.strip_prefix(app).unwrap())
    };
    let installed = place("copy");
    fs::create_dir_all(installed.parent().unwrap()).unwrap();
    let data = fs::read(&ntdll.installed).unwrap();
    fs::write(&installed, crate::ntdll::testing::undone(data, ntdll.arch)).unwrap();
    crate::ntdll::Ntdll {
        arch: ntdll.arch,
        label: ntdll.label.clone(),
        installed,
        keep: place("keep"),
    }
}

/// A copy of `script`, the launcher of the CrossOver at `app`, under
/// `dir`, with its kept original to be under `dir` too. The launcher
/// compiles only beside the files its BEGIN block loads: cxmenu, and Perl
/// modules read where they are.
fn launcher_copy(script: &crate::script::Script, app: &Path, dir: &Path) -> crate::script::Script {
    let bin = script.installed.parent().unwrap();
    let shared = bin.parent().unwrap();
    let copy_bin = dir.join("copy").join(bin.strip_prefix(app).unwrap());
    fs::create_dir_all(&copy_bin).unwrap();
    fs::copy(&script.installed, copy_bin.join("wine")).unwrap();
    fs::copy(bin.join("cxmenu"), copy_bin.join("cxmenu")).unwrap();
    let copy_lib = copy_bin.parent().unwrap().join("lib");
    fs::create_dir_all(&copy_lib).unwrap();
    std::os::unix::fs::symlink(shared.join("lib/perl"), copy_lib.join("perl")).unwrap();
    crate::script::Script {
        installed: copy_bin.join("wine"),
        keep: dir.join("keep/bin/wine"),
    }
}

/// Takes every edit Cuvee knows out of the launcher copy `script`, as the
/// engine reads them, so a real launcher an earlier run changed is tested
/// as its maker shipped it.
fn shipped_launcher(script: &crate::script::Script) {
    let data = fs::read(&script.installed).unwrap();
    let reading = crate::script::read(&data, crate::script::EDITS).unwrap();
    fs::write(&script.installed, reading.original).unwrap();
}

/// On a copy of each CrossOver's launcher, as shipped, the decoder plugin's
/// line goes in once, right after GStreamer's own plugin folder is set,
/// `perl -c` accepts the result, and taking it out gives the shipped bytes
/// back.
#[test]
fn the_decoder_line_goes_in_and_out_on_copies_of_each_real_launcher() {
    use crate::script::{self, PerlCheck};
    for app in [real_app(), crossover_26_app()] {
        if !have(
            "decoder line on a real CrossOver",
            std::slice::from_ref(&app),
        ) {
            continue;
        }
        let install = crate::crossover::inspect(&app).unwrap();
        let dir = tempdir();
        let paths = Paths::under_home(&dir.path().join("home"));
        let real = install.launcher_env_files(&paths).script;
        let copy = launcher_copy(&real, &app, dir.path());
        shipped_launcher(&copy);
        let before = fs::read(&copy.installed).unwrap();
        let index = script::GST_PLUGIN_EDIT_INDEX;
        let on = script::set(&copy, script::EDITS, index, true, &PerlCheck);
        assert_eq!(on.outcome, Outcome::Patched, "{}: {on:#?}", app.display());
        let text = fs::read_to_string(&copy.installed).unwrap();
        let placed = format!(
            "{}\n{}\n",
            crate::gst_plugin::ANCHOR,
            crate::gst_plugin::LAUNCHER_EDIT.lines[0]
        );
        assert_eq!(text.matches(&placed).count(), 1, "{}", app.display());
        let off = script::set(&copy, script::EDITS, index, false, &PerlCheck);
        assert_eq!(off.outcome, Outcome::Removed, "{off:#?}");
        assert!(
            fs::read(&copy.installed).unwrap() == before,
            "{}: taking the line out did not give back the shipped launcher",
            app.display()
        );
    }
}

/// On a copy of each CrossOver's launcher, as shipped, the multi frame
/// generation line goes in once, right before the bottle's variables are
/// set, the pacing line stacks before it, `perl -c` accepts each result,
/// pacing again takes its line only, and turning frame generation off
/// takes both out, giving the shipped bytes back.
#[test]
fn the_frame_generation_line_goes_in_and_out_on_copies_of_each_real_launcher() {
    use crate::script::{self, PerlCheck};
    for app in [real_app(), crossover_26_app()] {
        if !have(
            "frame generation line on a real CrossOver",
            std::slice::from_ref(&app),
        ) {
            continue;
        }
        let install = crate::crossover::inspect(&app).unwrap();
        let dir = tempdir();
        let paths = Paths::under_home(&dir.path().join("home"));
        let real = install.launcher_env_files(&paths).script;
        let copy = launcher_copy(&real, &app, dir.path());
        shipped_launcher(&copy);
        let before = fs::read(&copy.installed).unwrap();
        let on = script::turn(&copy, script::FRAME_GENERATION_EDIT_INDEX, true, &PerlCheck);
        assert_eq!(on.outcome, Outcome::Patched, "{}: {on:#?}", app.display());
        let text = fs::read_to_string(&copy.installed).unwrap();
        let edit = &crate::frame_generation::LAUNCHER_EDIT;
        let placed = format!("{}\n{}\n", edit.lines[0], edit.anchor);
        assert_eq!(text.matches(&placed).count(), 1, "{}", app.display());
        let only_frame_generation = fs::read(&copy.installed).unwrap();
        let unpaced = script::turn(&copy, script::FRAME_PACING_EDIT_INDEX, true, &PerlCheck);
        assert_eq!(
            unpaced.outcome,
            Outcome::Patched,
            "{}: {unpaced:#?}",
            app.display()
        );
        let text = fs::read_to_string(&copy.installed).unwrap();
        let pacing = &crate::frame_generation::PACING_EDIT;
        let stacked = format!("{}\n{}\n{}\n", pacing.lines[0], edit.lines[0], edit.anchor);
        assert_eq!(text.matches(&stacked).count(), 1, "{}", app.display());
        let paced = script::turn(&copy, script::FRAME_PACING_EDIT_INDEX, false, &PerlCheck);
        assert_eq!(paced.outcome, Outcome::Removed, "{paced:#?}");
        assert!(
            fs::read(&copy.installed).unwrap() == only_frame_generation,
            "{}: pacing again did not give back the launcher with frame generation's line only",
            app.display()
        );
        script::turn(&copy, script::FRAME_PACING_EDIT_INDEX, true, &PerlCheck);
        let view = crate::frame_generation::FrameGenerationView {
            report: crate::frame_generation::status(&copy),
            unpaced: crate::frame_generation::pacing_status(&copy),
            intel: None,
            arm: None,
            earlier_library: false,
        };
        let both = crate::frame_generation::set(&copy, &view, false, &PerlCheck);
        assert!(
            both.files.iter().all(|f| f.outcome == Outcome::Removed),
            "{both:#?}"
        );
        assert!(
            fs::read(&copy.installed).unwrap() == before,
            "{}: taking the lines out did not give back the shipped launcher",
            app.display()
        );
    }
}

/// Each CrossOver named has the line the launcher variables go after,
/// read in place; on a copy of its launcher, the block goes in right after
/// it, beside the WINELOADER line too, `perl -c` accepts the result, and
/// taking both out gives back the shipped bytes.
#[test]
fn launcher_variables_are_added_and_taken_out_on_copies_of_each_real_crossover() {
    use crate::launcher_env::{self, Files};
    use crate::script::{self, PerlCheck};
    for app in [real_app(), crossover_26_app()] {
        if !have(
            "launcher variables on a real CrossOver",
            std::slice::from_ref(&app),
        ) {
            continue;
        }
        let install = crate::crossover::inspect(&app).unwrap();
        let dir = tempdir();
        let paths = Paths::under_home(&dir.path().join("home"));
        let real = install.launcher_env_files(&paths);
        if !as_shipped(
            "launcher variables on a real CrossOver",
            [&*real.script.installed],
        ) {
            continue;
        }
        let shipped = launcher_env::status(&real);
        assert_eq!(
            shipped.summary,
            Summary::Original,
            "{}: {shipped:#?}",
            app.display()
        );
        let copies = Files {
            script: launcher_copy(&real.script, &app, dir.path()),
            kinds: real.kinds.clone(),
        };
        let before = fs::read(&copies.script.installed).unwrap();
        let on = launcher_env::set(&copies, true, &PerlCheck);
        assert_eq!(on.summary, Summary::Patched, "{on:#?}");
        let hidden = script::set(
            &copies.script,
            script::EDITS,
            script::LAUNCHER_EDIT_INDEX,
            true,
            &PerlCheck,
        );
        assert_eq!(hidden.outcome, Outcome::Patched, "{hidden:#?}");
        let text = fs::read_to_string(&copies.script.installed).unwrap();
        let block = format!(
            "    CXBottle::set_environment($cxconfig, \"Bottle environment variables\");\n{}\n",
            launcher_env::LAUNCHER_EDIT.lines.join("\n")
        );
        assert_eq!(text.matches(&block).count(), 1, "{}", app.display());
        assert_eq!(
            launcher_env::set(&copies, false, &PerlCheck).summary,
            Summary::Original
        );
        let shown = script::set(
            &copies.script,
            script::EDITS,
            script::LAUNCHER_EDIT_INDEX,
            false,
            &PerlCheck,
        );
        assert_eq!(shown.outcome, Outcome::Removed, "{shown:#?}");
        assert!(
            fs::read(&copies.script.installed).unwrap() == before,
            "{}: taking both out did not give back the shipped launcher",
            app.display()
        );
    }
}

/// Every file that hides WINELOADER in each CrossOver named is a build the
/// engine knows, read in place; on copies, hiding renames every site and
/// adds the launcher's line, which `perl -c` accepts, and showing gives
/// back the shipped bytes, signatures included.
#[test]
fn wineloader_is_hidden_and_shown_on_copies_of_each_real_crossover() {
    use crate::script::PerlCheck;
    use crate::wineloader::{self, Files};
    for app in [real_app(), crossover_26_app()] {
        if !have("wineloader on a real CrossOver", std::slice::from_ref(&app)) {
            continue;
        }
        let install = crate::crossover::inspect(&app).unwrap();
        let dir = tempdir();
        let paths = Paths::under_home(&dir.path().join("home"));
        let real = install.wineloader_files(&paths);
        let shipped = wineloader::status(&real, &crate::patch::Codesign);
        if !as_shipped(
            "wineloader on a real CrossOver",
            shipped.files.iter().map(|f| &*f.path),
        ) {
            continue;
        }
        assert_eq!(
            shipped.summary,
            Summary::Original,
            "{}: {shipped:#?}",
            app.display()
        );
        let binaries: Vec<_> = real
            .binaries
            .iter()
            .map(|t| copied(t, &app, dir.path()))
            .collect();
        let copies = Files {
            ntdlls: real
                .ntdlls
                .iter()
                .map(|n| copied_ntdll(n, &app, dir.path()))
                .collect(),
            binaries,
            script: launcher_copy(&real.script, &app, dir.path()),
        };
        let read_all = |copies: &Files| -> Vec<Vec<u8>> {
            copies
                .ntdlls
                .iter()
                .map(|n| fs::read(&n.installed).unwrap())
                .chain(
                    copies
                        .binaries
                        .iter()
                        .map(|t| fs::read(&t.installed.binary).unwrap()),
                )
                .chain([fs::read(&copies.script.installed).unwrap()])
                .collect()
        };
        let before = read_all(&copies);
        let hidden = wineloader::set(&copies, true, &crate::patch::Codesign, &PerlCheck);
        assert_eq!(hidden.summary, Summary::Patched, "{hidden:#?}");
        for copy in &copies.ntdlls {
            let ntdll = fs::read(&copy.installed).unwrap();
            assert_eq!(count(&ntdll, b"\0WINELOADER\0"), 0, "{}", copy.label);
            assert_eq!(count(&ntdll, b"\0XINELOADER\0"), 1, "{}", copy.label);
            assert!(verifies(&copy.installed), "{}", copy.label);
        }
        for target in &copies.binaries {
            let data = fs::read(&target.installed.binary).unwrap();
            let utf16 =
                |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_le_bytes).collect() };
            assert_eq!(count(&data, &utf16("WINELOADER\0")), 0, "{}", target.label);
            assert!(
                count(&data, &utf16("XINELOADER\0")) >= 1,
                "{}",
                target.label
            );
        }
        let script = fs::read_to_string(&copies.script.installed).unwrap();
        assert_eq!(
            script
                .matches("delete $ENV{WINELOADER};\nexec $cmd, @wine_args, @args\n")
                .count(),
            1
        );
        let shown = wineloader::set(&copies, false, &crate::patch::Codesign, &PerlCheck);
        assert_eq!(shown.summary, Summary::Original, "{shown:#?}");
        let after = read_all(&copies);
        assert!(
            before == after,
            "{}: showing did not give back the shipped files",
            app.display()
        );
    }
}

/// A real release archive's builds, as a release install gathers them:
/// the x86_64 and 32-bit DLLs and winemetal.so, and none of the ARM64
/// builds v0.81 added beside them.
#[test]
fn a_dxmt_release_gathers_its_arm64_builds_when_it_has_them() {
    use crate::authenticode::{self, SignatureState};
    use crate::dxmt::DxmtPayload;
    use crate::signing::testing::identity;
    let Some(source) = std::env::var_os("CUVEE_DXMT_RELEASE").map(PathBuf::from) else {
        eprintln!("SKIPPED dxmt_release: CUVEE_DXMT_RELEASE is not set (see crate::real)");
        return;
    };
    if !have("dxmt_release", std::slice::from_ref(&source)) {
        return;
    }
    // v0.81 and later hold an arm64 half one folder down; v0.80 none.
    let arm64 = fs::read_dir(&source)
        .unwrap()
        .any(|entry| entry.unwrap().path().join("aarch64-windows").is_dir());
    let dir = tempdir();
    let payload = DxmtPayload::gather(&[&source], &dir.path().join("gathered"), "release").unwrap();
    let mut files = Vec::new();
    let mut folders = vec![payload.root().to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                files.push(path.strip_prefix(payload.root()).unwrap().to_owned());
            }
        }
    }
    let tops: std::collections::BTreeSet<_> = files
        .iter()
        .filter_map(|file| file.components().next())
        .map(|top| top.as_os_str().to_string_lossy().into_owned())
        .collect();
    let mut expected = vec!["i386-windows", "nvapi64", "x86_64-unix", "x86_64-windows"];
    if arm64 {
        expected.extend(["aarch64-unix", "aarch64-windows"]);
    }
    assert_eq!(
        tops,
        expected
            .into_iter()
            .map(String::from)
            .collect::<std::collections::BTreeSet<_>>()
    );
    assert_eq!(payload.has_arm64(), arm64);
    assert!(payload.unix_libs().iter().all(|lib| lib.is_file()));
    // Every DLL, ARM64X ones included, takes Cuvee's signature.
    crate::dxmt::sign(
        &payload,
        identity(),
        &crate::patch::testing::FakeSigner::default(),
    )
    .unwrap();
    for dll in payload.dlls() {
        let data = fs::read(&dll).unwrap();
        assert_eq!(
            authenticode::pe_signature(&data, identity().root()).unwrap(),
            SignatureState::Ours,
            "{}",
            dll.display()
        );
    }
    eprintln!(
        "dxmt_release: {} DLLs gathered and signed, arm64 half: {arm64}",
        payload.dlls().len()
    );
}

/// The made-up file D3DMetal is opened through, as the linker leaves it: no
/// signature for codesign to replace.
fn unsigned_d3dmetal() -> Vec<u8> {
    macho::testing::unsigned(&crate::library::testing::d3dmetal())
}

/// Reads each real CrossOver's ntdll.so files in place and writes only
/// copies of them, in a temporary folder, any edit of Cuvee's undone
/// first: the switches that use the library go on and off there for each
/// kind of bottle the CrossOver has Wine for, signed as on a Mac.
#[test]
fn the_library_goes_in_and_out_of_copies_of_each_real_crossover() {
    use crate::library::{Files, Folder, testing::current};
    use crate::patch::Codesign;
    use crate::shader_cache::probe::{Declared, Limits};
    use crate::shader_cache::{self, Cover, ShaderCacheSize};
    use crate::{Arch, rosetta_cpu};
    for app in [real_app(), crossover_26_app()] {
        if !have(
            "Cuvee's library in a real CrossOver",
            std::slice::from_ref(&app),
        ) {
            continue;
        }
        let install = crate::crossover::inspect(&app).unwrap();
        let dir = tempdir();
        let paths = Paths::under_home(&dir.path().join("home"));
        let mut real_bytes = Vec::new();
        let bundled_d3dmetal = dir.path().join(crate::engine::SAMPLE_D3DMETAL_LIBRARY);
        fs::create_dir_all(bundled_d3dmetal.parent().unwrap()).unwrap();
        fs::write(&bundled_d3dmetal, unsigned_d3dmetal()).unwrap();
        let [intel, arm] = Arch::ALL.map(|arch| {
            let real = install.library_folder(&paths, arch, None, None).ntdll;
            let bundled = dir.path().join(crate::engine::sample_library(arch));
            fs::create_dir_all(bundled.parent().unwrap()).unwrap();
            // As the linker leaves it: no signature for codesign to replace.
            fs::write(&bundled, crate::macho::testing::unsigned(&current(arch))).unwrap();
            let ntdll = if real.installed.exists() {
                real_bytes.push((real.installed.clone(), fs::read(&real.installed).unwrap()));
                copied_ntdll(&real, &app, dir.path())
            } else {
                crate::ntdll::Ntdll {
                    installed: dir.path().join("none/ntdll.so"),
                    ..real
                }
            };
            assert!(ntdll.installed.starts_with(dir.path()));
            assert!(ntdll.keep.starts_with(dir.path()));
            Folder::of(ntdll, Some(bundled), Some(bundled_d3dmetal.clone()))
        });
        let files = Files { intel, arm };
        let there: Vec<&Folder> = [&files.intel, &files.arm]
            .into_iter()
            .filter(|f| f.ntdll.installed.exists())
            .collect();
        let read = |folder: &Folder| fs::read(&folder.ntdll.installed).unwrap();
        let before: Vec<Vec<u8>> = there.iter().map(|f| read(f)).collect();
        let mac = Declared::default();
        let limits = Limits::new(&mac);
        let shader = |size| shader_cache::set(&files, size, &limits, &Codesign);
        let cpu = |on| rosetta_cpu::set(&files.intel, on, &Codesign);
        // A D3DMetal that takes the fix, whatever this CrossOver has.
        let gptk = dir.path().join("apple_gptk");
        crate::ray_tracing::d3dmetal::testing::opening(&gptk);
        let ray_tracing_files = crate::ray_tracing::Files {
            wine: files.clone(),
            gptk: Some(gptk),
            d3dmetal_in_arm: true,
        };
        let ray_tracing = |on| crate::ray_tracing::set(&ray_tracing_files, on, &Codesign);

        let shown = shader_cache::view(&files, &limits, None, &Codesign);
        assert_eq!(shown.intel, Cover::Covered, "{}", app.display());
        let on = shader(Some(ShaderCacheSize::DEFAULT));
        assert_eq!(on.summary, Summary::Patched, "{}: {on:#?}", app.display());
        let on = cpu(true);
        assert_eq!(on.summary, Summary::Patched, "{}: {on:#?}", app.display());
        let on = ray_tracing(true);
        assert_eq!(on.summary, Summary::Patched, "{}: {on:#?}", app.display());
        for folder in &there {
            assert!(verifies(&folder.ntdll.installed));
            assert!(verifies(&folder.library));
            assert!(verifies(&folder.d3dmetal));
            let held = fs::read(&folder.d3dmetal).unwrap();
            assert_ne!(held, unsigned_d3dmetal(), "signing left it as it was");
            let line = format!("ray_tracing={}\n", crate::digest::sha256_hex(&held));
            assert!(
                fs::read_to_string(&folder.settings)
                    .unwrap()
                    .ends_with(&line)
            );
            let name = [crate::ntdll::library_name(folder.arch()).as_bytes(), b"\0"].concat();
            assert_eq!(count(&read(folder), &name), 1);
        }
        assert_eq!(shader(None).summary, Summary::Original);
        assert_eq!(ray_tracing(false).summary, Summary::Original);
        assert_eq!(
            rosetta_cpu::status(&files.intel, &Codesign).summary,
            Summary::Patched
        );
        assert_eq!(cpu(false).summary, Summary::Original);
        for (folder, before) in there.iter().zip(before) {
            assert_eq!(read(folder), before, "{}", app.display());
            assert!(!folder.library.exists() && !folder.settings.exists());
            assert!(!folder.d3dmetal.exists());
        }

        // WINELOADER hidden by a released Cuvee, its ad hoc signature in
        // place of the vendor's, takes the switch and goes back too.
        let before: Vec<Vec<u8>> = there.iter().map(|f| read(f)).collect();
        for folder in &there {
            let hid = crate::ntdll::testing::hide_as_released(&folder.ntdll, &Codesign);
            assert_eq!(hid.outcome, Outcome::Patched, "{hid:?}");
        }
        let on = shader(Some(ShaderCacheSize::DEFAULT));
        assert_eq!(on.summary, Summary::Patched, "{}: {on:#?}", app.display());
        for folder in &there {
            assert!(verifies(&folder.ntdll.installed));
            let shown = folder.ntdll.set(
                crate::ntdll::Part::Wineloader,
                &[(crate::ntdll::Part::Wineloader, false)],
                &Codesign,
            );
            assert_eq!(shown.after, FileState::Original, "{shown:?}");
        }
        assert_eq!(shader(None).summary, Summary::Original);
        for (folder, before) in there.iter().zip(before) {
            assert_eq!(read(folder), before, "{}", app.display());
        }
        // The install itself is as it was.
        for (path, bytes) in real_bytes {
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        eprintln!(
            "library: {} kinds of Wine in {}",
            there.len(),
            app.display()
        );
    }
}

/// The libraries `just cpu-dylib` builds, in a copy of the arm64 Wine: the
/// engine installs its own there, the copied Wine starts with it loaded,
/// and starts as before once it is taken out.
#[test]
fn a_copied_arm_wine_starts_with_the_library_it_is_given() {
    use crate::library::Folder;
    use crate::patch::{Codesign, Signer};
    use crate::shader_cache::probe::{Declared, Limits};
    use crate::shader_cache::{self, ShaderCacheSize};
    use crate::{Arch, rosetta_cpu};
    let test = "Cuvee's library in a copied Arm Wine";
    let (app, built) = (real_app(), input("CUVEE_LIBRARIES"));
    let libraries = [built.join("cuvee.dylib"), built.join("cuvee-arm64.dylib")];
    let mut needed = vec![app.join(ARM64_UNIX)];
    needed.extend(libraries.clone());
    if !have(test, &needed) {
        return;
    }
    let dir = tempdir();
    let install = crate::crossover::inspect(&app).unwrap();
    let paths = Paths::under_home(&dir.path().join("home"));
    let wine = dir.path().join("copy").join(ARM64_UNIX);
    fs::create_dir_all(wine.parent().unwrap()).unwrap();
    // Cloned rather than copied, which takes no space and no time.
    let cloned = Command::new("/bin/cp")
        .arg("-Rc")
        .arg(app.join(ARM64_UNIX))
        .arg(&wine)
        .status()
        .unwrap();
    assert!(cloned.success());
    let [intel, arm] = Arch::ALL.map(|arch| {
        let ntdll = install.library_folder(&paths, arch, None, None).ntdll;
        let bundled = libraries[usize::from(arch == Arch::Arm)].clone();
        Folder::of(copied_ntdll(&ntdll, &app, dir.path()), Some(bundled), None)
    });
    assert_eq!(arm.ntdll.installed, wine.join("ntdll.so"));
    // Undoing an edit leaves a signature that no longer fits.
    Codesign.sign(&arm.ntdll.installed, Some("ntdll")).unwrap();
    let files = crate::library::Files { intel, arm };
    let mac = Declared::default();
    let limits = Limits::new(&mac);
    let shader = |size| shader_cache::set(&files, size, &limits, &Codesign);
    // The copied Wine as CodeWeavers signed it, and one signed here, whose
    // runtime is not hardened, so dyld says which libraries it loads.
    let hardened = wine.join("wine.app/Contents/MacOS/wine");
    let open = hardened.with_file_name("wine-open");
    fs::copy(&hardened, &open).unwrap();
    Codesign.sign(&open, Some("wine")).unwrap();
    let start = |program: &Path| {
        let ran = Command::new(program)
            .arg("--version")
            .env("DYLD_PRINT_LIBRARIES", "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&ran.stdout).into_owned();
        assert!(ran.status.success() && said.contains("wine-"), "{ran:?}");
        said + &String::from_utf8_lossy(&ran.stderr)
    };
    // The libraries a start for the version loads.
    let loaded = || {
        start(&hardened);
        start(&open)
    };
    let library = files.arm.library.display().to_string();
    let before = loaded();
    assert!(before.contains("aarch64-unix/ntdll.so"), "{before}");
    assert!(!before.contains(&library), "{before}");
    assert_eq!(
        shader(Some(ShaderCacheSize::DEFAULT)).summary,
        Summary::Patched
    );
    assert_eq!(
        rosetta_cpu::set(&files.intel, true, &Codesign).summary,
        Summary::Patched
    );
    let with = loaded();
    assert!(with.contains(&library), "{with}");
    assert_eq!(shader(None).summary, Summary::Original);
    assert!(!loaded().contains(&library));
}

/// Reads each real CrossOver's winegstreamer.dll builds and launcher in
/// place and writes only copies of them, in a temporary folder: each build
/// takes the switch, changes nowhere but at its sites, both of the arm64
/// one's copies of the code included, and comes back as shipped. With a
/// built plugin, the
/// launcher's copy takes its line, which `perl -c` accepts, and gives it
/// back, and the plugin comes and goes in the temporary home.
#[test]
fn in_game_videos_are_fixed_and_put_back_on_copies_of_each_real_crossover() {
    use crate::patch::Codesign;
    use crate::pe::same_build;
    use crate::script::Checker;
    use crate::video_decoder::{self, Files, OtherDll};
    for app in [real_app(), crossover_26_app()] {
        if !have(
            "video decoder on a real CrossOver",
            std::slice::from_ref(&app),
        ) {
            continue;
        }
        let install = crate::crossover::inspect(&app).unwrap();
        let dir = tempdir();
        let paths = Paths::under_home(&dir.path().join("home"));
        let real = install.video_decoder_files(&paths, None);
        let shipped = video_decoder::status(&real, &Codesign);
        if matches!(
            shipped.summary,
            Summary::Patched | Summary::PatchedUnsigned | Summary::PartlyPatched
        ) {
            eprintln!(
                "SKIPPED video decoder: {} is changed already; name a CrossOver as shipped",
                app.display()
            );
            continue;
        }
        assert_eq!(
            shipped.summary,
            Summary::Original,
            "{}: {shipped:#?}",
            app.display()
        );
        // With the plugin, the line goes into a copy of the real launcher
        // and the plugin into the temporary home, as for a user.
        let plugin = Some(input("CUVEE_GST_PLUGIN")).filter(|p| p.is_absolute() && p.exists());
        if plugin.is_none() {
            eprintln!(
                "video decoder: CUVEE_GST_PLUGIN names no plugin, so only the DLLs are changed"
            );
        }
        let copies = Files {
            x86_64: copied(&real.x86_64, &app, dir.path()),
            others: real
                .others
                .iter()
                .map(|b| OtherDll {
                    kind: b.kind,
                    target: copied(&b.target, &app, dir.path()),
                })
                .collect(),
            script: launcher_copy(&real.script, &app, dir.path()),
            plugin: crate::gst_plugin::Plugin::under(&paths.home, plugin.clone()),
            wines: real.wines.clone(),
        };
        shipped_launcher(&copies.script);
        let launcher = fs::read(&copies.script.installed).unwrap();
        let checker = crate::script::PerlCheck;
        let none_hold = || Ok(false);
        let targets: Vec<_> = std::iter::once(&copies.x86_64)
            .chain(copies.others.iter().map(|b| &b.target))
            .collect();
        let read_all = || -> Vec<Vec<u8>> {
            targets
                .iter()
                .map(|t| fs::read(&t.installed.binary).unwrap())
                .collect()
        };
        let before = read_all();
        let on = video_decoder::set(&copies, true, &Codesign, &checker, &none_hold);
        assert_eq!(on.summary, Summary::Patched, "{}: {on:#?}", app.display());
        if plugin.is_some() {
            assert!(crate::gst_plugin::holds_line(&copies.script).unwrap());
            assert_eq!(copies.plugin.state(&Codesign), FileState::Patched);
            checker.check(&copies.script.installed).unwrap();
        }
        for ((target, original), now) in targets.iter().zip(&before).zip(read_all()) {
            assert!(!crate::authenticode::is_signed(&now), "{}", target.label);
            let sites = Inspection::of_layouts(now.clone(), &target.layouts).site_ranges();
            // The arm64 build holds the code twice: as arm64 and as ARM64EC.
            let copies = if target.label.contains("arm64") { 2 } else { 1 };
            assert_eq!(sites.len(), 4 * copies, "{}", target.label);
            assert_eq!(same_build(original, &now, &sites), Ok(()));
            // Each site changed: leaving any one out shows a difference.
            for i in 0..sites.len() {
                let mut rest = sites.clone();
                rest.remove(i);
                assert!(
                    same_build(original, &now, &rest).is_err(),
                    "{}",
                    target.label
                );
            }
        }
        let off = video_decoder::set(&copies, false, &Codesign, &checker, &none_hold);
        assert_eq!(off.summary, Summary::Original, "{off:#?}");
        assert_eq!(fs::read(&copies.script.installed).unwrap(), launcher);
        assert!(!copies.plugin.installed.exists());
        assert!(
            read_all() == before,
            "{}: turning it off did not give back the shipped files",
            app.display()
        );
    }
}

/// Reads the real CrossOver's arm64 winegstreamer.dll in place and writes
/// only a copy of it, in a temporary folder: each of its two copies of the
/// code, arm64 and ARM64EC, holds the switch's four sites once; it changes
/// nowhere else and comes back as shipped. Runs while the x86 builds are
/// changed, which the test above skips.
#[test]
fn the_arm64_video_decoder_takes_the_switch_in_both_copies_of_its_code() {
    use crate::patch::{self, Codesign};
    use crate::pe::same_build;
    let app = real_app();
    if !have("arm64 video decoder", std::slice::from_ref(&app)) {
        return;
    }
    let install = crate::crossover::inspect(&app).unwrap();
    let dir = tempdir();
    let paths = Paths::under_home(&dir.path().join("home"));
    let real = install.video_decoder_files(&paths, None);
    let Some(arm64) = real.others.iter().find(|b| b.kind == crate::Arch::Arm) else {
        eprintln!(
            "SKIPPED arm64 video decoder: {} has no arm64 Windows DLLs",
            app.display()
        );
        return;
    };
    if !as_shipped("arm64 video decoder", [&*arm64.target.installed.binary]) {
        return;
    }
    let copy = copied(&arm64.target, &app, dir.path());
    let before = fs::read(&copy.installed.binary).unwrap();
    assert!(crate::pe::Image::parse(&before).unwrap().is_arm64x());
    assert_eq!(patch::status(&copy, &Codesign).after, FileState::Original);

    let on = patch::apply(&copy, &Codesign);
    assert_eq!(on.outcome, Outcome::Patched, "{on:#?}");
    let now = fs::read(&copy.installed.binary).unwrap();
    let sites = Inspection::of_layouts(now.clone(), &copy.layouts).site_ranges();
    assert_eq!(sites.len(), 8);
    assert_eq!(same_build(&before, &now, &sites), Ok(()));
    for i in 0..sites.len() {
        let mut rest = sites.clone();
        rest.remove(i);
        assert!(same_build(&before, &now, &rest).is_err(), "site {i}");
    }
    // What the changed words gate, in each copy: after the NV12 call,
    // `cbnz w0` goes where a type other than NV12 goes; after the
    // manager's, `tbnz w0, #31` goes to the return, calling nothing first.
    let word = |at: usize| u32::from_le_bytes(now[at..at + 4].try_into().unwrap());
    let target = |at: usize, bits: u32| {
        let offset = (word(at) >> 5) & ((1 << bits) - 1);
        let offset = ((offset << (32 - bits)) as i32) >> (32 - bits);
        at.checked_add_signed(offset as isize * 4).unwrap()
    };
    for copy in sites.chunks(4) {
        let (nv12, manager) = (copy[0].end, copy[1].end);
        assert_eq!(word(nv12) & 0xff00_001f, 0x3500_0000, "cbnz w0");
        let not_nv12 = nv12 + 9 * 4;
        assert_eq!(word(not_nv12) & 0xff00_001f, 0x5400_0001, "b.ne");
        assert_eq!(target(nv12, 19), target(not_nv12, 19));
        assert_eq!(word(manager) & 0xfff8_001f, 0x37f8_0000, "tbnz w0, #31");
        let back = target(manager, 14);
        let ret = (back..back + 8 * 4)
            .step_by(4)
            .find(|&at| word(at) == 0xd65f_03c0)
            .expect("a return");
        for at in (back..ret).step_by(4) {
            let w = word(at);
            let call = w & 0x7c00_0000 == 0x1400_0000 || w & 0xffff_fc1f == 0xd63f_0000;
            assert!(!call, "{w:#010x} at {at:#x} before the return");
        }
    }

    let off = patch::restore(&copy, &Codesign);
    assert_eq!(off.after, FileState::Original, "{off:#?}");
    assert!(fs::read(&copy.installed.binary).unwrap() == before);
}

/// Apple's D3DMetal of GPTK 4.0 beta 4 takes Cuvee's library in front of
/// itself, and GPTK 3's, which CrossOver Preview ships beside it, does not.
#[test]
fn gptk_4b4_s_d3dmetal_takes_the_library_and_gptk_3_s_is_too_old() {
    let lib = real_app().join("Contents/SharedSupport/CrossOver/lib");
    let (current, older) = (lib.join("apple_gptk"), lib.join("apple_gptk3"));
    if !have(
        "gptk_4b4_s_d3dmetal_takes_the_library",
        &[current.clone(), older.clone()],
    ) {
        return;
    }
    for arch in crate::Arch::ALL {
        assert_eq!(look(&current, arch), D3dMetal::Opens, "{arch:?}");
        assert_eq!(look(&older, arch), D3dMetal::TooOld, "{arch:?}");
    }
}

/// GPTK 4.0 beta 3's opens another library too, but its D3DMetal lacks the
/// setting the fix needs.
#[test]
fn gptk_4b3_s_d3dmetal_is_too_old_for_the_library() {
    let dir = input("CUVEE_GPTK_4B3");
    if !have("gptk_4b3_s_d3dmetal_is_too_old", std::slice::from_ref(&dir)) {
        return;
    }
    for arch in crate::Arch::ALL {
        assert_eq!(look(&dir, arch), D3dMetal::TooOld, "{arch:?}");
    }
}

//! Discovery and preflight on made-up bundles.

use super::*;
use std::os::unix::fs::PermissionsExt;
use tempfile::TempDir;

fn write_plist(path: &Path, pairs: &[(&str, &str)]) {
    let mut dict = plist::Dictionary::new();
    for (k, v) in pairs {
        dict.insert((*k).into(), plist::Value::String((*v).into()));
    }
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    plist::Value::Dictionary(dict).to_file_xml(path).unwrap();
}

/// A CrossOver-shaped bundle named `name` in `dir`, with `lib` as its
/// library folder and the given GPTK folders and D3DMetal versions.
fn bundle(dir: &Path, name: &str, lib: &str, gptk: &[(&str, &str)]) -> PathBuf {
    let app = dir.join(name);
    write_plist(
        &app.join("Contents/Info.plist"),
        &[
            ("CFBundleIdentifier", BUNDLE_ID),
            ("CFBundleVersion", "27.0.0.41303"),
        ],
    );
    let lib_dir = app.join(SHARED_SUPPORT).join(lib);
    fs::create_dir_all(lib_dir.join(WINE_UNIX)).unwrap();
    fs::create_dir_all(lib_dir.join("dxmt")).unwrap();
    for (folder, version) in gptk {
        let framework = lib_dir.join(folder).join(D3DMETAL_FRAMEWORK);
        write_plist(
            &framework.join("Versions/A/Resources/Info.plist"),
            &[("CFBundleShortVersionString", version)],
        );
    }
    app
}

#[test]
fn reads_a_crossover_27_bundle() {
    let dir = TempDir::new().unwrap();
    let app = bundle(
        dir.path(),
        "CrossOver Preview.app",
        "lib",
        &[("apple_gptk3", "3.0"), ("apple_gptk", "4.0b3")],
    );
    let install = inspect(&app).unwrap();
    assert_eq!(install.name, "CrossOver Preview");
    assert_eq!(install.version, "27.0.0.41303");
    let lib = app.join(SHARED_SUPPORT).join("lib");
    assert_eq!(install.wine_unix_dir, Some(lib.join(WINE_UNIX)));
    assert_eq!(install.dxmt_dir, Some(lib.join("dxmt")));
    let gptk: Vec<_> = install
        .gptk
        .iter()
        .map(|g| (g.dir.clone(), g.d3dmetal_version.clone()))
        .collect();
    assert_eq!(
        gptk,
        vec![
            (lib.join("apple_gptk"), Some("4.0b3".into())),
            (lib.join("apple_gptk3"), Some("3.0".into())),
        ]
    );
}

#[test]
fn reads_the_lib64_layout_of_older_versions() {
    let dir = TempDir::new().unwrap();
    let app = bundle(
        dir.path(),
        "CrossOver.app",
        "lib64",
        &[("apple_gptk", "2.1")],
    );
    let install = inspect(&app).unwrap();
    let lib64 = app.join(SHARED_SUPPORT).join("lib64");
    assert_eq!(install.gptk[0].dir, lib64.join("apple_gptk"));
    assert_eq!(install.wine_unix_dir, Some(lib64.join(WINE_UNIX)));
}

#[test]
fn refuses_what_is_not_crossover() {
    let dir = TempDir::new().unwrap();
    let not_app = dir.path().join("CrossOver");
    fs::create_dir_all(&not_app).unwrap();
    let file_app = dir.path().join("File.app");
    fs::write(&file_app, b"").unwrap();
    for path in [&not_app, &file_app] {
        let Err(Error::NotCrossOver { why, .. }) = inspect(path) else {
            panic!("accepted {}", path.display());
        };
        assert_eq!(why, "it is not an app bundle");
    }

    let other = dir.path().join("Other.app");
    write_plist(
        &other.join("Contents/Info.plist"),
        &[("CFBundleIdentifier", "com.example.other")],
    );
    fs::create_dir_all(other.join(SHARED_SUPPORT)).unwrap();
    let Err(Error::NotCrossOver { why, .. }) = inspect(&other) else {
        panic!("accepted another app");
    };
    assert!(why.contains("bundle identifier"), "{why}");

    let hollow = dir.path().join("Hollow.app");
    write_plist(
        &hollow.join("Contents/Info.plist"),
        &[("CFBundleIdentifier", BUNDLE_ID)],
    );
    assert!(matches!(inspect(&hollow), Err(Error::NotCrossOver { .. })));

    let no_plist = dir.path().join("Empty.app");
    fs::create_dir_all(&no_plist).unwrap();
    assert!(matches!(
        inspect(&no_plist),
        Err(Error::NotCrossOver { .. })
    ));
}

#[test]
fn finds_both_default_bundles_and_nothing_else() {
    let dir = TempDir::new().unwrap();
    bundle(dir.path(), "CrossOver.app", "lib", &[]);
    bundle(dir.path(), "CrossOver Preview.app", "lib", &[]);
    bundle(dir.path(), "CrossOver Copy.app", "lib", &[]);
    let mut paths = Paths::under_home(dir.path());
    paths.applications = vec![dir.path().to_path_buf()];
    let names: Vec<_> = find(&paths).into_iter().map(|i| i.name).collect();
    assert_eq!(names, vec!["CrossOver", "CrossOver Preview"]);
}

#[test]
fn quarantine_flags_tell_whether_the_app_was_opened() {
    // 0x0040 set: opened and accepted by Gatekeeper.
    assert!(!quarantine_awaits_launch(b"01c1;6b0d32e5;Chrome;D3645FC4"));
    assert!(quarantine_awaits_launch(b"0081;6b0d32e5;Chrome;D3645FC4"));
    assert!(!quarantine_awaits_launch(b"garbage"));
}

struct Running(std::result::Result<Vec<PathBuf>, String>);

impl ProcessProbe for Running {
    fn executables(&self) -> std::result::Result<Vec<PathBuf>, String> {
        self.0.clone()
    }
}

struct Fixture {
    _dir: TempDir,
    paths: Paths,
    install: CrossOverInstall,
}

fn fixture() -> Fixture {
    let dir = TempDir::new().unwrap();
    let app = bundle(dir.path(), "CrossOver Preview.app", "lib", &[]);
    let install = inspect(&app).unwrap();
    let wine = install.wine_unix_dir.clone().unwrap();
    fs::write(wine.join("winemac.so"), b"x").unwrap();
    fs::write(wine.join("win32u.so"), b"x").unwrap();
    let paths = Paths::under_home(&dir.path().join("home"));
    Fixture {
        _dir: dir,
        paths,
        install,
    }
}

fn blockers(f: &Fixture, running: Running) -> Vec<Blocker> {
    let targets = f
        .install
        .wine_targets(&f.paths, &GpuIdentity::CROSSOVER)
        .unwrap();
    f.install.blockers(&running, &targets)
}

#[test]
fn nothing_blocks_an_idle_writable_opened_bundle() {
    let f = fixture();
    assert_eq!(
        blockers(&f, Running(Ok(vec!["/usr/bin/zsh".into()]))),
        vec![]
    );
}

#[test]
fn a_process_inside_the_bundle_blocks() {
    let f = fixture();
    let wineserver = f
        .install
        .app
        .join("Contents/SharedSupport/CrossOver/bin/wineserver-x86");
    assert_eq!(
        blockers(&f, Running(Ok(vec![wineserver]))),
        vec![Blocker::Running {
            app: f.install.app.clone()
        }]
    );
}

#[test]
fn a_process_in_a_sibling_bundle_does_not_block() {
    let f = fixture();
    let sibling = f
        .install
        .app
        .with_file_name("CrossOver Preview 2.app/Contents/MacOS/x");
    assert_eq!(blockers(&f, Running(Ok(vec![sibling]))), vec![]);
}

#[test]
fn an_unknown_process_list_blocks() {
    let f = fixture();
    assert!(matches!(
        blockers(&f, Running(Err("no ps".into())))[..],
        [Blocker::CannotCheckRunning { .. }]
    ));
}

#[test]
fn a_bundle_never_opened_blocks() {
    let f = fixture();
    xattr::set(&f.install.app, QUARANTINE_ATTR, b"0081;6b0d32e5;Safari;").unwrap();
    assert_eq!(
        blockers(&f, Running(Ok(vec![]))),
        vec![Blocker::AwaitingFirstLaunch {
            app: f.install.app.clone()
        }]
    );
}

#[test]
fn a_read_only_file_blocks() {
    let f = fixture();
    let winemac = f.install.wine_unix_dir.clone().unwrap().join("winemac.so");
    fs::set_permissions(&winemac, fs::Permissions::from_mode(0o444)).unwrap();
    assert_eq!(
        blockers(&f, Running(Ok(vec![]))),
        vec![Blocker::NotWritable { path: winemac }]
    );
}

#[test]
fn apply_refuses_on_the_same_conditions() {
    let f = fixture();
    let wineserver = f
        .install
        .app
        .join("Contents/SharedSupport/CrossOver/bin/wineserver-x86");
    let engine = crate::Engine::new(f.paths.clone())
        .with_process_probe(Box::new(Running(Ok(vec![wineserver]))));
    let Err(Error::Blocked { reasons }) =
        engine.apply_wine_identity(&f.install, &GpuIdentity::CROSSOVER)
    else {
        panic!("applied while running");
    };
    assert_eq!(
        reasons,
        vec![Blocker::Running {
            app: f.install.app.clone()
        }]
    );
    assert!(matches!(
        engine.restore_wine_identity(&f.install, &GpuIdentity::CROSSOVER),
        Err(Error::Blocked { .. })
    ));
    assert_eq!(
        fs::read(f.install.wine_unix_dir.clone().unwrap().join("winemac.so")).unwrap(),
        b"x"
    );
}

#[test]
fn kept_files_mirror_their_path_in_the_bundle() {
    let f = fixture();
    let targets = f
        .install
        .wine_targets(&f.paths, &GpuIdentity::CROSSOVER)
        .unwrap();
    assert_eq!(
        targets[0].keep.binary,
        f.paths
            .originals("CrossOver Preview", "27.0.0.41303")
            .join("Contents/SharedSupport/CrossOver/lib/wine/x86_64-unix/winemac.so")
    );
    assert_eq!(
        targets[0].legacy[0].binary,
        f.paths.legacy_keep_roots[0].join("CrossOver Preview/winemac.so")
    );
}

#[test]
fn a_keep_folder_that_cannot_be_written_blocks() {
    let mut f = fixture();
    let locked = f._dir.path().join("locked");
    fs::create_dir_all(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    f.paths.keep_root = locked.join("Cuvee");
    let found = blockers(&f, Running(Ok(vec![])));
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(found, vec![Blocker::NotWritable { path: locked }]);
}

#[test]
fn a_wrong_library_folder_guess_ends_in_missing_and_writes_nothing() {
    let dir = TempDir::new().unwrap();
    let app = bundle(dir.path(), "CrossOver.app", "lib", &[]);
    fs::remove_dir_all(app.join(SHARED_SUPPORT).join("lib")).unwrap();
    fs::create_dir_all(app.join(SHARED_SUPPORT).join("lib32/wine/x86_64-unix")).unwrap();
    let install = inspect(&app).unwrap();
    assert_eq!(install.wine_unix_dir, None);
    let paths = Paths::under_home(&dir.path().join("home"));
    let engine =
        crate::Engine::new(paths.clone()).with_process_probe(Box::new(Running(Ok(vec![]))));
    let report = engine
        .apply_wine_identity(&install, &GpuIdentity::CROSSOVER)
        .unwrap();
    assert_eq!(report.summary, crate::Summary::Missing);
    assert!(!paths.keep_root.exists());
    assert!(!app.join(SHARED_SUPPORT).join("lib").exists());
}

#[test]
fn ps_lists_the_running_test_itself() {
    let me = std::env::current_exe().unwrap();
    let running = Ps.executables().unwrap();
    assert!(
        running.iter().any(|exe| exe.file_name() == me.file_name()),
        "{} not among {} processes",
        me.display(),
        running.len()
    );
    assert!(running.iter().all(|exe| !exe.as_os_str().is_empty()));
}

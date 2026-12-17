//! Discovery and preflight on made-up bundles.

use super::*;
use crate::testing::tempdir;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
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
    let dir = tempdir();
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
    let dir = tempdir();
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
    let dir = tempdir();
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
    let dir = tempdir();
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

    /// The same ps: it lists Windows processes as it lists executables.
    fn wine_processes(&self) -> std::result::Result<Vec<WineProcess>, String> {
        self.0.clone().map(|_| Vec::new())
    }
    fn force_quit(&self, pid: u32) -> std::result::Result<(), String> {
        Err(format!("no test of this probe quits pid {pid}"))
    }
}

struct Fixture {
    _dir: TempDir,
    paths: Paths,
    install: CrossOverInstall,
}

fn fixture() -> Fixture {
    let dir = tempdir();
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
fn an_unknown_process_list_blocks_once() {
    let f = fixture();
    assert_eq!(
        blockers(&f, Running(Err("no ps".into()))),
        vec![Blocker::CannotCheckRunning {
            app: f.install.app.clone(),
            why: "no ps".into()
        }]
    );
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
    let dir = tempdir();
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

#[test]
fn windows_processes_are_told_by_their_drive_path() {
    let ps = "  2535 C:\\windows\\system32\\winedevice.exe\n\
                100 /Applications/X.app/Contents/MacOS/X\n\
                300 Z:\\folder\\\n\
                abc C:\\bad.exe\n\
                7 c:\\games\\Game.EXE\n\
                8 C:relative.exe\n";
    assert_eq!(
        windows_processes(ps),
        vec![
            (
                2535,
                r"C:\windows\system32\winedevice.exe".to_owned(),
                "winedevice.exe".to_owned()
            ),
            (7, r"c:\games\Game.EXE".to_owned(), "Game.EXE".to_owned())
        ]
    );
}

#[test]
fn open_files_are_the_absolute_names_lsof_gives_each_pid() {
    let lsof = "n/before/any/pid\np2535\nfcwd\nn/Bottles/Games/drive_c/windows\nftxt\nn/Apps/CrossOver.app/lib/a.dll\np99\nnpipe\nn/dev/null\npnot-a-pid\nn/ignored\n";
    let files = open_files(lsof);
    assert_eq!(
        files.get(&2535),
        Some(&vec![
            PathBuf::from("/Bottles/Games/drive_c/windows"),
            PathBuf::from("/Apps/CrossOver.app/lib/a.dll")
        ])
    );
    assert_eq!(files.get(&99), Some(&vec![PathBuf::from("/dev/null")]));
    assert_eq!(files.len(), 2);
}

#[test]
fn a_windows_process_with_files_in_the_bundle_blocks() {
    let f = fixture();
    let dll = f
        .install
        .app
        .join("Contents/SharedSupport/CrossOver/lib/wine/x86_64-windows/a.dll");
    let elsewhere = Path::new("/Bottles/Games/drive_c/windows");
    let probe = testing::WineRunning(Ok(vec![
        testing::winedevice(2535, &[elsewhere, &dll]),
        testing::winedevice(92902, &[elsewhere]),
    ]));
    let targets = f
        .install
        .wine_targets(&f.paths, &GpuIdentity::CROSSOVER)
        .unwrap();
    assert_eq!(
        f.install.blockers(&probe, &targets),
        vec![Blocker::InUse {
            app: f.install.app.clone(),
            pid: 2535,
            name: "winedevice.exe".into()
        }]
    );
}

#[test]
fn windows_processes_that_cannot_be_listed_block() {
    let f = fixture();
    let probe = testing::WineRunning(Err("lsof failed".into()));
    let targets = f
        .install
        .wine_targets(&f.paths, &GpuIdentity::CROSSOVER)
        .unwrap();
    assert_eq!(
        f.install.blockers(&probe, &targets),
        vec![Blocker::CannotCheckRunning {
            app: f.install.app.clone(),
            why: "lsof failed".into()
        }]
    );
}

#[test]
fn a_process_in_use_is_named_with_force_quit() {
    let blocker = Blocker::InUse {
        app: PathBuf::from("/Applications/CrossOver.app"),
        pid: 2535,
        name: "winedevice.exe".into(),
    };
    assert_eq!(
        blocker.to_string(),
        "CrossOver is in use: winedevice.exe (pid 2535) is still running from it. Force Quit it in Activity Monitor, or restart the Mac, and try again."
    );
}

#[test]
fn a_leftover_is_told_to_be_force_quit() {
    assert_eq!(
        testing::winedevice(2535, &[]).leftover_message(),
        "A Wine process from a runner that is no longer installed is still running (winedevice.exe, pid 2535). Force Quit it in Activity Monitor."
    );
}

#[test]
fn a_running_process_is_followed_as_its_wine_is_moved_and_deleted() {
    use std::os::unix::process::CommandExt;
    let dir = tempdir();
    // Letters `ps` and `lsof` write as they are only in a UTF-8 language.
    let folder = dir.path().canonicalize().unwrap().join("Für Spiele 日本");
    let app = folder.join("CrossOver.app");
    let unix = app.join(SHARED_SUPPORT).join("lib/wine/x86_64-unix");
    fs::create_dir_all(&unix).unwrap();
    let ntdll = unix.join(NTDLL);
    fs::write(&ntdll, b"made up").unwrap();
    // `ps` gives a program the name it was started under, as Wine's has.
    let child = Child(
        Command::new("/bin/sleep")
            .arg0("C:\\Spiele\\für zwei.exe")
            .arg("30")
            .stdin(fs::File::open(&ntdll).unwrap())
            .spawn()
            .unwrap(),
    );
    let listed = || {
        let pid = child.0.id();
        let found = Ps.wine_processes().unwrap();
        found.into_iter().find(|p| p.pid == pid).unwrap()
    };
    let running = listed();
    assert_eq!(running.name, "für zwei.exe");
    assert!(running.files.contains(&ntdll), "{:?}", running.files);
    assert!(running.uses(&app));
    assert!(!running.left_behind(), "its Wine is there");

    let trash = folder.join(".Trash");
    fs::create_dir(&trash).unwrap();
    fs::rename(&app, trash.join("CrossOver.app")).unwrap();
    let trashed = listed();
    assert!(trashed.uses(&trash), "{:?}", trashed.files);
    assert!(trashed.left_behind(), "its Wine is in the Trash");

    fs::rename(trash.join("CrossOver.app"), &app).unwrap();
    assert!(!listed().left_behind(), "its Wine was put back");
    fs::remove_dir_all(&app).unwrap();
    let deleted = listed();
    assert!(deleted.files.contains(&ntdll), "{:?}", deleted.files);
    assert!(deleted.left_behind(), "its Wine is deleted");
}

/// What a command printed, and the code it exited with.
fn ran(code: i32, stdout: &str, stderr: &str) -> std::result::Result<Output, String> {
    use std::os::unix::process::ExitStatusExt;
    Ok(Output {
        // A wait status holds the exit code in its second byte.
        status: std::process::ExitStatus::from_raw(code << 8),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.as_bytes().to_vec(),
    })
}

const PS_TWO: &str = "  1 /sbin/launchd\n2535 C:\\windows\\system32\\winedevice.exe\n2540 C:\\windows\\explorer.exe\n";
const LSOF_ONE: &str = "p2535\nn/Apps/CrossOver.app/lib/wine/x86_64-windows/apisetschema.dll\n";

#[test]
fn without_windows_processes_lsof_is_not_run() {
    let found = listed_wine_processes(
        || ran(0, "  1 /sbin/launchd\n", ""),
        |_| panic!("lsof was run"),
    );
    assert_eq!(found, Ok(Vec::new()));
}

#[test]
fn ps_that_fails_is_an_error() {
    let found = listed_wine_processes(|| ran(1, "", "ps: denied\n"), |_| panic!());
    assert_eq!(found, Err("ps: denied".into()));
}

#[test]
fn lsof_is_asked_for_each_windows_process_s_files() {
    let found = listed_wine_processes(
        || ran(0, PS_TWO, ""),
        |pids| {
            assert_eq!(pids, "2535,2540");
            ran(0, LSOF_ONE, "")
        },
    )
    .unwrap();
    assert_eq!(
        found,
        vec![
            WineProcess {
                pid: 2535,
                name: "winedevice.exe".into(),
                path: r"C:\windows\system32\winedevice.exe".into(),
                files: vec![PathBuf::from(
                    "/Apps/CrossOver.app/lib/wine/x86_64-windows/apisetschema.dll"
                )],
            },
            WineProcess {
                pid: 2540,
                name: "explorer.exe".into(),
                path: r"C:\windows\explorer.exe".into(),
                files: Vec::new(),
            },
        ]
    );
}

#[test]
fn lsof_listing_nothing_leaves_the_processes_without_files() {
    let found = listed_wine_processes(|| ran(0, PS_TWO, ""), |_| ran(0, "", "")).unwrap();
    assert!(found.iter().all(|p| p.files.is_empty()), "{found:?}");
    assert_eq!(found.len(), 2);
}

/// `ps` answering each of `listings` in turn, as processes end between
/// two of its runs.
fn ps_in_turn(
    listings: &'static [&'static str],
) -> impl Fn() -> std::result::Result<Output, String> {
    let left = std::cell::RefCell::new(listings.iter().copied());
    move || {
        ran(
            0,
            left.borrow_mut().next().expect("ps was run once too often"),
            "",
        )
    }
}

const PS_NONE: &str = "  1 /sbin/launchd\n";
const PS_ONE: &str = "  1 /sbin/launchd\n2535 C:\\windows\\system32\\winedevice.exe\n";

#[test]
fn windows_processes_that_all_ended_before_lsof_ran_are_none() {
    let found = listed_wine_processes(ps_in_turn(&[PS_TWO, PS_NONE]), |_| ran(1, "", ""));
    assert_eq!(found, Ok(Vec::new()));
}

#[test]
fn a_windows_process_that_ended_before_lsof_ran_is_left_out() {
    let found =
        listed_wine_processes(ps_in_turn(&[PS_TWO, PS_ONE]), |_| ran(1, LSOF_ONE, "")).unwrap();
    assert_eq!(found.iter().map(|p| p.pid).collect::<Vec<_>>(), [2535]);
    assert_eq!(found[0].files.len(), 1);
}

/// A process still running always has files lsof can list, so one it
/// printed nothing for was not read: the listing fails rather than read
/// as fewer processes.
#[test]
fn lsof_failing_silently_for_a_process_still_running_is_an_error() {
    let found = listed_wine_processes(ps_in_turn(&[PS_TWO, PS_TWO]), |_| ran(1, LSOF_ONE, ""));
    assert_eq!(found, Err("lsof failed (exit status: 1)".into()));
}

#[test]
fn lsof_failing_with_a_reason_for_a_process_still_running_gives_it() {
    let found = listed_wine_processes(ps_in_turn(&[PS_TWO, PS_TWO]), |_| {
        ran(1, "", "lsof: denied\n")
    });
    assert_eq!(found, Err("lsof: denied".into()));
}

#[test]
fn ps_failing_when_asked_again_is_an_error() {
    let listings = std::cell::Cell::new(0);
    let ps = || {
        listings.set(listings.get() + 1);
        if listings.get() == 1 {
            ran(0, PS_TWO, "")
        } else {
            ran(1, "", "")
        }
    };
    let found = listed_wine_processes(ps, |_| ran(1, "", ""));
    assert_eq!(found, Err("ps failed (exit status: 1)".into()));
}

#[test]
fn ps_is_asked_again_only_when_lsof_fails() {
    let found = listed_wine_processes(ps_in_turn(&[PS_TWO]), |_| ran(0, LSOF_ONE, "")).unwrap();
    assert_eq!(found.len(), 2);
}

#[test]
fn lsof_of_every_process_gives_each_one_s_files() {
    let found = listed_open_files(ran(0, "p1\nn/a/b\nn/a/c\np2\nn/d\n", "")).unwrap();
    assert_eq!(
        found,
        OpenFiles::from([
            (1, vec![PathBuf::from("/a/b"), PathBuf::from("/a/c")]),
            (2, vec![PathBuf::from("/d")])
        ])
    );
}

/// A listing cut short may leave out the one process that holds a cache.
#[test]
fn lsof_of_every_process_that_fails_is_an_error_whatever_it_printed() {
    let found = listed_open_files(ran(1, "p1\nn/a\n", "lsof: gone\n"));
    assert_eq!(found, Err("lsof: gone".into()));
}

#[test]
fn lsof_of_every_process_failing_silently_says_how_it_exited() {
    let why = listed_open_files(ran(3, "", "")).unwrap_err();
    assert!(why.starts_with("lsof failed ("), "{why}");
    assert!(why.contains('3'), "{why}");
}

#[test]
fn lsof_of_every_process_that_cannot_start_says_so() {
    let found = listed_open_files(Err("lsof could not be started: denied".into()));
    assert_eq!(found, Err("lsof could not be started: denied".into()));
}

#[test]
fn reading_once_lists_every_process_s_open_files_once() {
    struct Counted(std::sync::atomic::AtomicUsize);
    impl ProcessProbe for Counted {
        fn executables(&self) -> std::result::Result<Vec<PathBuf>, String> {
            Ok(Vec::new())
        }
        fn wine_processes(&self) -> std::result::Result<Vec<WineProcess>, String> {
            Ok(Vec::new())
        }
        fn force_quit(&self, _: u32) -> std::result::Result<(), String> {
            Ok(())
        }
        fn open_files(&self) -> std::result::Result<OpenFiles, String> {
            let n = self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(OpenFiles::from([(1, vec![PathBuf::from(format!("/{n}"))])]))
        }
    }
    let probe = Counted(std::sync::atomic::AtomicUsize::new(0));
    let once = ReadOnce::new(&probe);
    let first = once.open_files();
    assert_eq!(once.open_files(), first);
    assert_eq!(probe.0.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[test]
fn a_probe_that_cannot_list_every_process_s_open_files_says_so() {
    assert!(Running(Ok(Vec::new())).open_files().is_err());
}

#[test]
fn kill_exiting_zero_delivered_its_signal() {
    assert_eq!(signalled(ran(0, "", "")), Ok(()));
}

#[test]
fn kill_failing_says_what_it_printed() {
    let why = signalled(ran(1, "", "kill: 2535: No such process\n"));
    assert_eq!(why, Err("kill: 2535: No such process".into()));
}

#[test]
fn kill_failing_silently_says_how_it_exited() {
    let why = signalled(ran(2, "", "")).unwrap_err();
    assert!(why.starts_with("kill failed ("), "{why}");
    assert!(why.contains('2'), "{why}");
}

#[test]
fn kill_that_cannot_start_says_so() {
    let why = signalled(Err("kill could not be started: denied".into()));
    assert_eq!(why, Err("kill could not be started: denied".into()));
}

#[test]
fn reading_once_still_quits_through_the_probe_it_reads() {
    let probe = Running(Ok(Vec::new()));
    let once = ReadOnce::new(&probe);
    assert_eq!(
        once.force_quit(7),
        Err("no test of this probe quits pid 7".to_owned())
    );
}

/// A child process, ended when dropped, so a failing test leaves none.
struct Child(std::process::Child);

impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn on_a_sample_disk_no_process_of_this_mac_is_listed_or_ended() {
    let disk = crate::testing::sample_tempdir();
    let mut child = Child(Command::new("/bin/sleep").arg("30").spawn().unwrap());
    crate::fsx::confine_to(&disk.path().canonicalize().unwrap()).unwrap();
    let listing = Ps.executables().unwrap_err();
    assert!(
        listing.contains("no process of this Mac is listed"),
        "{listing}"
    );
    let listing = Ps.wine_processes().unwrap_err();
    assert!(
        listing.contains("no process of this Mac is listed"),
        "{listing}"
    );
    let listing = Ps.open_files().unwrap_err();
    assert!(
        listing.contains("no process of this Mac is listed"),
        "{listing}"
    );
    let ending = Ps.force_quit(child.0.id()).unwrap_err();
    assert!(
        ending.contains("no process of this Mac is ended"),
        "{ending}"
    );
    assert!(
        child.0.try_wait().unwrap().is_none(),
        "the process was ended"
    );
    assert_eq!(
        crate::fsx::PROCESS_PROGRAMS.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "ps, lsof or kill was started"
    );
}

#[test]
fn an_install_runs_arm64_bottles_only_with_arm64_wine() {
    let dir = tempdir();
    let app = bundle(dir.path(), "CrossOver Preview.app", "lib", &[]);
    assert_eq!(inspect(&app).unwrap().wine_arm64_unix_dir, None);
    let arm64 = testing::with_arm64_wine(&app);
    assert_eq!(inspect(&app).unwrap().wine_arm64_unix_dir, Some(arm64));
}

#[test]
fn the_gpu_identity_covers_arm64_wine_beside_x86_64_where_the_install_has_it() {
    let dir = tempdir();
    let paths = Paths::under_home(&dir.path().join("home"));
    let app = dir.path().join("CrossOver Preview.app");
    testing::crossover_bundle(&app, true);
    let labels = |install: &CrossOverInstall| -> Vec<String> {
        install
            .wine_targets(&paths, &GpuIdentity::CROSSOVER)
            .unwrap()
            .into_iter()
            .map(|t| t.label)
            .collect()
    };
    assert_eq!(labels(&inspect(&app).unwrap()), ["winemac.so", "win32u.so"]);

    let arm64 = testing::with_arm64_wine(&app);
    let install = inspect(&app).unwrap();
    assert_eq!(
        labels(&install),
        [
            "winemac.so",
            "win32u.so",
            "winemac.so (arm64)",
            "win32u.so (arm64)"
        ]
    );
    let shipped = fs::read(arm64.join("winemac.so")).unwrap();
    let engine = crate::Engine::new(paths.clone())
        .with_process_probe(Box::new(Running(Ok(vec![]))))
        .with_signer(Box::new(crate::patch::testing::FakeSigner::default()));
    let id = &GpuIdentity::CROSSOVER;
    let report = engine.apply_wine_identity(&install, id).unwrap();
    assert_eq!(report.summary, crate::Summary::Patched, "{report:?}");
    let patched = fs::read(arm64.join("winemac.so")).unwrap();
    let name = id.winemac_name().unwrap();
    assert!(patched.windows(name.len()).any(|w| w == name));
    let win32u = fs::read(arm64.join("win32u.so")).unwrap();
    let driver = id.driver_string_bytes().unwrap();
    assert!(win32u.windows(driver.len()).any(|w| w == driver));
    let status = engine.wine_identity_status(&install, id).unwrap();
    assert_eq!(status.summary, crate::Summary::Patched, "{status:?}");

    engine.restore_wine_identity(&install, id).unwrap();
    assert_eq!(fs::read(arm64.join("winemac.so")).unwrap(), shipped);
}

#[test]
fn an_arm64_wine_the_engine_does_not_know_is_reported_alone() {
    let dir = tempdir();
    let paths = Paths::under_home(&dir.path().join("home"));
    let app = dir.path().join("CrossOver Preview.app");
    testing::crossover_bundle(&app, true);
    let arm64 = testing::with_arm64_wine(&app);
    let unknown = crate::macho::testing::for_cpu(
        crate::macho::testing::image(&[0; 64], crate::patch::testing::VENDOR),
        crate::macho::CPU_TYPE_ARM64,
    );
    fs::write(arm64.join("winemac.so"), &unknown).unwrap();
    let install = inspect(&app).unwrap();
    let engine = crate::Engine::new(paths)
        .with_process_probe(Box::new(Running(Ok(vec![]))))
        .with_signer(Box::new(crate::patch::testing::FakeSigner::default()));
    let report = engine
        .apply_wine_identity(&install, &GpuIdentity::CROSSOVER)
        .unwrap();
    let states: Vec<_> = report
        .files
        .iter()
        .map(|f| {
            (
                f.label.as_str(),
                matches!(f.after, crate::FileState::Unrecognised { .. }),
            )
        })
        .collect();
    assert_eq!(
        states,
        [
            ("winemac.so", false),
            ("win32u.so", false),
            ("winemac.so (arm64)", true),
            ("win32u.so (arm64)", false)
        ]
    );
    assert_eq!(fs::read(arm64.join("winemac.so")).unwrap(), unknown);
}

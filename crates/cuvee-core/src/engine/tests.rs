//! Engine paths no public call reaches with the identities the runners use.

use super::*;
use crate::crossover::testing::crossover_bundle;
use crate::jobs::{NoSink, TargetOutcome};
use crate::patch::testing::FakeSigner;
use crate::testing::tempdir;

/// An identity whose card name is too long for winemac.so's site.
const UNWRITABLE: GpuIdentity = GpuIdentity {
    name: "NVIDIA GeForce RTX 5090 with a name far longer than the three immediates winemac.so stores it in can hold",
    ..GpuIdentity::CROSSOVER
};

#[test]
fn a_runner_whose_wine_cannot_take_the_identity_is_refused_with_the_reason() {
    let dir = tempdir();
    let app = dir.path().join("CrossOver.app");
    crossover_bundle(&app, true);
    let engine = Engine::new(Paths::under_home(&dir.path().join("home")))
        .with_signer(Box::new(FakeSigner::default()));
    let install = crossover::inspect(&app).unwrap();
    let reason = install
        .wine_targets(engine.paths(), &UNWRITABLE)
        .err()
        .map(|e| e.to_string())
        .unwrap();
    let result = engine.runner_step(&install, &UNWRITABLE, true, &NoSink);
    assert_eq!(result.outcome, TargetOutcome::Refused { reason });
    assert!(result.wine.files.is_empty());
}

/// Stands in for macOS refusing a write for want of App Management.
fn refused(_: &Path) -> std::io::Result<()> {
    Err(std::io::Error::from_raw_os_error(
        rustix::io::Errno::PERM.raw_os_error(),
    ))
}

/// Every file under `dir` with its bytes, to show a refused job wrote
/// nothing.
fn contents(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files: Vec<(PathBuf, Vec<u8>)> = walkdir(dir)
        .into_iter()
        .map(|path| {
            let bytes = std::fs::read(&path).unwrap();
            (path, bytes)
        })
        .collect();
    files.sort();
    files
}

fn walkdir(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(walkdir(&path));
        } else {
            found.push(path);
        }
    }
    found
}

#[test]
fn a_bundle_refusing_the_write_stops_the_job_before_it_starts() {
    let dir = tempdir();
    let app = dir.path().join("CrossOver.app");
    crossover_bundle(&app, true);
    let before = contents(&app);
    let engine = Engine::new(Paths::under_home(&dir.path().join("home")))
        .with_signer(Box::new(FakeSigner::default()))
        .with_bundle_write(refused);
    for result in [
        engine.apply_identity(&app, &[], Card::DEFAULT, &NoSink),
        engine.restore_identity(&app, &[], &NoSink),
    ] {
        let Err(Error::Blocked { reasons }) = result else {
            panic!("ran without App Management");
        };
        assert_eq!(
            reasons,
            vec![Blocker::NeedsAppManagement { app: app.clone() }]
        );
    }
    assert_eq!(contents(&app), before);
}

#[test]
fn a_bundle_taking_the_write_lets_the_job_run() {
    let dir = tempdir();
    let app = dir.path().join("CrossOver.app");
    crossover_bundle(&app, true);
    let engine = Engine::new(Paths::under_home(&dir.path().join("home")))
        .with_signer(Box::new(FakeSigner::default()));
    let report = engine
        .apply_identity(&app, &[], Card::DEFAULT, &NoSink)
        .unwrap();
    assert!(!matches!(
        report.runner.outcome,
        TargetOutcome::Failed { .. }
    ));
    assert!(
        walkdir(&app)
            .iter()
            .all(|p| !p.ends_with(".cuvee-write-check"))
    );
}

#[test]
fn the_downloads_kept_are_sized_and_cleared() {
    let dir = tempdir();
    let paths = Paths::under_home(&dir.path().join("home"));
    let engine = Engine::new(paths.clone());
    assert_eq!(engine.kept_downloads_size().unwrap(), 0);
    let entry = crate::downloads::kept_dir(&paths).join("GPTK/Sample_Kit");
    std::fs::create_dir_all(&entry).unwrap();
    std::fs::write(entry.join("GPTK.dmg"), [0; 300]).unwrap();
    assert_eq!(engine.kept_downloads_size().unwrap(), 300);
    assert_eq!(engine.clear_kept_downloads().unwrap(), 300);
    assert_eq!(engine.kept_downloads_size().unwrap(), 0);
}

/// An app of Apple's that stands in for a released Cuvee: it too is signed
/// with a certificate.
const SIGNED_APP: &str = "/System/Applications/Calculator.app";

/// What a library asks for that works beside an app signed as [`SIGNED_APP`]
/// is; `dir` takes the certificates it is read from.
fn signed_as_the_app(dir: &Path) -> String {
    use sha1::Digest as _;
    let codesign = std::process::Command::new(crate::fsx::CODESIGN)
        .arg("--display")
        .arg(format!(
            "--extract-certificates={}",
            dir.join("certificate").display()
        ))
        .arg(SIGNED_APP)
        .output()
        .unwrap();
    assert!(codesign.status.success(), "{codesign:?}");
    // The first is the one the app is signed with.
    let leaf = std::fs::read(dir.join("certificate0")).unwrap();
    let sha1: String = sha1::Sha1::digest(leaf)
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect();
    format!("certificate leaf = H\"{sha1}\"")
}

#[test]
fn the_library_works_where_the_cuvee_it_asks_for_is_in_a_folder_for_apps() {
    let dir = tempdir();
    let mut paths = Paths::under_home(&dir.path().join("home"));
    paths.applications = vec![dir.path().join("Applications")];
    let folders = paths.app_folders();
    let cuvee_in = |folder: &Path| {
        std::fs::create_dir_all(folder).unwrap();
        let cuvee = folder.join("Cuvee.app");
        std::os::unix::fs::symlink(SIGNED_APP, &cuvee).unwrap();
        cuvee
    };
    let engine = Engine::new(paths);
    assert!(engine.d3dmetal_library_works(), "the app holds none");
    let library = dir.path().join("cuvee-d3dmetal.dylib");
    let engine = engine.with_d3dmetal_library(library.clone());
    assert!(engine.d3dmetal_library_works(), "its file is not there");
    let asking_for = |requirement: &str| {
        let data = library::testing::d3dmetal_of(requirement.as_bytes());
        std::fs::write(&library, data).unwrap();
    };
    asking_for("nothing");
    assert!(engine.d3dmetal_library_works(), "it asks for no Cuvee");
    asking_for(&signed_as_the_app(dir.path()));
    assert!(!engine.d3dmetal_library_works(), "no Cuvee is there");
    for folder in &folders {
        let cuvee = cuvee_in(folder);
        assert!(engine.d3dmetal_library_works(), "{}", folder.display());
        std::fs::remove_file(cuvee).unwrap();
    }
    cuvee_in(&folders[0]);
    asking_for(&format!("certificate leaf = H\"{}\"", "0".repeat(40)));
    assert!(!engine.d3dmetal_library_works(), "another's signature");
}

/// Processes as a test sets them, counting how often each list is asked
/// for.
struct Listed {
    executables: std::result::Result<Vec<PathBuf>, String>,
    wine: Vec<WineProcess>,
    asked: std::sync::Arc<[std::sync::atomic::AtomicUsize; 2]>,
}

impl Listed {
    fn new(
        executables: std::result::Result<Vec<PathBuf>, String>,
        wine: Vec<WineProcess>,
    ) -> Listed {
        Listed {
            executables,
            wine,
            asked: std::sync::Arc::default(),
        }
    }

    /// How often `ps` and the open files were listed.
    fn asked(asked: &[std::sync::atomic::AtomicUsize; 2]) -> [usize; 2] {
        asked
            .each_ref()
            .map(|n| n.load(std::sync::atomic::Ordering::SeqCst))
    }
}

impl ProcessProbe for Listed {
    fn executables(&self) -> std::result::Result<Vec<PathBuf>, String> {
        self.asked[0].fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.executables.clone()
    }

    fn wine_processes(&self) -> std::result::Result<Vec<WineProcess>, String> {
        self.asked[1].fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.executables.clone().map(|_| self.wine.clone())
    }

    fn force_quit(&self, pid: u32) -> std::result::Result<(), String> {
        Err(format!("no test of this probe quits pid {pid}"))
    }
}

/// Two CrossOvers and a Yaagl folder on made-up disks, with the engine
/// listing the processes `processes` gives for the disks' folder.
struct Runners {
    _dir: tempfile::TempDir,
    crossover: PathBuf,
    preview: PathBuf,
    yaagl: PathBuf,
    engine: Engine,
}

fn runners(processes: impl FnOnce(&Path) -> Listed) -> Runners {
    let dir = tempdir();
    let crossover = dir.path().join("CrossOver.app");
    let preview = dir.path().join("CrossOver Preview.app");
    crossover_bundle(&crossover, true);
    crossover_bundle(&preview, true);
    let yaagl = dir.path().join("Yaagl OS");
    std::fs::create_dir_all(yaagl.join("wine")).unwrap();
    let engine = Engine::new(Paths::under_home(&dir.path().join("home")))
        .with_process_probe(Box::new(processes(dir.path())));
    Runners {
        _dir: dir,
        crossover,
        preview,
        yaagl,
        engine,
    }
}

#[test]
fn running_names_each_runner_in_use_and_why() {
    let found = runners(|root| {
        let game = WineProcess {
            pid: 41,
            name: "Game.exe".into(),
            path: r"C:\Game\Game.exe".into(),
            files: vec![root.join("Yaagl OS/wineprefix/drive_c/Game/Game.exe")],
        };
        Listed::new(
            Ok(vec![root.join("CrossOver.app/Contents/MacOS/CrossOver")]),
            vec![game],
        )
    });
    let (crossover, yaagl) = (found.crossover.clone(), found.yaagl.clone());
    let gone = found.crossover.with_file_name("Gone.app");
    let read = found
        .engine
        .running(&[
            found.crossover.clone(),
            found.preview.clone(),
            found.yaagl.clone(),
            gone.clone(),
        ])
        .into_iter()
        .map(|r| (r.path, r.blockers))
        .collect::<Vec<_>>();
    assert_eq!(
        read,
        vec![
            (
                crossover.clone(),
                Some(vec![Blocker::Running { app: crossover }])
            ),
            (found.preview.clone(), Some(Vec::new())),
            (
                yaagl.clone(),
                Some(vec![Blocker::InUse {
                    app: yaagl,
                    pid: 41,
                    name: "Game.exe".into()
                }])
            ),
            (gone, None),
        ]
    );
}

#[test]
fn running_lists_the_processes_once_for_every_runner() {
    let processes = Listed::new(Ok(Vec::new()), Vec::new());
    let asked = processes.asked.clone();
    let found = runners(|_| processes);
    found.engine.running(&[
        found.crossover.clone(),
        found.preview.clone(),
        found.yaagl.clone(),
    ]);
    assert_eq!(Listed::asked(&asked), [1, 1]);
}

#[test]
fn running_says_when_the_processes_cannot_be_listed() {
    let found = runners(|_| Listed::new(Err("ps failed".into()), Vec::new()));
    let read = found.engine.running(std::slice::from_ref(&found.preview));
    assert_eq!(
        read[0].blockers,
        Some(vec![Blocker::CannotCheckRunning {
            app: found.preview.clone(),
            why: "ps failed".into()
        }])
    );
}

#[test]
fn running_leaves_out_what_a_full_check_finds_besides() {
    let found = runners(|_| Listed::new(Ok(Vec::new()), Vec::new()));
    let install = crossover::inspect(&found.preview).unwrap();
    let wine = install.wine_unix_dir.clone().unwrap();
    let locked = |mode| {
        std::fs::set_permissions(&wine, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap()
    };
    locked(0o555);
    let full = found
        .engine
        .preflight(&install, RunnerKind::CrossOver.identity(Card::DEFAULT));
    let read = found.engine.running(std::slice::from_ref(&found.preview));
    locked(0o755);
    assert!(
        full.iter().any(|b| matches!(
            b,
            Blocker::NotWritable { .. } | Blocker::NeedsAppManagement { .. }
        )),
        "{full:?}"
    );
    assert_eq!(read[0].blockers, Some(Vec::new()));
}

/// A stand-in for `defaults` that prints what `<itself>.value` holds, or
/// fails as the real one does when the key is not set.
fn settable_defaults(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let program = dir.join("defaults");
    std::fs::write(
        &program,
        "#!/bin/sh\n[ -f \"$0.value\" ] || exit 1\ncat \"$0.value\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    program
}

/// Sets CrossOver's bottle folder as `defaults` at `program` reads it;
/// None takes the setting away.
fn set_bottle_dir(program: &Path, dir: Option<&str>) {
    let value = program.with_extension("value");
    match dir {
        Some(dir) => std::fs::write(value, format!("{dir}\n")).unwrap(),
        None => std::fs::remove_file(value).unwrap(),
    }
}

fn bottle_named(folder: &Path, name: &str) {
    std::fs::create_dir_all(folder.join(name)).unwrap();
    std::fs::write(folder.join(name).join("cxbottle.conf"), "[Bottle]\n").unwrap();
}

#[test]
fn a_bottle_folder_moved_in_crossover_is_read_from_then() {
    let tmp = tempdir();
    let home = tmp.path().join("home");
    let mut paths = Paths::under_home(&home);
    let program = settable_defaults(tmp.path());
    paths.defaults = Some(program.clone());
    let first = paths.bottle_dir.clone();
    bottle_named(&first, "Old");
    bottle_named(&home.join("Games"), "New");
    let engine = Engine::new(paths);
    let names = |engine: &Engine| -> Vec<String> {
        engine
            .bottles()
            .unwrap()
            .into_iter()
            .map(|b| b.name)
            .collect()
    };
    assert_eq!(names(&engine), ["Old"]);

    set_bottle_dir(&program, Some("~/Games"));
    assert_eq!(engine.reread_bottle_dir(), Some(home.join("Games")));
    assert_eq!(engine.bottle_dir(), home.join("Games"));
    assert_eq!(names(&engine), ["New"]);
    assert_eq!(engine.reread_bottle_dir(), None, "unchanged");

    set_bottle_dir(&program, None);
    assert_eq!(engine.reread_bottle_dir(), Some(first.clone()), "unset");
    assert_eq!(names(&engine), ["Old"]);
}

#[test]
fn an_engine_without_defaults_keeps_its_bottle_folder() {
    let tmp = tempdir();
    let paths = Paths::under_home(tmp.path());
    let dir = paths.bottle_dir.clone();
    let engine = Engine::new(paths);
    assert_eq!(engine.reread_bottle_dir(), None);
    assert_eq!(engine.bottle_dir(), dir);
}

#[test]
fn only_a_wine_holding_an_earlier_tool_s_identity_names_its_card() {
    let read = |summary| -> Result<Report> {
        Ok(Report {
            files: Vec::new(),
            summary,
        })
    };
    assert_eq!(
        earlier_card(
            RunnerKind::CrossOver,
            &read(Summary::PatchedEarlierIdentity)
        ),
        Some(Card::Rtx5090)
    );
    assert_eq!(
        earlier_card(RunnerKind::Yaagl, &read(Summary::PatchedEarlierIdentity)),
        None
    );
    for summary in [Summary::Patched, Summary::Original, Summary::PartlyPatched] {
        assert_eq!(
            earlier_card(RunnerKind::CrossOver, &read(summary.clone())),
            None,
            "{summary:?}"
        );
    }
}

/// A marked sample disk.
fn disk() -> tempfile::TempDir {
    let dir = crate::testing::sample_tempdir();
    std::fs::write(
        dir.path().join(crate::paths::SAMPLE_MARKER),
        crate::paths::SAMPLE_MARK,
    )
    .unwrap();
    dir
}

#[test]
fn a_sample_engine_reads_the_disk_and_keeps_every_write_in_it() {
    let dir = disk();
    let root = dir.path().canonicalize().unwrap();
    let engine = Engine::sample(dir.path()).unwrap();
    assert_eq!(engine.paths(), &Paths::sample(dir.path()).unwrap());
    assert_eq!(crate::fsx::confined_to(), Some(root.as_path()));
}

#[test]
fn a_sample_engine_lists_no_process_of_the_mac_and_ends_none() {
    let dir = disk();
    let engine = Engine::sample(dir.path()).unwrap();
    // A real process of this Mac, which a Force Quit that reached it
    // would end.
    let mut real = std::process::Command::new("/bin/sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let leftovers = engine.leftover_wine_processes();
    let ended = engine.force_quit_leftovers(&[real.id()]);
    let still_running = real.try_wait().unwrap().is_none();
    real.kill().unwrap();
    real.wait().unwrap();
    assert_eq!(leftovers, Vec::new());
    assert!(
        still_running,
        "the sample engine ended a process of the Mac"
    );
    assert_eq!(ended.len(), 1);
    assert!(
        !matches!(ended[0].outcome, QuitOutcome::Quit),
        "{:?}",
        ended[0]
    );
}

#[test]
fn only_a_sample_engine_reads_github_from_its_disk() {
    let mac = Engine::new(Paths::under_home(Path::new("/nonexistent-home")));
    assert!(mac.github.answers.is_none());
    let dir = disk();
    let sample = Engine::sample(dir.path()).unwrap();
    assert!(sample.github.answers.is_some());
}

#[test]
fn only_a_sample_engine_opens_and_quits_runners() {
    let mac = Engine::new(Paths::under_home(Path::new("/nonexistent-home")));
    let error = mac
        .set_sample_running(Path::new("/Applications/CrossOver.app"), true)
        .unwrap_err();
    assert!(matches!(error, Error::NotSampleDisk { .. }), "{error}");
}

#[test]
fn a_second_sample_disk_in_one_process_is_refused() {
    let first = disk();
    let second = disk();
    Engine::sample(first.path()).unwrap();
    let error = Engine::sample(second.path()).err().unwrap();
    assert!(
        matches!(&error, Error::NotSampleDisk { why, .. } if why.contains("runs on the sample disk")),
        "{error}"
    );
}

#[test]
fn a_folder_that_is_no_sample_disk_gets_no_sample_engine_and_confines_nothing() {
    let dir = tempdir();
    let error = Engine::sample(dir.path()).err().unwrap();
    assert!(matches!(error, Error::NotSampleDisk { .. }), "{error}");
    assert_eq!(crate::fsx::confined_to(), None);
}

/// A made-up CrossOver and bottle in a test folder off any sample disk,
/// both of which an engine on the Mac reads.
fn runner_and_bottle_off_the_disk(folder: &Path) -> (PathBuf, PathBuf) {
    let app = folder.join("CrossOver.app");
    crossover_bundle(&app, true);
    bottle_named(folder, "Steam");
    let bottle = folder.join("Steam");
    let mac = Engine::new(Paths::under_home(&folder.join("home")));
    assert!(
        mac.inspect_runner(&app).is_ok(),
        "the made-up CrossOver reads as none"
    );
    assert!(
        mac.bottle_at(&bottle).is_ok(),
        "the made-up bottle reads as none"
    );
    (app, bottle)
}

fn off_the_disk(result: Result<impl std::fmt::Debug>, path: &Path, call: &str) {
    match result {
        Err(Error::OffSampleDisk { path: refused }) => assert_eq!(refused, path, "{call}"),
        other => panic!("{call} on {}: {other:?}", path.display()),
    }
}

#[test]
fn a_sample_engine_reads_no_runner_or_bottle_off_its_disk_whoever_asks() {
    let elsewhere = tempdir();
    let (app, bottle) = runner_and_bottle_off_the_disk(elsewhere.path());
    let dir = disk();
    let engine = Engine::sample(dir.path()).unwrap();
    off_the_disk(engine.inspect_runner(&app), &app, "inspect_runner");
    off_the_disk(engine.bottle_at(&bottle), &bottle, "bottle_at");
}

#[test]
fn a_sample_engine_judges_no_runner_or_bottle_off_its_disk() {
    let elsewhere = tempdir();
    let (app, bottle) = runner_and_bottle_off_the_disk(elsewhere.path());
    let dir = disk();
    let engine = Engine::sample(dir.path()).unwrap();
    off_the_disk(engine.games_see(&app, Card::DEFAULT), &app, "games_see");
    off_the_disk(
        engine.games_see_bottle(&bottle, &app, Card::DEFAULT),
        &bottle,
        "games_see_bottle",
    );
    off_the_disk(engine.dxmt_view(&app), &app, "dxmt_view");
    off_the_disk(
        engine.check_gptk(&[], std::slice::from_ref(&bottle), None),
        &bottle,
        "check_gptk",
    );
    assert_eq!(
        engine
            .running(std::slice::from_ref(&app))
            .into_iter()
            .map(|r| (r.path, r.blockers))
            .collect::<Vec<_>>(),
        vec![(app, None)]
    );
}

#[test]
fn a_sample_engine_runs_no_job_on_a_runner_or_bottle_off_its_disk() {
    let elsewhere = tempdir();
    let (app, bottle) = runner_and_bottle_off_the_disk(elsewhere.path());
    let dir = disk();
    let on_disk = dir.path().join("Applications/CrossOver.app");
    crossover_bundle(&on_disk, true);
    let engine = Engine::sample(dir.path()).unwrap();
    off_the_disk(
        engine.restore_identity(&app, &[], &NoSink),
        &app,
        "restore_identity",
    );
    off_the_disk(
        engine.apply_identity(
            &on_disk,
            std::slice::from_ref(&bottle),
            Card::DEFAULT,
            &NoSink,
        ),
        &bottle,
        "apply_identity with a bottle off the disk",
    );
    off_the_disk(
        engine.restore_dxmt(&[], std::slice::from_ref(&bottle), &NoSink),
        &bottle,
        "restore_dxmt",
    );
}

mod handlers;

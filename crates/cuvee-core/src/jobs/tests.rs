//! The job rules: folding, the bottle gates, and every target getting one
//! outcome, on made-up runners and bottles.

use super::*;
use crate::crossover::ProcessProbe;
use crate::crossover::testing::crossover_bundle;
use crate::engine::{DLSS_NEEDS_MACOS, METALFX_MACOS};
use crate::error::{Blocker, Error};
use crate::report::FileState;
use crate::shader_cache::probe::{Declared, Limit, Probe};
use crate::testing::tempdir;
use crate::{Arch, Engine, Paths};
use std::cell::RefCell;
use std::fs;
use tempfile::TempDir;

fn file(label: &str, outcome: Outcome) -> FileReport {
    FileReport {
        label: label.into(),
        path: PathBuf::from(label),
        before: FileState::Original,
        after: FileState::Original,
        outcome,
        note: None,
    }
}

fn refused(reason: &str) -> Outcome {
    Outcome::Refused {
        reason: reason.into(),
    }
}

#[test]
fn nothing_done_folds_to_unchanged() {
    let files = [file("a", Outcome::Unchanged), file("b", Outcome::Unchanged)];
    assert_eq!(fold(&files), TargetOutcome::Unchanged);
}

#[test]
fn a_change_beside_unchanged_files_is_done() {
    let files = [file("a", Outcome::Unchanged), file("b", Outcome::Patched)];
    assert_eq!(fold(&files), TargetOutcome::Done);
    let files = [file(
        "a",
        Outcome::Restored {
            signature_verified: true,
        },
    )];
    assert_eq!(fold(&files), TargetOutcome::Done);
    assert_eq!(fold(&[file("a", Outcome::Resigned)]), TargetOutcome::Done);
}

#[test]
fn a_change_beside_a_refusal_is_partly_done_and_names_the_file() {
    let files = [
        file("winemac.so", Outcome::Unchanged),
        file("win32u.so", Outcome::Patched),
        file("D3DMetal", refused("unknown build")),
    ];
    assert_eq!(
        fold(&files),
        TargetOutcome::PartlyDone {
            reason: "D3DMetal: unknown build".into()
        }
    );
}

#[test]
fn refusals_alone_are_refused() {
    let files = [file("a", refused("x")), file("b", Outcome::Unchanged)];
    assert_eq!(
        fold(&files),
        TargetOutcome::Refused {
            reason: "a: x".into()
        }
    );
}

#[test]
fn any_failure_wins() {
    let files = [
        file("a", Outcome::Patched),
        file("b", refused("x")),
        file("c", Outcome::Failed { reason: "y".into() }),
    ];
    assert_eq!(
        fold(&files),
        TargetOutcome::Failed {
            reason: "c: y".into()
        }
    );
}

#[test]
fn bottles_get_the_identity_only_when_wine_reports_it() {
    assert_eq!(may_set_bottles("CrossOver", &Summary::Patched), Ok(()));
    for other in [
        Summary::Original,
        Summary::PatchedUnsigned,
        Summary::PatchedEarlierIdentity,
        Summary::PartlyPatched,
        Summary::Missing,
        Summary::Unsupported { reason: "r".into() },
    ] {
        let Err(reason) = may_set_bottles("CrossOver", &other) else {
            panic!("bottles set while Wine is {other:?}");
        };
        assert!(
            reason.starts_with("Left alone, because CrossOver's Wine"),
            "{reason}"
        );
    }
}

#[test]
fn a_bottle_left_alone_says_what_wine_is() {
    for (summary, why) in [
        (Summary::Original, "it is original"),
        (Summary::PatchedUnsigned, "it is patched but unsigned"),
        (
            Summary::PatchedEarlierIdentity,
            "it carries an earlier identity",
        ),
        (Summary::PartlyPatched, "it is partly patched"),
        (Summary::Missing, "its files are missing"),
        (
            Summary::Unsupported {
                reason: "unknown build".into(),
            },
            "unsupported: unknown build",
        ),
    ] {
        assert_eq!(
            may_set_bottles("CrossOver", &summary),
            Err(format!(
                "Left alone, because CrossOver's Wine does not report the identity ({why})."
            ))
        );
    }
    assert_eq!(describe(&Summary::Patched), "it is patched");
}

#[test]
fn bottles_lose_the_identity_only_when_no_wine_reports_it() {
    assert_eq!(may_unset_bottles(&[]), Ok(()));
    let Err(reason) = may_unset_bottles(&["CrossOver".into()]) else {
        panic!("bottles unset while CrossOver still reports the identity");
    };
    assert!(reason.contains("CrossOver still reports"), "{reason}");
}

#[test]
fn a_wine_with_any_patched_part_still_reports_the_identity() {
    assert!(reports_identity(&Summary::Patched));
    assert!(reports_identity(&Summary::PatchedUnsigned));
    assert!(reports_identity(&Summary::PatchedEarlierIdentity));
    assert!(reports_identity(&Summary::PartlyPatched));
    assert!(!reports_identity(&Summary::Original));
    assert!(!reports_identity(&Summary::Missing));
    assert!(!reports_identity(&Summary::Unsupported {
        reason: "r".into()
    }));
}

#[test]
fn bottle_changes_map_to_outcomes() {
    let changed = BottleChange {
        changed: true,
        ..BottleChange::default()
    };
    assert_eq!(bottle_outcome(&Ok(changed)), TargetOutcome::Done);
    assert_eq!(
        bottle_outcome(&Ok(BottleChange::default())),
        TargetOutcome::Unchanged
    );
    let skipped = BottleChange {
        skipped: Some("backend dxvk".into()),
        ..BottleChange::default()
    };
    assert_eq!(
        bottle_outcome(&Ok(skipped)),
        TargetOutcome::Refused {
            reason: "backend dxvk".into()
        }
    );
    assert!(matches!(
        bottle_outcome(&Err(Error::NoHome)),
        TargetOutcome::Failed { .. }
    ));
}

/// What a sink heard, in order.
#[derive(Default)]
struct Heard {
    finished: RefCell<Vec<(PathBuf, TargetOutcome)>>,
    steps: RefCell<Vec<String>>,
    logs: RefCell<Vec<String>>,
}

impl JobSink for Heard {
    fn step(&self, text: &str) {
        self.steps.borrow_mut().push(text.into());
    }
    fn log(&self, line: &str) {
        self.logs.borrow_mut().push(line.into());
    }
    fn target_finished(&self, path: &Path, outcome: &TargetOutcome) {
        self.finished
            .borrow_mut()
            .push((path.to_path_buf(), outcome.clone()));
    }
}

struct Running(Vec<PathBuf>);

impl ProcessProbe for Running {
    fn executables(&self) -> std::result::Result<Vec<PathBuf>, String> {
        Ok(self.0.clone())
    }
    fn wine_processes(&self) -> std::result::Result<Vec<crate::crossover::WineProcess>, String> {
        Ok(Vec::new())
    }
    fn force_quit(&self, pid: u32) -> std::result::Result<(), String> {
        Err(format!("no test of this probe quits pid {pid}"))
    }
}

const CONF: &str = "[EnvironmentVariables]\n\"CX_GRAPHICS_BACKEND\" = \"d3dmetal\"\n";

/// A CrossOver-shaped bundle whose Wine is no build the engine knows, and
/// two D3DMetal bottles.
struct Job {
    dir: TempDir,
    app: PathBuf,
    bottles: Vec<PathBuf>,
}

impl Job {
    fn new() -> Job {
        Job::with_wine(false)
    }

    /// The bundle with a Wine the engine knows.
    fn known() -> Job {
        Job::with_wine(true)
    }

    fn with_wine(known: bool) -> Job {
        let dir = tempdir();
        let app = dir.path().join("CrossOver.app");
        crossover_bundle(&app, known);
        let bottles: Vec<PathBuf> = ["One", "Two"]
            .iter()
            .map(|n| dir.path().join("Bottles").join(n))
            .collect();
        for b in &bottles {
            fs::create_dir_all(b).unwrap();
            fs::write(b.join("cxbottle.conf"), CONF).unwrap();
        }
        Job { dir, app, bottles }
    }

    fn engine(&self, running: Vec<PathBuf>) -> Engine {
        self.engine_with(Box::new(Running(running)))
    }

    fn engine_with(&self, probe: Box<dyn ProcessProbe>) -> Engine {
        self.engine_in(probe, None)
    }

    /// The user's cache folder of [`Job::engine_with_caches`].
    fn caches(&self) -> PathBuf {
        self.dir.path().join("caches")
    }

    /// [`Job::engine`] with the user's cache folder known, at
    /// [`Job::caches`].
    fn engine_with_caches(&self) -> Engine {
        self.engine_in(Box::new(Running(vec![])), Some(self.caches()))
    }

    fn engine_in(&self, probe: Box<dyn ProcessProbe>, caches: Option<PathBuf>) -> Engine {
        let mut paths = Paths::under_home(&self.dir.path().join("home"));
        paths.applications = vec![self.dir.path().to_path_buf()];
        paths.bottle_dir = self.dir.path().join("Bottles");
        paths.caches = caches;
        Engine::new(paths)
            .with_signer(Box::new(crate::patch::testing::FakeSigner::default()))
            .with_process_probe(probe)
            .with_shader_probe(Box::new(Declared::default()))
    }

    fn confs(&self) -> Vec<String> {
        self.bottles
            .iter()
            .map(|b| fs::read_to_string(b.join("cxbottle.conf")).unwrap())
            .collect()
    }
}

#[test]
fn a_refused_runner_leaves_every_named_bottle_alone_with_one_outcome_each() {
    let job = Job::new();
    let heard = Heard::default();
    for restore in [false, true] {
        heard.finished.borrow_mut().clear();
        let engine = job.engine(vec![]);
        let report = if restore {
            engine
                .restore_identity(&job.app, &job.bottles, &heard)
                .unwrap()
        } else {
            engine
                .apply_identity(&job.app, &job.bottles, crate::Card::Rtx5090, &heard)
                .unwrap()
        };
        assert!(
            matches!(report.runner.outcome, TargetOutcome::Refused { .. }),
            "{report:?}"
        );
        assert_eq!(report.bottles.len(), 2);
        assert_eq!(
            report
                .bottles
                .iter()
                .map(|b| b.path.clone())
                .collect::<Vec<_>>(),
            job.bottles
        );
        if !restore {
            for b in &report.bottles {
                let TargetOutcome::Refused { reason } = &b.outcome else {
                    panic!("bottle touched under a refused runner: {b:?}");
                };
                assert!(reason.starts_with("Left alone"), "{reason}");
            }
        }
        let finished: Vec<PathBuf> = heard
            .finished
            .borrow()
            .iter()
            .map(|(p, _)| p.clone())
            .collect();
        assert_eq!(
            finished,
            vec![
                job.app.clone(),
                job.bottles[0].clone(),
                job.bottles[1].clone()
            ]
        );
    }
    assert_eq!(job.confs(), vec![CONF.to_owned(), CONF.to_owned()]);
}

#[test]
fn a_path_that_is_no_runner_is_an_error_naming_it() {
    let job = Job::new();
    let nowhere = job.dir.path().join("Nothing.app");
    let Err(Error::NotRunner { path, .. }) =
        job.engine(vec![])
            .apply_identity(&nowhere, &job.bottles, crate::Card::Rtx5090, &NoSink)
    else {
        panic!("a job ran on no runner");
    };
    assert_eq!(path, nowhere);
    assert!(job.engine(vec![]).inspect_runner(&nowhere).is_err());
}

#[test]
fn a_path_that_is_no_bottle_is_an_error_before_anything_is_touched() {
    let job = Job::new();
    let mut bottles = job.bottles.clone();
    let nowhere = job.dir.path().join("not a bottle");
    fs::create_dir_all(&nowhere).unwrap();
    bottles.push(nowhere.clone());
    let heard = Heard::default();
    let Err(Error::NotBottle { path, .. }) =
        job.engine(vec![])
            .apply_identity(&job.app, &bottles, crate::Card::Rtx5090, &heard)
    else {
        panic!("a job ran with a folder that is no bottle");
    };
    assert_eq!(path, nowhere);
    assert!(heard.finished.borrow().is_empty());
    assert!(heard.steps.borrow().is_empty());
}

#[test]
fn blockers_stop_the_job_before_anything_is_touched() {
    let job = Job::new();
    let exe = job.app.join("Contents/MacOS/CrossOver");
    let heard = Heard::default();
    let Err(Error::Blocked { reasons }) =
        job.engine(vec![exe])
            .apply_identity(&job.app, &job.bottles, crate::Card::Rtx5090, &heard)
    else {
        panic!("a job ran while CrossOver runs");
    };
    assert_eq!(
        reasons,
        vec![Blocker::Running {
            app: job.app.clone()
        }]
    );
    assert!(heard.finished.borrow().is_empty());
    assert_eq!(job.confs(), vec![CONF.to_owned(), CONF.to_owned()]);
}

#[test]
fn the_runner_view_has_everything_in_one_value() {
    let job = Job::new();
    let engine = job.engine(vec![]);
    let runners = engine.runners();
    assert_eq!(runners.len(), 1);
    let runner = &runners[0];
    assert_eq!(runner.kind, crate::RunnerKind::CrossOver);
    assert_eq!(runner.name, "CrossOver");
    assert_eq!(runner.version.as_deref(), Some("27.0.0.1"));
    assert_eq!(runner.wine_version, None);
    assert!(matches!(runner.wine.summary, Summary::Unsupported { .. }));
    assert!(runner.blockers.is_empty());
    assert!(!runner.dxmt_present);
    assert!(!runner.arm_bottles);
    assert_eq!(engine.inspect_runner(&job.app).unwrap(), *runner);
    // Its arm64 Wine makes it run Arm bottles.
    crate::crossover::testing::with_arm64_wine(&job.app);
    assert!(engine.inspect_runner(&job.app).unwrap().arm_bottles);
}

#[test]
fn bottles_belong_to_the_crossover_family() {
    let job = Job::new();
    let bottles = job.engine(vec![]).bottles().unwrap();
    assert_eq!(bottles.len(), 2);
    assert!(
        bottles
            .iter()
            .all(|b| b.family == crate::RunnerKind::CrossOver)
    );
}

#[test]
fn a_bottle_picked_by_hand_is_judged_against_its_family_s_identity() {
    let job = Job::new();
    let engine = job.engine(vec![]);
    let before = engine.bottle_at(&job.bottles[0]).unwrap();
    engine
        .set_bottle_identity(
            &before,
            crate::RunnerKind::CrossOver.identity(crate::Card::Rtx5090),
        )
        .unwrap();
    let bottle = engine.bottle_at(&job.bottles[0]).unwrap();
    assert_eq!(bottle.family, crate::RunnerKind::CrossOver);
    assert_eq!(bottle.identity, BottleIdentity::Set);
    assert_eq!(bottle, engine.bottles().unwrap()[0]);
}

#[test]
fn bottle_log_lines_say_what_changed() {
    let change = BottleChange {
        changed: true,
        added: vec!["A".into(), "B".into()],
        removed: vec!["C".into()],
        kept_own: vec!["D".into()],
        skipped: None,
    };
    assert_eq!(
        bottle_log("Games", &Ok(change)),
        vec![
            "Bottle Games: set A, B",
            "Bottle Games: removed C",
            "Bottle Games: kept its own D",
        ]
    );
    let skipped = BottleChange {
        skipped: Some("backend dxvk has no GPU identity setting".into()),
        ..BottleChange::default()
    };
    assert_eq!(
        bottle_log("Games", &Ok(skipped)),
        vec!["Bottle Games: left alone: backend dxvk has no GPU identity setting"]
    );
    assert_eq!(
        bottle_log("Games", &Ok(BottleChange::default())),
        vec!["Bottle Games: unchanged"]
    );
    assert_eq!(
        bottle_log("Games", &Err(Error::NoHome)),
        vec!["Bottle Games: failed: the home folder is unknown because HOME is not set"]
    );
}

#[test]
fn a_patch_redone_with_no_original_kept_and_nothing_different_says_so() {
    let job = Job::known();
    let engine = job.engine(vec![]);
    engine
        .apply_identity(&job.app, &[], crate::Card::Rtx5090, &Heard::default())
        .unwrap();
    let keep_root = Paths::under_home(&job.dir.path().join("home")).keep_root;
    fs::remove_dir_all(&keep_root).unwrap();
    let heard = Heard::default();
    let report = engine
        .apply_identity(&job.app, &[], crate::Card::Rtx5090, &heard)
        .unwrap();
    assert_eq!(
        report.runner.outcome,
        TargetOutcome::Unchanged,
        "{report:?}"
    );
    let same = crate::report::WRITTEN_AGAIN_UNCHANGED;
    for file in &report.runner.wine.files {
        assert_eq!(file.note.as_deref(), Some(same), "{file:?}");
    }
    assert_eq!(
        *heard.logs.borrow(),
        vec![
            format!("winemac.so: unchanged. {same}"),
            format!("win32u.so: unchanged. {same}"),
        ]
    );
}

#[test]
fn a_job_logs_every_file_and_bottle_as_sentences() {
    let job = Job::known();
    let engine = job.engine(vec![]);
    let heard = Heard::default();
    let report = engine
        .apply_identity(&job.app, &job.bottles, crate::Card::Rtx5090, &heard)
        .unwrap();
    assert_eq!(report.runner.outcome, TargetOutcome::Done, "{report:?}");
    assert_eq!(
        *heard.logs.borrow(),
        vec![
            "winemac.so: patched",
            "win32u.so: patched",
            "Bottle One: set D3DM_DEVICE_ID, D3DM_DEVICE_DESCRIPTION",
            "Bottle Two: set D3DM_DEVICE_ID, D3DM_DEVICE_DESCRIPTION",
        ]
    );
    let heard = Heard::default();
    engine
        .apply_identity(&job.app, &job.bottles, crate::Card::Rtx5090, &heard)
        .unwrap();
    let same = crate::report::WRITTEN_AGAIN_UNCHANGED;
    assert_eq!(
        *heard.logs.borrow(),
        vec![
            format!("winemac.so: unchanged. {same}"),
            format!("win32u.so: unchanged. {same}"),
            "Bottle One: unchanged".to_owned(),
            "Bottle Two: unchanged".to_owned(),
        ]
    );
    let heard = Heard::default();
    engine
        .restore_identity(&job.app, &job.bottles, &heard)
        .unwrap();
    assert_eq!(
        *heard.logs.borrow(),
        vec![
            "winemac.so: restored",
            "win32u.so: restored",
            "Bottle One: removed D3DM_DEVICE_ID, D3DM_DEVICE_DESCRIPTION",
            "Bottle Two: removed D3DM_DEVICE_ID, D3DM_DEVICE_DESCRIPTION",
        ]
    );
    assert_eq!(job.confs(), vec![CONF.to_owned(), CONF.to_owned()]);
}

#[test]
fn a_bottle_left_alone_is_logged_with_the_reason() {
    let job = Job::new();
    let heard = Heard::default();
    job.engine(vec![])
        .apply_identity(&job.app, &job.bottles[..1], crate::Card::Rtx5090, &heard)
        .unwrap();
    let logs = heard.logs.borrow();
    assert_eq!(
        logs.last().map(String::as_str),
        Some(
            "Bottle One: Left alone, because CrossOver's Wine does not report the identity (unsupported: winemac.so: GPU identity: the code around it was not found)."
        ),
        "{logs:?}"
    );
}

/// Rule 4 with an install picked by hand beside a default one: its Wine
/// still reports the identity after a refused restore, so the bottles keep
/// it, although the default install reports nothing.
#[test]
fn bottles_keep_the_identity_while_the_job_s_own_install_still_reports_it() {
    let job = Job::new();
    let hand = job.dir.path().join("Elsewhere/CrossOver.app");
    crossover_bundle(&hand, true);
    let engine = job.engine(vec![]);
    assert_eq!(engine.find_crossover().len(), 1, "the default install");
    let report = engine
        .apply_identity(&hand, &job.bottles, crate::Card::Rtx5090, &NoSink)
        .unwrap();
    assert!(
        report
            .bottles
            .iter()
            .all(|b| b.outcome == TargetOutcome::Done)
    );
    // Without its kept originals the restore is refused.
    fs::remove_dir_all(engine.paths().keep_root.join("Originals")).unwrap();
    let report = engine
        .restore_identity(&hand, &job.bottles, &NoSink)
        .unwrap();
    assert!(
        matches!(report.runner.outcome, TargetOutcome::Refused { .. }),
        "{report:?}"
    );
    for bottle in &report.bottles {
        assert_eq!(
            bottle.outcome,
            TargetOutcome::Refused {
                reason: "Left alone, because Wine of CrossOver still reports the identity.".into()
            }
        );
    }
}

#[test]
fn the_engine_sets_and_unsets_a_bottle_s_identity() {
    let job = Job::new();
    let engine = job.engine(vec![]);
    let identity = crate::RunnerKind::CrossOver.identity(crate::Card::Rtx5090);
    let bottle = engine
        .inspect_bottle(&job.bottles[0], crate::RunnerKind::CrossOver.identities())
        .unwrap();
    let set = engine.set_bottle_identity(&bottle, identity).unwrap();
    assert_eq!(set.added.len(), 2, "{set:?}");
    let unset = engine.unset_bottle_identity(&bottle).unwrap();
    assert_eq!(unset.removed, set.added);
    assert_eq!(job.confs()[0], CONF);
}

#[test]
fn yaagl_folders_are_found_as_runners() {
    let job = Job::new();
    let mut paths = job.engine(vec![]).paths().clone();
    paths.application_support = job.dir.path().join("support");
    fs::create_dir_all(paths.application_support.join("Yaagl OS/wine")).unwrap();
    let engine = Engine::new(paths);
    assert_eq!(engine.find_yaagl().len(), 1);
    let kinds: Vec<crate::RunnerKind> = engine.runners().iter().map(|r| r.kind).collect();
    assert_eq!(
        kinds,
        vec![crate::RunnerKind::CrossOver, crate::RunnerKind::Yaagl]
    );
}

#[test]
fn a_windows_process_in_a_bottle_blocks_a_job_naming_it() {
    use crate::crossover::testing::{WineRunning, winedevice};
    let job = Job::known();
    let cwd = job.bottles[1].join("drive_c/windows");
    let engine = job.engine_with(Box::new(WineRunning(Ok(vec![winedevice(2535, &[&cwd])]))));
    let err = engine
        .apply_identity(
            &job.app,
            &job.bottles,
            crate::Card::Rtx5090,
            &Heard::default(),
        )
        .unwrap_err();
    let Error::Blocked { reasons } = err else {
        panic!("not blocked: {err:?}");
    };
    assert_eq!(
        reasons,
        vec![Blocker::InUse {
            app: job.bottles[1].clone(),
            pid: 2535,
            name: "winedevice.exe".into()
        }]
    );
    let untouched = fs::read_to_string(job.bottles[1].join("cxbottle.conf")).unwrap();
    assert_eq!(untouched, CONF);
    assert!(
        engine
            .apply_identity(
                &job.app,
                &job.bottles[..1],
                crate::Card::Rtx5090,
                &Heard::default()
            )
            .is_ok(),
        "a job leaving that bottle out goes ahead"
    );
}

/// Where every Wine keeps the library each of its processes loads, from
/// the folder holding its `lib`.
const NTDLL_IN_WINE: &str = "lib/wine/x86_64-unix/ntdll.so";

/// Puts Wine's ntdll.so below `wine`, the folder holding its `lib`, and
/// returns its path.
fn wine_at(wine: &Path) -> PathBuf {
    let ntdll = wine.join(NTDLL_IN_WINE);
    fs::create_dir_all(ntdll.parent().unwrap()).unwrap();
    fs::write(&ntdll, b"made up").unwrap();
    ntdll
}

/// A CrossOver bundle at `app`, its folders made too; returns the ntdll.so
/// of its Wine.
fn crossover_at(app: &Path) -> PathBuf {
    crossover_bundle(app, false);
    wine_at(&app.join(crate::crossover::SHARED_SUPPORT_DIR))
}

/// Asserts that a game with `files` open is not listed as a leftover, and
/// that Force Quit leaves it running.
fn assert_left_running(q: &Quits, files: &[&Path], case: &str) {
    let game = crate::crossover::testing::winedevice(2535, files);
    assert_eq!(q.listed(&game), Vec::<u32>::new(), "{case}");
    let (results, quits) = q.run(vec![Ok(vec![game])], Ok(()), &[2535]);
    assert!(quits.is_empty(), "{case}");
    assert_eq!(
        results[0].outcome,
        crate::QuitOutcome::NotLeftover,
        "{case}"
    );
}

/// Asserts that a process with `files` open is listed as a leftover, and
/// that Force Quit ends it.
fn assert_left_behind(q: &Quits, files: &[&Path], case: &str) {
    let left = crate::crossover::testing::winedevice(2535, files);
    assert_eq!(q.listed(&left), vec![2535], "{case}");
    let (results, quits) = q.run(vec![Ok(vec![left]), Ok(vec![])], Ok(()), &[2535]);
    assert_eq!(quits, vec![2535], "{case}");
    assert_eq!(results[0].outcome, crate::QuitOutcome::Quit, "{case}");
}

#[test]
fn a_game_of_a_crossover_picked_by_hand_is_no_leftover() {
    let q = Quits::new();
    let app = q.job.dir.path().join("Games/CrossOver.app");
    let ntdll = crossover_at(&app);
    let engine = q.job.engine(vec![]);
    assert!(engine.inspect_crossover(&app).is_ok(), "it can be picked");
    assert!(
        engine.find_crossover().iter().all(|found| found.app != app),
        "Cuvee does not find it by itself"
    );
    assert_left_running(&q, &[&q.bottle(), &ntdll], "picked by hand");
}

#[test]
fn a_game_of_a_runner_cuvee_never_heard_of_is_no_leftover() {
    let q = Quits::new();
    let dir = q.job.dir.path();
    let renamed = crossover_at(&q.job.app.with_file_name("CrossOver 26.app"));
    assert_left_running(&q, &[&q.bottle(), &renamed], "under another name");
    let elsewhere = crossover_at(&dir.join("Disk/Tools/CrossOver.app"));
    assert_left_running(&q, &[&q.bottle(), &elsewhere], "in another folder");
    let yaagl = dir.join("Disk/Yaagl OS");
    let in_yaagl = wine_at(&yaagl.join("wine"));
    let prefix = yaagl.join("wineprefix/drive_c/windows");
    assert_left_running(&q, &[&prefix, &in_yaagl], "a Yaagl elsewhere");
}

#[test]
fn a_game_of_another_wine_still_installed_is_no_leftover() {
    let q = Quits::new();
    let dir = q.job.dir.path();
    let ntdll = wine_at(&dir.join("Other Tool/Libraries/Wine"));
    let prefix = dir.join("Other Tool/Bottles/One/drive_c/windows");
    assert_left_running(&q, &[&prefix, &ntdll], "another Wine");
}

#[test]
fn a_process_from_before_its_runner_s_update_is_in_use_and_no_leftover() {
    let q = Quits::new();
    // The old bundle is gone and a new one stands at its path.
    fs::remove_dir_all(&q.job.app).unwrap();
    assert_eq!(crossover_at(&q.job.app), q.in_app);
    let game = q.runners(2535);
    assert_left_running(&q, &[&q.in_app], "updated in place");
    let probe = crate::crossover::testing::WineRunning(Ok(vec![game]));
    assert_eq!(
        q.job
            .engine_with(Box::new(probe))
            .running(std::slice::from_ref(&q.job.app))
            .into_iter()
            .map(|r| (r.path, r.blockers))
            .collect::<Vec<_>>(),
        vec![(
            q.job.app.clone(),
            Some(vec![Blocker::InUse {
                app: q.job.app.clone(),
                pid: 2535,
                name: "winedevice.exe".into()
            }])
        )]
    );
}

#[test]
fn a_process_of_a_deleted_runner_is_a_leftover() {
    let q = Quits::new();
    let app = q.job.dir.path().join("Games/CrossOver.app");
    let ntdll = crossover_at(&app);
    fs::remove_dir_all(&app).unwrap();
    assert_left_behind(&q, &[&q.bottle(), &ntdll], "deleted");
}

#[test]
fn a_process_of_a_runner_in_a_trash_is_a_leftover() {
    let q = Quits::new();
    let dir = q.job.dir.path();
    // The user's own, then the one of a volume, a folder for each user.
    for trash in [".Trash", ".Trashes/501"] {
        let ntdll = crossover_at(&dir.join(trash).join("CrossOver.app"));
        assert!(ntdll.is_file(), "macOS keeps it there until it is emptied");
        assert_left_behind(&q, &[&q.bottle(), &ntdll], trash);
    }
}

#[test]
fn a_leftover_s_bottle_may_be_anywhere() {
    let q = Quits::new();
    // A folder named as Yaagl's own Wine folder, above the bottle.
    fs::create_dir_all(q.job.dir.path().join("wine")).unwrap();
    assert_left_behind(&q, &[&q.bottle(), &q.removed], "beside a wine folder");
}

#[test]
fn a_process_whose_wine_is_not_listed_is_no_leftover() {
    let q = Quits::new();
    assert_left_running(&q, &[], "ended between ps and lsof");
    assert_left_running(&q, &[&q.bottle()], "only its bottle listed");
}

#[test]
fn a_process_whose_wine_cannot_be_checked_is_no_leftover() {
    use std::os::unix::fs::PermissionsExt;
    let q = Quits::new();
    let locked = q.job.dir.path().join("Locked");
    let ntdll = crossover_at(&locked.join("CrossOver.app"));
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let checked = ntdll.try_exists();
    let game = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        assert!(checked.is_err(), "a folder that may not be entered");
        assert_left_running(&q, &[&ntdll], "not checkable");
    }));
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    game.unwrap();
}

#[test]
fn a_path_lsof_could_not_write_out_is_no_proof_of_a_removal() {
    let q = Quits::new();
    let escaped = PathBuf::from("/Apps/Cross\\x07Over.app").join(NTDLL_IN_WINE);
    assert_left_running(&q, &[&escaped], "an escaped path");
}

#[test]
fn a_process_with_files_of_two_wines_is_a_leftover_only_when_both_are_gone() {
    let q = Quits::new();
    let gone = q.job.dir.path().join("Gone.app").join(NTDLL_IN_WINE);
    assert_left_running(&q, &[&q.removed, &q.in_app], "the second is there");
    assert_left_running(&q, &[&q.in_app, &q.removed], "the first is there");
    assert_left_behind(&q, &[&q.removed, &gone], "both gone");
}

#[test]
fn processes_that_cannot_be_listed_are_no_leftovers() {
    use crate::crossover::testing::WineRunning;
    let job = Job::known();
    let failing = job.engine_with(Box::new(WineRunning(Err("no lsof".into()))));
    assert!(failing.leftover_wine_processes().is_empty());
}

/// A probe that lists `listings` in turn, the last one again once they run
/// out, and records each pid it is asked to force quit, answering `quit`.
struct Quitting {
    listings: std::sync::Mutex<
        std::collections::VecDeque<std::result::Result<Vec<crate::crossover::WineProcess>, String>>,
    >,
    quit: std::result::Result<(), String>,
    quits: std::sync::Arc<std::sync::Mutex<Vec<u32>>>,
}

impl ProcessProbe for Quitting {
    fn executables(&self) -> std::result::Result<Vec<PathBuf>, String> {
        Ok(Vec::new())
    }
    fn wine_processes(&self) -> std::result::Result<Vec<crate::crossover::WineProcess>, String> {
        let mut listings = self.listings.lock().unwrap();
        if listings.len() > 1 {
            listings.pop_front().unwrap()
        } else {
            listings.front().unwrap().clone()
        }
    }
    fn force_quit(&self, pid: u32) -> std::result::Result<(), String> {
        self.quits.lock().unwrap().push(pid);
        self.quit.clone()
    }
}

type Listing = std::result::Result<Vec<crate::crossover::WineProcess>, String>;

/// A runner the engine finds, the ntdll.so of a CrossOver since removed,
/// and the runner's own.
struct Quits {
    job: Job,
    removed: PathBuf,
    in_app: PathBuf,
}

impl Quits {
    fn new() -> Quits {
        let job = Job::known();
        let removed = job
            .dir
            .path()
            .join("Removed.app")
            .join(crate::crossover::SHARED_SUPPORT_DIR)
            .join(NTDLL_IN_WINE);
        let in_app = wine_at(&job.app.join(crate::crossover::SHARED_SUPPORT_DIR));
        Quits {
            job,
            removed,
            in_app,
        }
    }

    /// A folder of a bottle, open in every process that runs in it.
    fn bottle(&self) -> PathBuf {
        self.job.bottles[0].join("drive_c/windows")
    }

    /// The pids listed as leftovers while only `process` runs.
    fn listed(&self, process: &crate::crossover::WineProcess) -> Vec<u32> {
        let running = crate::crossover::testing::WineRunning(Ok(vec![process.clone()]));
        self.job
            .engine_with(Box::new(running))
            .leftover_wine_processes()
            .iter()
            .map(|listed| listed.pid)
            .collect()
    }

    fn leftover(&self, pid: u32) -> crate::crossover::WineProcess {
        crate::crossover::testing::winedevice(pid, &[&self.removed])
    }

    fn runners(&self, pid: u32) -> crate::crossover::WineProcess {
        crate::crossover::testing::winedevice(pid, &[&self.in_app])
    }

    /// Force Quits `pids` with a probe listing `listings` and answering
    /// `quit`; the results and the pids signalled.
    fn run(
        &self,
        listings: Vec<Listing>,
        quit: std::result::Result<(), String>,
        pids: &[u32],
    ) -> (Vec<crate::QuitResult>, Vec<u32>) {
        let quits = std::sync::Arc::default();
        let engine = self.job.engine_with(Box::new(Quitting {
            listings: std::sync::Mutex::new(listings.into()),
            quit,
            quits: std::sync::Arc::clone(&quits),
        }));
        let results = engine.force_quit_leftovers(pids);
        let quits = quits.lock().unwrap().clone();
        (results, quits)
    }
}

fn messages(results: &[crate::QuitResult]) -> Vec<String> {
    results.iter().map(crate::QuitResult::message).collect()
}

#[test]
fn a_leftover_force_quit_ends_and_says_so() {
    let q = Quits::new();
    let (results, quits) = q.run(
        vec![Ok(vec![q.leftover(2535)]), Ok(vec![])],
        Ok(()),
        &[2535],
    );
    assert_eq!(quits, vec![2535]);
    assert_eq!(
        results,
        vec![crate::QuitResult {
            pid: 2535,
            name: Some("winedevice.exe".into()),
            outcome: crate::QuitOutcome::Quit,
        }]
    );
    assert_eq!(
        messages(&results),
        vec!["winedevice.exe (pid 2535) has ended."]
    );
}

#[test]
fn a_leftover_ending_on_a_later_check_is_quit() {
    let q = Quits::new();
    let left = Ok(vec![q.leftover(2535)]);
    let (results, _) = q.run(
        vec![left.clone(), left.clone(), left, Ok(vec![])],
        Ok(()),
        &[2535],
    );
    assert_eq!(results[0].outcome, crate::QuitOutcome::Quit);
}

#[test]
fn a_leftover_already_ended_is_gone_and_not_signalled() {
    let q = Quits::new();
    let (results, quits) = q.run(vec![Ok(vec![])], Ok(()), &[2535]);
    assert!(quits.is_empty());
    assert_eq!(results[0].outcome, crate::QuitOutcome::Gone);
    assert_eq!(results[0].name, None);
    assert_eq!(messages(&results), vec!["pid 2535 had already ended."]);
}

#[test]
fn a_leftover_ending_as_it_is_signalled_is_gone() {
    let q = Quits::new();
    let (results, quits) = q.run(
        vec![Ok(vec![q.leftover(2535)]), Ok(vec![])],
        Err("kill: 2535: No such process".into()),
        &[2535],
    );
    assert_eq!(quits, vec![2535]);
    assert_eq!(results[0].outcome, crate::QuitOutcome::Gone);
    assert_eq!(
        messages(&results),
        vec!["winedevice.exe (pid 2535) had already ended."]
    );
}

#[test]
fn a_pid_reused_by_a_runner_s_process_is_left_running() {
    let q = Quits::new();
    let (results, quits) = q.run(vec![Ok(vec![q.runners(2535)])], Ok(()), &[2535]);
    assert!(quits.is_empty(), "a runner's process is never signalled");
    assert_eq!(results[0].outcome, crate::QuitOutcome::NotLeftover);
    assert_eq!(
        messages(&results),
        vec!["pid 2535 is no longer a leftover Wine process, so it was left running."]
    );
}

#[test]
fn a_leftover_that_cannot_be_signalled_says_why() {
    let q = Quits::new();
    let (results, _) = q.run(
        vec![Ok(vec![q.leftover(2535)])],
        Err("kill: 2535: Operation not permitted".into()),
        &[2535],
    );
    assert_eq!(
        messages(&results),
        vec![
            "winedevice.exe (pid 2535) could not be force quit: kill: 2535: Operation not permitted"
        ]
    );
}

#[test]
fn a_leftover_surviving_force_quit_fails() {
    let q = Quits::new();
    let (results, quits) = q.run(vec![Ok(vec![q.leftover(2535)])], Ok(()), &[2535]);
    assert_eq!(quits, vec![2535], "signalled once, then only looked for");
    assert_eq!(
        results[0].outcome,
        crate::QuitOutcome::Failed {
            why: "winedevice.exe (pid 2535) is still running after Force Quit.".into()
        }
    );
}

#[test]
fn processes_that_cannot_be_listed_are_left_running() {
    let q = Quits::new();
    let (results, quits) = q.run(vec![Err("lsof: denied".into())], Ok(()), &[2535]);
    assert!(quits.is_empty());
    assert_eq!(
        messages(&results),
        vec!["pid 2535 was left running: the Wine processes could not be listed (lsof: denied)."]
    );
}

#[test]
fn a_force_quit_that_cannot_be_checked_says_so() {
    let q = Quits::new();
    let (results, _) = q.run(
        vec![Ok(vec![q.leftover(2535)]), Err("lsof: denied".into())],
        Ok(()),
        &[2535],
    );
    assert_eq!(
        messages(&results),
        vec![
            "winedevice.exe (pid 2535) was sent Force Quit, but whether it ended could not be checked (lsof: denied)."
        ]
    );
}

#[test]
fn no_pids_quit_nothing() {
    let q = Quits::new();
    let (results, quits) = q.run(vec![Ok(vec![q.leftover(2535)])], Ok(()), &[]);
    assert!(results.is_empty());
    assert!(quits.is_empty());
}

#[test]
fn the_processes_listed_now_decide_not_the_pids_given() {
    let q = Quits::new();
    let (results, quits) = q.run(
        vec![
            Ok(vec![q.runners(2), q.leftover(1)]),
            Ok(vec![q.runners(2)]),
        ],
        Ok(()),
        &[3, 2, 1],
    );
    assert_eq!(quits, vec![1]);
    let outcomes: Vec<_> = results.iter().map(|r| (r.pid, r.outcome.clone())).collect();
    assert_eq!(
        outcomes,
        vec![
            (3, crate::QuitOutcome::Gone),
            (2, crate::QuitOutcome::NotLeftover),
            (1, crate::QuitOutcome::Quit),
        ]
    );
}

#[test]
fn a_pid_given_twice_is_quit_once() {
    let q = Quits::new();
    let (results, quits) = q.run(
        vec![Ok(vec![q.leftover(2535)]), Ok(vec![])],
        Ok(()),
        &[2535, 2535],
    );
    assert_eq!(quits, vec![2535]);
    assert_eq!(results.len(), 1);
}

// Cards: a runner reports the card it is made to, and moves between cards.

#[test]
fn a_runner_reads_as_the_card_it_was_patched_as() {
    let job = Job::known();
    let engine = job.engine(vec![]);
    let before = engine.inspect_runner(&job.app).unwrap();
    assert_eq!(before.card, None);
    assert_eq!(before.wine.summary, Summary::Original);
    for card in crate::Card::ALL {
        engine
            .apply_identity(&job.app, &[], card, &Heard::default())
            .unwrap();
        let runner = engine.inspect_runner(&job.app).unwrap();
        assert_eq!(runner.card, Some(card));
        assert_eq!(runner.wine.summary, Summary::Patched, "{card:?}");
    }
}

#[test]
fn moving_a_runner_to_another_card_keeps_the_vendor_s_original() {
    let job = Job::known();
    let engine = job.engine(vec![]);
    let original = fs::read(
        job.app
            .join("Contents/SharedSupport/CrossOver/lib/wine/x86_64-unix/winemac.so"),
    )
    .unwrap();
    engine
        .apply_identity(&job.app, &[], crate::Card::Rtx5090, &Heard::default())
        .unwrap();
    let moved = engine
        .apply_identity(&job.app, &[], crate::Card::Rtx4070, &Heard::default())
        .unwrap();
    assert_eq!(moved.runner.outcome, TargetOutcome::Done, "{moved:?}");
    engine
        .restore_identity(&job.app, &[], &Heard::default())
        .unwrap();
    let runner = engine.inspect_runner(&job.app).unwrap();
    assert_eq!(runner.card, None);
    assert_eq!(runner.wine.summary, Summary::Original);
    assert_eq!(
        fs::read(
            job.app
                .join("Contents/SharedSupport/CrossOver/lib/wine/x86_64-unix/winemac.so")
        )
        .unwrap(),
        original
    );
}

#[test]
fn a_bottle_set_to_another_card_holds_that_card_alone() {
    let job = Job::known();
    let engine = job.engine(vec![]);
    let bottles = &job.bottles[..1];
    engine
        .apply_identity(&job.app, bottles, crate::Card::Rtx5090, &Heard::default())
        .unwrap();
    assert_eq!(
        engine.bottle_at(&bottles[0]).unwrap().card,
        Some(crate::Card::Rtx5090)
    );
    engine
        .apply_identity(&job.app, bottles, crate::Card::Rtx4080, &Heard::default())
        .unwrap();
    let bottle = engine.bottle_at(&bottles[0]).unwrap();
    assert_eq!(bottle.card, Some(crate::Card::Rtx4080));
    assert_eq!(bottle.identity, crate::BottleIdentity::Set);
    let conf = &job.confs()[0];
    assert!(conf.contains("\"D3DM_DEVICE_ID\" = \"0x2704\""), "{conf}");
    assert!(!conf.contains("2B85"), "{conf}");
    assert_eq!(conf.matches("D3DM_DEVICE_DESCRIPTION").count(), 1, "{conf}");
}

#[test]
fn unsetting_a_bottle_takes_out_any_card_cuvee_wrote() {
    let job = Job::known();
    let engine = job.engine(vec![]);
    let bottles = &job.bottles[..1];
    engine
        .apply_identity(&job.app, bottles, crate::Card::Rtx4070, &Heard::default())
        .unwrap();
    engine
        .restore_identity(&job.app, bottles, &Heard::default())
        .unwrap();
    assert_eq!(job.confs()[0], CONF);
    assert_eq!(engine.bottle_at(&bottles[0]).unwrap().card, None);
}

#[test]
fn a_crossover_26_wine_takes_the_identity_at_its_own_site() {
    use crate::macho::testing::image;
    use crate::patch::testing::VENDOR;
    use crate::sites::testing::winemac_26_text;
    let job = Job::known();
    let winemac = job
        .app
        .join("Contents/SharedSupport/CrossOver/lib/wine/x86_64-unix/winemac.so");
    let original = image(&winemac_26_text(0x5A), VENDOR);
    fs::write(&winemac, &original).unwrap();
    let engine = job.engine(vec![]);
    let report = engine
        .apply_identity(&job.app, &[], crate::Card::Rtx5090, &Heard::default())
        .unwrap();
    assert_eq!(report.runner.outcome, TargetOutcome::Done, "{report:?}");
    assert_eq!(report.runner.wine.summary, Summary::Patched);
    assert_ne!(fs::read(&winemac).unwrap(), original);
    let restored = engine
        .restore_identity(&job.app, &[], &Heard::default())
        .unwrap();
    assert_eq!(restored.runner.wine.summary, Summary::Original);
    assert_eq!(fs::read(&winemac).unwrap(), original);
}

/// A checker that accepts every script, as `perl -c` does a good one.
struct AcceptScript;

impl crate::script::Checker for AcceptScript {
    fn check(&self, _: &Path) -> std::result::Result<(), String> {
        Ok(())
    }
}

#[test]
fn hiding_wineloader_hides_it_in_every_file_and_showing_puts_them_back() {
    let job = Job::new();
    crate::wineloader::testing::put_in(&job.app);
    let launcher = job.app.join("Contents/SharedSupport/CrossOver/bin/wine");
    let engine = job.engine(vec![]).with_checker(Box::new(AcceptScript));
    let wineloader = |engine: &Engine| {
        engine
            .inspect_runner(&job.app)
            .unwrap()
            .wineloader
            .unwrap()
            .summary
    };
    assert_eq!(wineloader(&engine), crate::Summary::Original);
    let heard = Heard::default();
    let report = engine
        .set_wineloader_hidden(&job.app, true, &heard)
        .unwrap();
    assert_eq!(report.runner.outcome, TargetOutcome::Done, "{report:#?}");
    assert_eq!(report.runner.wine.files.len(), 2);
    assert!(report.bottles.is_empty());
    assert_eq!(*heard.steps.borrow(), ["Hiding WINELOADER from games"]);
    assert_eq!(
        *heard.finished.borrow(),
        [(job.app.clone(), TargetOutcome::Done)]
    );
    assert!(
        fs::read_to_string(&launcher)
            .unwrap()
            .contains("delete $ENV{WINELOADER};")
    );
    assert_eq!(wineloader(&engine), crate::Summary::Patched);
    let heard = Heard::default();
    let report = engine
        .set_wineloader_hidden(&job.app, false, &heard)
        .unwrap();
    assert_eq!(report.runner.outcome, TargetOutcome::Done, "{report:#?}");
    assert_eq!(*heard.steps.borrow(), ["Putting WINELOADER back"]);
    assert_eq!(
        fs::read_to_string(&launcher).unwrap(),
        crate::wineloader::testing::LAUNCHER
    );
    assert_eq!(wineloader(&engine), crate::Summary::Original);
}

#[test]
fn hiding_wineloader_is_blocked_while_crossover_runs() {
    let job = Job::new();
    crate::wineloader::testing::put_in(&job.app);
    let exe = job.app.join("Contents/MacOS/CrossOver");
    let engine = job.engine(vec![exe]).with_checker(Box::new(AcceptScript));
    let heard = Heard::default();
    let Err(Error::Blocked { reasons }) = engine.set_wineloader_hidden(&job.app, true, &heard)
    else {
        panic!("WINELOADER was hidden while CrossOver runs");
    };
    assert_eq!(
        reasons,
        vec![Blocker::Running {
            app: job.app.clone()
        }]
    );
    assert!(heard.steps.borrow().is_empty());
    assert_eq!(
        fs::read_to_string(job.app.join("Contents/SharedSupport/CrossOver/bin/wine")).unwrap(),
        crate::wineloader::testing::LAUNCHER
    );
}

#[test]
fn hiding_wineloader_is_blocked_when_a_file_cannot_be_written() {
    use std::os::unix::fs::PermissionsExt;
    let job = Job::new();
    crate::wineloader::testing::put_in(&job.app);
    let bin = job.app.join("Contents/SharedSupport/CrossOver/bin");
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o555)).unwrap();
    let result = job
        .engine(vec![])
        .with_checker(Box::new(AcceptScript))
        .set_wineloader_hidden(&job.app, true, &Heard::default());
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    let Err(Error::Blocked { reasons }) = result else {
        panic!("{result:?}");
    };
    assert_eq!(reasons, vec![Blocker::NotWritable { path: bin }]);
}

#[test]
fn hiding_wineloader_is_for_crossover_only() {
    let job = Job::new();
    let mut paths = job.engine(vec![]).paths().clone();
    paths.application_support = job.dir.path().join("support");
    let yaagl = paths.application_support.join("Yaagl OS");
    fs::create_dir_all(yaagl.join("wine")).unwrap();
    let engine = Engine::new(paths);
    let runner = engine
        .runners()
        .into_iter()
        .find(|r| r.kind == crate::RunnerKind::Yaagl)
        .unwrap();
    assert_eq!(runner.wineloader, None);
    let error = engine
        .set_wineloader_hidden(&runner.path, true, &Heard::default())
        .unwrap_err();
    assert!(
        matches!(&error, Error::NotRunner { why, .. } if why.contains("CrossOver only")),
        "{error:?}"
    );
}

#[test]
fn starting_launcher_apps_with_variables_adds_the_block_and_turning_it_off_takes_it_out() {
    let job = Job::new();
    crate::launcher_env::testing::put_launcher(&job.app);
    let launcher = job.app.join("Contents/SharedSupport/CrossOver/bin/wine");
    let engine = job.engine(vec![]).with_checker(Box::new(AcceptScript));
    let state = |engine: &Engine| {
        engine
            .inspect_runner(&job.app)
            .unwrap()
            .launcher_env
            .unwrap()
            .summary
    };
    assert_eq!(state(&engine), crate::Summary::Original);
    let heard = Heard::default();
    let report = engine.set_launcher_env(&job.app, true, &heard).unwrap();
    assert_eq!(report.runner.outcome, TargetOutcome::Done, "{report:#?}");
    assert_eq!(report.runner.wine.files.len(), 1);
    assert!(report.bottles.is_empty());
    assert_eq!(
        *heard.steps.borrow(),
        ["Starting launcher apps with the bottle's variables"]
    );
    assert_eq!(
        *heard.finished.borrow(),
        [(job.app.clone(), TargetOutcome::Done)]
    );
    assert!(
        fs::read_to_string(&launcher)
            .unwrap()
            .contains(crate::launcher_env::MARKER)
    );
    assert_eq!(state(&engine), crate::Summary::Patched);
    let heard = Heard::default();
    let report = engine.set_launcher_env(&job.app, false, &heard).unwrap();
    assert_eq!(report.runner.outcome, TargetOutcome::Done, "{report:#?}");
    assert_eq!(
        *heard.steps.borrow(),
        ["Starting launcher apps as CrossOver ships"]
    );
    assert_eq!(
        fs::read_to_string(&launcher).unwrap(),
        crate::launcher_env::testing::LAUNCHER
    );
    assert_eq!(state(&engine), crate::Summary::Original);
}

#[test]
fn starting_launcher_apps_with_variables_is_blocked_while_crossover_runs() {
    let job = Job::new();
    crate::launcher_env::testing::put_launcher(&job.app);
    let exe = job.app.join("Contents/MacOS/CrossOver");
    let engine = job.engine(vec![exe]).with_checker(Box::new(AcceptScript));
    let heard = Heard::default();
    let Err(Error::Blocked { reasons }) = engine.set_launcher_env(&job.app, true, &heard) else {
        panic!("the launcher was changed while CrossOver runs");
    };
    assert_eq!(
        reasons,
        vec![Blocker::Running {
            app: job.app.clone()
        }]
    );
    assert!(heard.steps.borrow().is_empty());
    assert_eq!(
        fs::read_to_string(job.app.join("Contents/SharedSupport/CrossOver/bin/wine")).unwrap(),
        crate::launcher_env::testing::LAUNCHER
    );
}

#[test]
fn starting_launcher_apps_with_variables_is_blocked_when_the_launcher_cannot_be_written() {
    use std::os::unix::fs::PermissionsExt;
    let job = Job::new();
    crate::launcher_env::testing::put_launcher(&job.app);
    let bin = job.app.join("Contents/SharedSupport/CrossOver/bin");
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o555)).unwrap();
    let result = job
        .engine(vec![])
        .with_checker(Box::new(AcceptScript))
        .set_launcher_env(&job.app, true, &Heard::default());
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    let Err(Error::Blocked { reasons }) = result else {
        panic!("{result:?}");
    };
    assert_eq!(reasons, vec![Blocker::NotWritable { path: bin }]);
}

#[test]
fn starting_launcher_apps_with_variables_is_for_crossover_only() {
    let job = Job::new();
    let mut paths = job.engine(vec![]).paths().clone();
    paths.application_support = job.dir.path().join("support");
    let yaagl = paths.application_support.join("Yaagl OS");
    fs::create_dir_all(yaagl.join("wine")).unwrap();
    let engine = Engine::new(paths);
    let runner = engine
        .runners()
        .into_iter()
        .find(|r| r.kind == crate::RunnerKind::Yaagl)
        .unwrap();
    assert_eq!(runner.launcher_env, None);
    let error = engine
        .set_launcher_env(&runner.path, true, &Heard::default())
        .unwrap_err();
    assert!(
        matches!(&error, Error::NotRunner { why, .. } if why.contains("CrossOver only")),
        "{error:?}"
    );
}

#[test]
fn filling_in_cpu_features_installs_the_library_and_turning_it_off_takes_both_out() {
    let job = Job::new();
    let bundled = crate::library::testing::put_in(&job.app, job.dir.path(), Arch::Intel);
    let unix = job
        .app
        .join("Contents/SharedSupport/CrossOver/lib/wine/x86_64-unix");
    let engine = job.engine(vec![]).with_library(Arch::Intel, bundled);
    let state = |engine: &Engine| {
        engine
            .inspect_runner(&job.app)
            .unwrap()
            .cpu_features
            .unwrap()
            .summary
    };
    assert_eq!(state(&engine), crate::Summary::Original);
    let heard = Heard::default();
    let report = engine.set_cpu_features(&job.app, true, &heard).unwrap();
    assert_eq!(report.runner.outcome, TargetOutcome::Done, "{report:#?}");
    assert_eq!(report.runner.wine.files.len(), 3);
    assert!(report.bottles.is_empty());
    assert_eq!(
        *heard.steps.borrow(),
        ["Filling in the CPU features Rosetta lacks"]
    );
    assert_eq!(
        *heard.finished.borrow(),
        [(job.app.clone(), TargetOutcome::Done)]
    );
    assert!(unix.join("cuvee.dylib").exists());
    assert_eq!(state(&engine), crate::Summary::Patched);
    let heard = Heard::default();
    let report = engine.set_cpu_features(&job.app, false, &heard).unwrap();
    assert_eq!(report.runner.outcome, TargetOutcome::Done, "{report:#?}");
    assert_eq!(
        *heard.steps.borrow(),
        ["Leaving the CPU features as Rosetta has them"]
    );
    assert!(!unix.join("cuvee.dylib").exists());
    assert_eq!(
        fs::read(unix.join("ntdll.so")).unwrap(),
        crate::ntdll::testing::shipped()
    );
    assert_eq!(state(&engine), crate::Summary::Original);
}

#[test]
fn filling_in_cpu_features_is_blocked_while_crossover_runs() {
    let job = Job::new();
    let bundled = crate::library::testing::put_in(&job.app, job.dir.path(), Arch::Intel);
    let exe = job.app.join("Contents/MacOS/CrossOver");
    let engine = job.engine(vec![exe]).with_library(Arch::Intel, bundled);
    let heard = Heard::default();
    let Err(Error::Blocked { reasons }) = engine.set_cpu_features(&job.app, true, &heard) else {
        panic!("ntdll.so was changed while CrossOver runs");
    };
    assert_eq!(
        reasons,
        vec![Blocker::Running {
            app: job.app.clone()
        }]
    );
    assert!(heard.steps.borrow().is_empty());
    let unix = job
        .app
        .join("Contents/SharedSupport/CrossOver/lib/wine/x86_64-unix");
    assert!(!unix.join("cuvee.dylib").exists());
    assert_eq!(
        fs::read(unix.join("ntdll.so")).unwrap(),
        crate::ntdll::testing::shipped()
    );
}

#[test]
fn filling_in_cpu_features_is_blocked_when_wines_folder_cannot_be_written() {
    use std::os::unix::fs::PermissionsExt;
    let job = Job::new();
    let bundled = crate::library::testing::put_in(&job.app, job.dir.path(), Arch::Intel);
    let unix = job
        .app
        .join("Contents/SharedSupport/CrossOver/lib/wine/x86_64-unix");
    fs::set_permissions(&unix, fs::Permissions::from_mode(0o555)).unwrap();
    let result = job
        .engine(vec![])
        .with_library(Arch::Intel, bundled)
        .set_cpu_features(&job.app, true, &Heard::default());
    fs::set_permissions(&unix, fs::Permissions::from_mode(0o755)).unwrap();
    let Err(Error::Blocked { reasons }) = result else {
        panic!("{result:?}");
    };
    assert_eq!(reasons, vec![Blocker::NotWritable { path: unix }]);
}

#[test]
fn filling_in_cpu_features_is_for_crossover_only() {
    let job = Job::new();
    let mut paths = job.engine(vec![]).paths().clone();
    paths.application_support = job.dir.path().join("support");
    let yaagl = paths.application_support.join("Yaagl OS");
    fs::create_dir_all(yaagl.join("wine")).unwrap();
    let engine = Engine::new(paths);
    let runner = engine
        .runners()
        .into_iter()
        .find(|r| r.kind == crate::RunnerKind::Yaagl)
        .unwrap();
    assert_eq!(runner.cpu_features, None);
    let error = engine
        .set_cpu_features(&runner.path, true, &Heard::default())
        .unwrap_err();
    assert!(
        matches!(&error, Error::NotRunner { why, .. } if why.contains("CrossOver only")),
        "{error:?}"
    );
}

/// A Mac whose Metal holds no limit Cuvee knows.
struct NoLimit;

impl Probe for NoLimit {
    fn limit(&self, _: Arch) -> Limit {
        Limit::NotFound("no limit".into())
    }
    fn free_bytes(&self) -> Option<u64> {
        Some(7)
    }
}

/// Sets Metal's folder of a made-up launcher app aside in `caches` as the
/// launcher block does, with no library to put it back; returns the folder.
fn set_aside(caches: &Path) -> PathBuf {
    let place = caches
        .join("com.codeweavers.CrossOverHelper.0a1b2c")
        .join(cuvee_cpu::held_cache::FOLDER);
    let kept = place.with_file_name(cuvee_cpu::held_cache::KEPT);
    fs::create_dir_all(&kept).unwrap();
    fs::write(kept.join("functions.data"), "shaders").unwrap();
    fs::write(&place, "").unwrap();
    place
}

#[test]
fn turning_either_switch_that_sets_metal_s_folder_aside_off_puts_it_back() {
    use crate::ShaderCacheSize;
    let job = Job::new();
    crate::launcher_env::testing::put_launcher(&job.app);
    let engine = Arch::ALL
        .into_iter()
        .fold(job.engine_with_caches(), |e, arch| {
            let bundled = crate::library::testing::put_in(&job.app, job.dir.path(), arch);
            e.with_library(arch, bundled)
        })
        .with_checker(Box::new(AcceptScript));
    let heard = Heard::default();
    let place = set_aside(&job.caches());
    let put_back = |place: &Path| fs::read(place.join("functions.data")).ok();
    // Turning either on leaves it to the library.
    engine.set_launcher_env(&job.app, true, &heard).unwrap();
    engine
        .set_shader_cache(&job.app, Some(ShaderCacheSize::Gb10), &heard)
        .unwrap();
    assert_eq!(put_back(&place), None);
    engine.set_shader_cache(&job.app, None, &heard).unwrap();
    assert_eq!(put_back(&place), Some(b"shaders".to_vec()));
    fs::remove_dir_all(&place).unwrap();
    let place = set_aside(&job.caches());
    engine.set_launcher_env(&job.app, false, &heard).unwrap();
    assert_eq!(put_back(&place), Some(b"shaders".to_vec()));
    assert!(!place.with_file_name(cuvee_cpu::held_cache::KEPT).exists());
}

#[test]
fn keeping_more_shaders_covers_both_kinds_and_turning_it_off_takes_all_out() {
    use crate::{ShaderCacheSize, Summary};
    let job = Job::new();
    let engine = Arch::ALL.into_iter().fold(job.engine(vec![]), |e, arch| {
        let bundled = crate::library::testing::put_in(&job.app, job.dir.path(), arch);
        e.with_library(arch, bundled)
    });
    let engine = engine.with_shader_probe(Box::new(Declared {
        free_bytes: 9,
        ..Default::default()
    }));
    let wine = job.app.join("Contents/SharedSupport/CrossOver/lib/wine");
    let state = || {
        let view = engine.inspect_runner(&job.app).unwrap().shader_cache;
        view.unwrap()
    };
    assert_eq!(state().report.summary, Summary::Original);
    assert_eq!(state().free_bytes, Some(9));
    let heard = Heard::default();
    let report = engine
        .set_shader_cache(&job.app, Some(ShaderCacheSize::Gb20), &heard)
        .unwrap();
    assert_eq!(report.runner.outcome, TargetOutcome::Done, "{report:#?}");
    assert_eq!(report.runner.wine.files.len(), 6);
    assert!(report.bottles.is_empty());
    assert_eq!(
        *heard.finished.borrow(),
        [(job.app.clone(), TargetOutcome::Done)]
    );
    let steps = heard.steps.borrow().clone();
    assert_eq!(steps, ["Keeping more compiled shaders"]);
    assert!(wine.join("x86_64-unix/cuvee.dylib").exists());
    assert!(wine.join("aarch64-unix/cv").exists());
    assert_eq!(state().size, Some(ShaderCacheSize::Gb20));
    let heard = Heard::default();
    let report = engine.set_shader_cache(&job.app, None, &heard).unwrap();
    assert_eq!(report.runner.outcome, TargetOutcome::Done, "{report:#?}");
    let steps = heard.steps.borrow().clone();
    assert_eq!(steps, ["Leaving the shader limit as macOS has it"]);
    assert_eq!(state().report.summary, Summary::Original);
    for (arch, dir) in Arch::ALL.into_iter().zip(["x86_64-unix", "aarch64-unix"]) {
        assert_eq!(
            fs::read(wine.join(dir).join("ntdll.so")).unwrap(),
            crate::ntdll::testing::shipped_for(arch)
        );
    }
}

#[test]
fn keeping_more_shaders_is_blocked_while_crossover_runs_or_arms_folder_is_locked() {
    use crate::ShaderCacheSize;
    use std::os::unix::fs::PermissionsExt;
    let job = Job::new();
    let libraries =
        Arch::ALL.map(|arch| crate::library::testing::put_in(&job.app, job.dir.path(), arch));
    let with = |engine: Engine| {
        Arch::ALL
            .into_iter()
            .zip(libraries.clone())
            .fold(engine, |e, (arch, library)| e.with_library(arch, library))
    };
    let size = Some(ShaderCacheSize::Gb5);
    let running = with(job.engine(vec![job.app.join("Contents/MacOS/CrossOver")]));
    assert!(matches!(
        running.set_shader_cache(&job.app, size, &Heard::default()),
        Err(Error::Blocked { reasons }) if reasons == [Blocker::Running { app: job.app.clone() }]
    ));
    let arm = job
        .app
        .join("Contents/SharedSupport/CrossOver/lib/wine/aarch64-unix");
    fs::set_permissions(&arm, fs::Permissions::from_mode(0o555)).unwrap();
    let locked = with(job.engine(vec![])).set_shader_cache(&job.app, size, &Heard::default());
    fs::set_permissions(&arm, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(
        locked,
        Err(Error::Blocked { reasons }) if reasons == [Blocker::NotWritable { path: arm.clone() }]
    ));
    assert!(!arm.join("cv").exists());
}

#[test]
fn keeping_more_shaders_where_no_limit_is_found_is_refused_with_the_reason() {
    let job = Job::new();
    let bundled = crate::library::testing::put_in(&job.app, job.dir.path(), Arch::Intel);
    let engine = job
        .engine(vec![])
        .with_library(Arch::Intel, bundled)
        .with_shader_probe(Box::new(NoLimit));
    let size = Some(crate::ShaderCacheSize::Gb5);
    let report = engine
        .set_shader_cache(&job.app, size, &Heard::default())
        .unwrap();
    assert!(
        matches!(&report.runner.outcome, TargetOutcome::Refused { reason } if reason.contains("no limit")),
        "{report:#?}"
    );
}

/// An engine that holds every library of the app's, and the CrossOver
/// `job` has, given Wine for both kinds of bottle and a D3DMetal that takes
/// the fix.
fn with_ray_tracing_parts(job: &Job, processes: Vec<PathBuf>) -> Engine {
    let engine = Arch::ALL
        .into_iter()
        .fold(job.engine(processes), |e, arch| {
            let bundled = crate::library::testing::put_in(&job.app, job.dir.path(), arch);
            e.with_library(arch, bundled)
        });
    let library = job.dir.path().join(crate::engine::SAMPLE_D3DMETAL_LIBRARY);
    fs::write(&library, crate::library::testing::d3dmetal()).unwrap();
    crate::testing::arm_wine(&job.app, true);
    let lib = job.app.join("Contents/SharedSupport/CrossOver/lib");
    crate::ray_tracing::d3dmetal::testing::opening(&lib.join("apple_gptk"));
    engine.with_d3dmetal_library(library)
}

#[test]
fn fixing_ray_tracing_crashes_covers_both_kinds_and_turning_it_off_takes_all_out() {
    use crate::{RayTracingCover, Summary};
    let job = Job::new();
    let engine = with_ray_tracing_parts(&job, vec![]);
    let wine = job.app.join("Contents/SharedSupport/CrossOver/lib/wine");
    let state = || {
        let view = engine.inspect_runner(&job.app).unwrap().ray_tracing;
        view.unwrap()
    };
    assert_eq!(state().report.summary, Summary::Original);
    assert_eq!(
        (state().intel, state().arm),
        (RayTracingCover::Covered, RayTracingCover::Covered)
    );
    let files = [
        "x86_64-unix/cuvee-d3dmetal.dylib",
        "aarch64-unix/cuvee-d3dmetal.dylib",
    ];
    for (on, step, summary) in [
        (true, "Fixing ray tracing crashes", Summary::Patched),
        (
            false,
            "Leaving ray tracing as D3DMetal has it",
            Summary::Original,
        ),
    ] {
        let heard = Heard::default();
        let report = engine.set_ray_tracing(&job.app, on, &heard).unwrap();
        assert_eq!(report.runner.outcome, TargetOutcome::Done, "{report:#?}");
        assert_eq!(report.runner.wine.files.len(), 8);
        assert!(report.bottles.is_empty());
        assert_eq!(
            *heard.finished.borrow(),
            [(job.app.clone(), TargetOutcome::Done)]
        );
        assert_eq!(*heard.steps.borrow(), [step]);
        assert_eq!(files.map(|f| wine.join(f).exists()), [on, on]);
        assert_eq!(state().report.summary, summary);
    }
}

#[test]
fn fixing_ray_tracing_crashes_is_blocked_while_crossover_runs_or_a_folder_is_locked() {
    use std::os::unix::fs::PermissionsExt;
    let job = Job::new();
    let running = vec![job.app.join("Contents/MacOS/CrossOver")];
    assert!(matches!(
        with_ray_tracing_parts(&job, running).set_ray_tracing(&job.app, true, &Heard::default()),
        Err(Error::Blocked { reasons }) if reasons == [Blocker::Running { app: job.app.clone() }]
    ));
    let engine = with_ray_tracing_parts(&job, vec![]);
    let arm = job
        .app
        .join("Contents/SharedSupport/CrossOver/lib/wine/aarch64-unix");
    fs::set_permissions(&arm, fs::Permissions::from_mode(0o555)).unwrap();
    let locked = engine.set_ray_tracing(&job.app, true, &Heard::default());
    fs::set_permissions(&arm, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(
        locked,
        Err(Error::Blocked { reasons }) if reasons == [Blocker::NotWritable { path: arm.clone() }]
    ));
}

#[test]
fn fixing_ray_tracing_crashes_is_for_crossover_only() {
    let job = Job::new();
    let mut paths = job.engine(vec![]).paths().clone();
    paths.application_support = job.dir.path().join("support");
    let yaagl = paths.application_support.join("Yaagl OS");
    fs::create_dir_all(yaagl.join("wine")).unwrap();
    let error = Engine::new(paths)
        .set_ray_tracing(&yaagl, true, &Heard::default())
        .unwrap_err();
    assert!(
        matches!(&error, Error::NotRunner { why, .. } if why.contains("CrossOver only")),
        "{error:?}"
    );
}

#[test]
fn keeping_more_shaders_is_for_crossover_only() {
    let job = Job::new();
    let mut paths = job.engine(vec![]).paths().clone();
    paths.application_support = job.dir.path().join("support");
    let yaagl = paths.application_support.join("Yaagl OS");
    fs::create_dir_all(yaagl.join("wine")).unwrap();
    let engine = Engine::new(paths);
    let runners = engine.runners();
    let runner = runners
        .iter()
        .find(|r| r.kind == crate::RunnerKind::Yaagl)
        .unwrap();
    assert_eq!(runner.shader_cache, None);
    let error = engine
        .set_shader_cache(&runner.path, None, &Heard::default())
        .unwrap_err();
    assert!(
        matches!(&error, Error::NotRunner { why, .. } if why.contains("CrossOver only")),
        "{error:?}"
    );
}

/// Each build of winegstreamer.dll CrossOver 27 ships in `app`: x86_64,
/// i386 and arm64.
fn video_decoders(app: &Path) -> [Vec<u8>; 3] {
    ["x86_64", "i386", "aarch64"].map(|arch| {
        let dir = format!("Contents/SharedSupport/CrossOver/lib/wine/{arch}-windows");
        fs::read(app.join(dir).join("winegstreamer.dll")).unwrap()
    })
}

/// A CrossOver whose videos the switch can fix in full: its decoder DLLs,
/// a launcher with GStreamer's lines, and the app's copy of the plugin.
struct Videos {
    job: Job,
    bundled: PathBuf,
}

impl Videos {
    fn new() -> Videos {
        let job = Job::new();
        // An arm64 build Cuvee does not know, left as shipped beside the
        // two it changes.
        let unknown = crate::video_decoder::testing::unknown(crate::pe::testing::ARM64);
        crate::video_decoder::testing::put_in(&job.app, false);
        crate::video_decoder::testing::put(&job.app, "aarch64-windows", &unknown);
        crate::gst_plugin::testing::put_launcher(&job.app);
        let bundled = job
            .dir
            .path()
            .join("Cuvee.app/Contents/Frameworks/libgstlibav.dylib");
        fs::create_dir_all(bundled.parent().unwrap()).unwrap();
        fs::write(&bundled, crate::gst_plugin::testing::current()).unwrap();
        Videos { job, bundled }
    }

    fn engine(&self) -> Engine {
        self.job
            .engine(vec![])
            .with_checker(Box::new(AcceptScript))
            .with_gst_plugin(self.bundled.clone())
    }

    fn plugin(&self) -> PathBuf {
        self.job
            .dir
            .path()
            .join("home/Library/Application Support/Cuvee/GStreamer/libgstlibav.dylib")
    }

    /// Another CrossOver at `app`, with the plugin's line when `holds`.
    fn other(&self, app: &Path, holds: bool) {
        crossover_bundle(app, false);
        crate::gst_plugin::testing::put_launcher(app);
        if holds {
            let launcher = launcher_of(app);
            let text = fs::read_to_string(&launcher).unwrap().replace(
                crate::gst_plugin::ANCHOR,
                &format!(
                    "{}\n{}",
                    crate::gst_plugin::ANCHOR,
                    crate::gst_plugin::LAUNCHER_EDIT.lines[0]
                ),
            );
            fs::write(launcher, text).unwrap();
        }
    }

    /// Turns the switch on and then off; the plugin row's note when off.
    fn on_and_off(&self, engine: &Engine) -> Option<String> {
        let on = engine
            .set_video_decoder(&self.job.app, true, &Heard::default())
            .unwrap();
        assert_eq!(on.runner.outcome, TargetOutcome::Done, "{on:#?}");
        assert!(self.plugin().exists());
        let off = engine
            .set_video_decoder(&self.job.app, false, &Heard::default())
            .unwrap();
        assert_eq!(off.runner.outcome, TargetOutcome::Done, "{off:#?}");
        assert_eq!(
            fs::read_to_string(launcher_of(&self.job.app)).unwrap(),
            crate::gst_plugin::testing::launcher()
        );
        off.runner
            .wine
            .files
            .iter()
            .find(|f| f.path == self.plugin())
            .unwrap()
            .note
            .clone()
    }
}

fn launcher_of(app: &Path) -> PathBuf {
    app.join("Contents/SharedSupport/CrossOver/bin/wine")
}

#[test]
fn fixing_videos_changes_the_decoder_adds_the_plugin_and_turning_it_off_puts_all_back() {
    let videos = Videos::new();
    let job = &videos.job;
    let shipped = video_decoders(&job.app);
    let engine = videos.engine();
    let state = || {
        engine
            .inspect_runner(&job.app)
            .unwrap()
            .video_decoder
            .unwrap()
            .summary
    };
    assert_eq!(state(), crate::Summary::Original);
    let heard = Heard::default();
    let report = engine.set_video_decoder(&job.app, true, &heard).unwrap();
    assert_eq!(report.runner.outcome, TargetOutcome::Done, "{report:#?}");
    assert!(report.bottles.is_empty());
    assert_eq!(*heard.steps.borrow(), ["Fixing in-game videos"]);
    assert_eq!(
        *heard.logs.borrow(),
        [
            "winegstreamer.dll (x86_64): patched",
            "winegstreamer.dll (i386): patched",
            "winegstreamer.dll (arm64): unchanged. Not supported yet, left as shipped.",
            "WMV and WMA decoder: patched",
            "bin/wine (WMV and WMA decoder): patched",
        ]
    );
    assert_eq!(
        *heard.finished.borrow(),
        [(job.app.clone(), TargetOutcome::Done)]
    );
    assert_eq!(state(), crate::Summary::Patched);
    assert_eq!(
        fs::read(videos.plugin()).unwrap(),
        crate::gst_plugin::testing::current()
    );
    let heard = Heard::default();
    let report = engine.set_video_decoder(&job.app, false, &heard).unwrap();
    assert_eq!(report.runner.outcome, TargetOutcome::Done, "{report:#?}");
    assert_eq!(
        *heard.steps.borrow(),
        ["Putting CrossOver's video decoder back"]
    );
    assert_eq!(video_decoders(&job.app), shipped);
    assert_eq!(
        fs::read_to_string(launcher_of(&job.app)).unwrap(),
        crate::gst_plugin::testing::launcher()
    );
    assert!(!videos.plugin().exists());
    assert!(!videos.plugin().parent().unwrap().exists());
    assert_eq!(state(), crate::Summary::Original);
}

#[test]
fn turning_videos_off_keeps_the_plugin_another_crossover_found_there_uses() {
    let videos = Videos::new();
    videos.other(&videos.job.dir.path().join("CrossOver Preview.app"), true);
    let note = videos.on_and_off(&videos.engine());
    assert!(videos.plugin().exists());
    assert_eq!(
        note.as_deref(),
        Some("Another CrossOver still uses it, so it stays.")
    );
}

#[test]
fn turning_videos_off_keeps_the_plugin_a_crossover_picked_by_hand_uses() {
    let videos = Videos::new();
    let elsewhere = videos.job.dir.path().join("Elsewhere/CrossOver 26.app");
    videos.other(&elsewhere, true);
    let engine = videos.engine();
    engine.inspect_runner(&elsewhere).unwrap();
    videos.on_and_off(&engine);
    assert!(videos.plugin().exists());
}

#[test]
fn turning_videos_off_removes_the_plugin_when_the_other_crossovers_lack_the_line_or_are_gone() {
    let videos = Videos::new();
    videos.other(&videos.job.dir.path().join("CrossOver Preview.app"), false);
    let gone = videos.job.dir.path().join("Elsewhere/CrossOver 26.app");
    videos.other(&gone, true);
    let engine = videos.engine();
    engine.inspect_runner(&gone).unwrap();
    fs::remove_dir_all(&gone).unwrap();
    assert_eq!(videos.on_and_off(&engine), None);
    assert!(!videos.plugin().exists());
}

#[test]
fn turning_videos_off_keeps_the_plugin_when_another_crossover_cannot_be_read() {
    use std::os::unix::fs::PermissionsExt;
    let videos = Videos::new();
    let other = videos.job.dir.path().join("CrossOver Preview.app");
    videos.other(&other, false);
    let launcher = launcher_of(&other);
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o000)).unwrap();
    let note = videos.on_and_off(&videos.engine());
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(videos.plugin().exists());
    let note = note.unwrap();
    assert!(
        note.starts_with("Kept, as ") && note.contains("could not be read"),
        "{note}"
    );
}

#[test]
fn turning_videos_off_keeps_the_plugin_when_another_crossover_is_no_longer_crossover() {
    let videos = Videos::new();
    let other = videos.job.dir.path().join("CrossOver Preview.app");
    videos.other(&other, true);
    fs::remove_file(other.join("Contents/Info.plist")).unwrap();
    let note = videos.on_and_off(&videos.engine()).unwrap();
    assert!(videos.plugin().exists());
    assert!(note.contains("Info.plist"), "{note}");
}

#[test]
fn fixing_videos_is_blocked_while_crossover_runs() {
    let job = Job::new();
    crate::video_decoder::testing::put_in(&job.app, true);
    let shipped = video_decoders(&job.app);
    let engine = job.engine(vec![job.app.join("Contents/MacOS/CrossOver")]);
    let heard = Heard::default();
    let Err(Error::Blocked { reasons }) = engine.set_video_decoder(&job.app, true, &heard) else {
        panic!("winegstreamer.dll was changed while CrossOver runs");
    };
    assert_eq!(
        reasons,
        vec![Blocker::Running {
            app: job.app.clone()
        }]
    );
    assert!(heard.steps.borrow().is_empty());
    assert_eq!(video_decoders(&job.app), shipped);
}

#[test]
fn fixing_videos_is_blocked_when_a_decoder_s_folder_cannot_be_written() {
    use std::os::unix::fs::PermissionsExt;
    let job = Job::new();
    crate::video_decoder::testing::put_in(&job.app, true);
    let shipped = video_decoders(&job.app);
    let i386 = job
        .app
        .join("Contents/SharedSupport/CrossOver/lib/wine/i386-windows");
    fs::set_permissions(&i386, fs::Permissions::from_mode(0o555)).unwrap();
    let result = job
        .engine(vec![])
        .set_video_decoder(&job.app, true, &Heard::default());
    fs::set_permissions(&i386, fs::Permissions::from_mode(0o755)).unwrap();
    let Err(Error::Blocked { reasons }) = result else {
        panic!("{result:?}");
    };
    assert_eq!(reasons, vec![Blocker::NotWritable { path: i386 }]);
    assert_eq!(video_decoders(&job.app), shipped);
}

#[test]
fn fixing_videos_is_for_crossover_only() {
    let job = Job::new();
    let mut paths = job.engine(vec![]).paths().clone();
    paths.application_support = job.dir.path().join("support");
    let yaagl = paths.application_support.join("Yaagl OS");
    fs::create_dir_all(yaagl.join("wine")).unwrap();
    let engine = Engine::new(paths);
    let runner = engine
        .runners()
        .into_iter()
        .find(|r| r.kind == crate::RunnerKind::Yaagl)
        .unwrap();
    assert_eq!(runner.video_decoder, None);
    let error = engine
        .set_video_decoder(&runner.path, true, &Heard::default())
        .unwrap_err();
    assert!(
        matches!(&error, Error::NotRunner { why, .. } if why.contains("CrossOver only")),
        "{error:?}"
    );
}

/// The line multi frame generation writes into `bin/wine`.
const FRAME_GENERATION_LINE: &str = crate::frame_generation::LAUNCHER_EDIT.lines[0];

/// An engine over `job` with a launcher and the ray tracing parts, on a
/// macOS that keeps DLSS on whatever Mac runs the tests.
fn frame_generation_engine(job: &Job) -> Engine {
    crate::launcher_env::testing::put_launcher(&job.app);
    with_ray_tracing_parts(job, vec![])
        .with_checker(Box::new(AcceptScript))
        .with_macos_major(Some(METALFX_MACOS))
}

fn launcher_text(job: &Job) -> String {
    fs::read_to_string(job.app.join("Contents/SharedSupport/CrossOver/bin/wine")).unwrap()
}

/// Turned on in the same run as the ray tracing switch, after it, the line
/// goes in; turned off, it comes out, and no bottle's settings change.
#[test]
fn multi_frame_generation_turns_on_after_ray_tracing_and_off_again() {
    let job = Job::new();
    let engine = frame_generation_engine(&job);
    let view = || {
        engine
            .inspect_runner(&job.app)
            .unwrap()
            .frame_generation
            .unwrap()
    };
    assert!(view().waits_on_ray_tracing());
    engine
        .set_ray_tracing(&job.app, true, &Heard::default())
        .unwrap();
    assert_eq!((view().intel, view().arm), (None, None));
    for (on, step, summary) in [
        (
            true,
            "Turning on multi frame generation",
            crate::Summary::Patched,
        ),
        (
            false,
            "Turning off multi frame generation",
            crate::Summary::Original,
        ),
    ] {
        let heard = Heard::default();
        let report = engine.set_frame_generation(&job.app, on, &heard).unwrap();
        assert_eq!(report.runner.outcome, TargetOutcome::Done, "{report:#?}");
        assert!(report.bottles.is_empty());
        assert_eq!(*heard.steps.borrow(), [step]);
        assert_eq!(
            *heard.finished.borrow(),
            [(job.app.clone(), TargetOutcome::Done)]
        );
        assert_eq!(launcher_text(&job).contains(FRAME_GENERATION_LINE), on);
        assert_eq!(view().report.summary, summary);
        let reach = engine.inspect_runner(&job.app).unwrap().reach.unwrap();
        assert_eq!(
            (reach.frame_generation.intel, reach.frame_generation.arm),
            (true, true)
        );
        assert_eq!(job.confs(), [CONF, CONF], "a bottle's settings changed");
    }
    assert_eq!(launcher_text(&job), crate::launcher_env::testing::LAUNCHER);
}

const UNPACED_LINE: &str = crate::frame_generation::PACING_EDIT.lines[0];

/// Under multi frame generation, frames stop being paced and are paced
/// again; turning frame generation off takes both lines out, and no
/// bottle's settings change.
#[test]
fn frames_stop_being_paced_under_frame_generation_and_both_lines_go_with_it() {
    let job = Job::new();
    let engine = frame_generation_engine(&job);
    engine
        .set_ray_tracing(&job.app, true, &Heard::default())
        .unwrap();
    let unpaced = || {
        let view = engine.inspect_runner(&job.app).unwrap();
        view.frame_generation.unwrap().unpaced.summary
    };
    engine
        .set_frame_generation(&job.app, true, &Heard::default())
        .unwrap();
    for (paced, step, summary) in [
        (false, "Showing frames as made", crate::Summary::Patched),
        (
            true,
            "Pacing frames to the display",
            crate::Summary::Original,
        ),
        (false, "Showing frames as made", crate::Summary::Patched),
    ] {
        let heard = Heard::default();
        let report = engine.set_frame_pacing(&job.app, paced, &heard).unwrap();
        assert_eq!(report.runner.outcome, TargetOutcome::Done, "{report:#?}");
        assert_eq!(*heard.steps.borrow(), [step]);
        assert_eq!(launcher_text(&job).contains(UNPACED_LINE), !paced);
        assert_eq!(unpaced(), summary);
        assert_eq!(job.confs(), [CONF, CONF], "a bottle's settings changed");
    }
    let off = engine
        .set_frame_generation(&job.app, false, &Heard::default())
        .unwrap();
    assert_eq!(off.runner.outcome, TargetOutcome::Done, "{off:#?}");
    assert_eq!(launcher_text(&job), crate::launcher_env::testing::LAUNCHER);
}

#[test]
fn frames_cannot_stop_being_paced_while_frame_generation_is_off() {
    let job = Job::new();
    let engine = frame_generation_engine(&job);
    let report = engine
        .set_frame_pacing(&job.app, false, &Heard::default())
        .unwrap();
    assert!(
        matches!(&report.runner.outcome, TargetOutcome::Refused { reason }
            if reason.contains(crate::frame_generation::PACING_NEEDS_FRAME_GENERATION)),
        "{report:#?}"
    );
    assert_eq!(launcher_text(&job), crate::launcher_env::testing::LAUNCHER);
}

#[test]
fn frame_pacing_is_blocked_while_crossover_or_its_wine_runs() {
    let job = Job::new();
    crate::launcher_env::testing::put_launcher(&job.app);
    let running = vec![job.app.join("Contents/MacOS/CrossOver")];
    assert!(matches!(
        job.engine(running).set_frame_pacing(&job.app, false, &Heard::default()),
        Err(Error::Blocked { reasons }) if reasons == [Blocker::Running { app: job.app.clone() }]
    ));
    assert_eq!(launcher_text(&job), crate::launcher_env::testing::LAUNCHER);
}

/// `job`'s ray tracing files and `engine`'s line put in with an earlier
/// Cuvee's library, the line only where `line`.
fn with_earlier_frame_library(job: &Job, engine: &Engine, line: bool) {
    engine
        .set_ray_tracing(&job.app, true, &Heard::default())
        .unwrap();
    if line {
        engine
            .set_frame_generation(&job.app, true, &Heard::default())
            .unwrap();
    }
    let library = job.dir.path().join(crate::engine::SAMPLE_D3DMETAL_LIBRARY);
    fs::write(&library, crate::library::testing::earlier_d3dmetal()).unwrap();
    engine
        .set_ray_tracing(&job.app, true, &Heard::default())
        .unwrap();
    fs::write(&library, crate::library::testing::d3dmetal()).unwrap();
}

/// Turning it on over an earlier Cuvee's library puts this one's in first,
/// with the line there already or not, and both switches then read as on.
#[test]
fn multi_frame_generation_updates_an_earlier_library_as_it_turns_on() {
    use crate::Summary;
    for (line, before) in [
        (true, Summary::PatchedEarlierIdentity),
        (false, Summary::Original),
    ] {
        let job = Job::new();
        let engine = frame_generation_engine(&job);
        with_earlier_frame_library(&job, &engine, line);
        let summaries = || {
            let runner = engine.inspect_runner(&job.app).unwrap();
            (
                runner.frame_generation.unwrap().report.summary,
                runner.ray_tracing.unwrap().report.summary,
            )
        };
        assert_eq!(summaries(), (before, Summary::PatchedEarlierIdentity));
        let heard = Heard::default();
        let report = engine.set_frame_generation(&job.app, true, &heard).unwrap();
        assert_eq!(report.runner.outcome, TargetOutcome::Done, "{report:#?}");
        assert_eq!(
            *heard.steps.borrow(),
            [
                "Updating the library that makes the frames",
                "Turning on multi frame generation"
            ]
        );
        assert_eq!(summaries(), (Summary::Patched, Summary::Patched));
        assert!(launcher_text(&job).contains(FRAME_GENERATION_LINE));
    }
}

/// The library is written only by turning it on, so only that needs it to
/// be writable; turning it off leaves the library an earlier Cuvee's.
#[test]
fn an_earlier_library_that_cannot_be_written_blocks_turning_on_and_not_off() {
    use std::os::unix::fs::PermissionsExt;
    let job = Job::new();
    let engine = frame_generation_engine(&job);
    with_earlier_frame_library(&job, &engine, true);
    let library = job
        .app
        .join("Contents/SharedSupport/CrossOver/lib/wine/x86_64-unix/cuvee-d3dmetal.dylib");
    fs::set_permissions(&library, fs::Permissions::from_mode(0o444)).unwrap();
    let locked = engine.set_frame_generation(&job.app, true, &Heard::default());
    assert!(
        matches!(&locked, Err(Error::Blocked { reasons })
            if reasons == &[Blocker::NotWritable { path: library.clone() }]),
        "{locked:?}"
    );
    let before = fs::read(&library).unwrap();
    let heard = Heard::default();
    let off = engine
        .set_frame_generation(&job.app, false, &heard)
        .unwrap();
    assert_eq!(off.runner.outcome, TargetOutcome::Done, "{off:#?}");
    assert_eq!(
        *heard.steps.borrow(),
        ["Turning off multi frame generation"]
    );
    assert_eq!(launcher_text(&job), crate::launcher_env::testing::LAUNCHER);
    assert_eq!(fs::read(&library).unwrap(), before);
}

#[test]
fn multi_frame_generation_is_refused_while_ray_tracing_is_off() {
    let job = Job::new();
    let engine = frame_generation_engine(&job);
    let report = engine
        .set_frame_generation(&job.app, true, &Heard::default())
        .unwrap();
    assert!(
        matches!(&report.runner.outcome, TargetOutcome::Refused { reason }
            if reason.contains(crate::frame_generation::RAY_TRACING_OFF)),
        "{report:#?}"
    );
    assert_eq!(launcher_text(&job), crate::launcher_env::testing::LAUNCHER);
}

#[test]
fn multi_frame_generation_is_refused_where_macos_keeps_dlss_off() {
    let job = Job::new();
    let engine = frame_generation_engine(&job).with_macos_major(Some(METALFX_MACOS - 1));
    engine
        .set_ray_tracing(&job.app, true, &Heard::default())
        .unwrap();
    let view = engine
        .inspect_runner(&job.app)
        .unwrap()
        .frame_generation
        .unwrap();
    let why = Some(DLSS_NEEDS_MACOS.to_owned());
    assert_eq!((view.intel, view.arm), (why.clone(), why));
    let report = engine
        .set_frame_generation(&job.app, true, &Heard::default())
        .unwrap();
    assert!(
        matches!(&report.runner.outcome, TargetOutcome::Refused { reason } if reason.contains(DLSS_NEEDS_MACOS)),
        "{report:#?}"
    );
    assert_eq!(launcher_text(&job), crate::launcher_env::testing::LAUNCHER);
}

#[test]
fn multi_frame_generation_is_blocked_while_crossover_or_its_wine_runs() {
    use crate::crossover::testing::{WineRunning, winedevice};
    let job = Job::new();
    crate::launcher_env::testing::put_launcher(&job.app);
    let running = vec![job.app.join("Contents/MacOS/CrossOver")];
    assert!(matches!(
        job.engine(running).set_frame_generation(&job.app, true, &Heard::default()),
        Err(Error::Blocked { reasons }) if reasons == [Blocker::Running { app: job.app.clone() }]
    ));
    let wine = job.app.join("Contents/SharedSupport/CrossOver/lib/wine");
    let engine = job.engine_with(Box::new(WineRunning(Ok(vec![winedevice(2535, &[&wine])]))));
    let blocked = engine.set_frame_generation(&job.app, false, &Heard::default());
    assert!(
        matches!(&blocked, Err(Error::Blocked { reasons }) if !reasons.is_empty()),
        "{blocked:?}"
    );
    assert_eq!(launcher_text(&job), crate::launcher_env::testing::LAUNCHER);
}

#[test]
fn multi_frame_generation_is_blocked_while_the_launcher_cannot_be_written() {
    use std::os::unix::fs::PermissionsExt;
    let job = Job::new();
    let engine = frame_generation_engine(&job);
    let launcher = job.app.join("Contents/SharedSupport/CrossOver/bin/wine");
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o444)).unwrap();
    let locked = engine.set_frame_generation(&job.app, true, &Heard::default());
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        matches!(&locked, Err(Error::Blocked { reasons })
            if reasons == &[Blocker::NotWritable { path: launcher.clone() }]),
        "{locked:?}"
    );
}

#[test]
fn multi_frame_generation_is_for_crossover_only() {
    let job = Job::new();
    let mut paths = job.engine(vec![]).paths().clone();
    paths.application_support = job.dir.path().join("support");
    let yaagl = paths.application_support.join("Yaagl OS");
    fs::create_dir_all(yaagl.join("wine")).unwrap();
    let engine = Engine::new(paths);
    let runner = engine
        .runners()
        .into_iter()
        .find(|r| r.kind == crate::RunnerKind::Yaagl)
        .unwrap();
    assert_eq!(runner.frame_generation, None);
    let error = engine
        .set_frame_generation(&runner.path, true, &Heard::default())
        .unwrap_err();
    assert!(
        matches!(&error, Error::NotRunner { why, .. } if why.contains("CrossOver only")),
        "{error:?}"
    );
}

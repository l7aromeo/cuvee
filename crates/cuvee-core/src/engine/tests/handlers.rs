//! Crash handlers a closed game left running, as the engine lists them for
//! a runner and Force Quits them, on made-up bundles and processes. No
//! process of the Mac is listed or signalled.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use super::*;
use crate::crossover::OpenFiles;

/// The game whose handler is left.
const GAME: &str = "Game.exe";
const CRASHPAD: &str = "crashpad_handler.exe";

type Listing = std::result::Result<Vec<WineProcess>, String>;

/// Made-up processes: macOS programs `executables`, Windows ones from
/// `listings` in turn (the last again once they run out), and as open
/// files those of the Windows processes last listed with `others`'. Each
/// pid asked to force quit is recorded.
struct Probe {
    executables: Arc<Mutex<Vec<PathBuf>>>,
    listings: Mutex<VecDeque<Listing>>,
    last: Mutex<Vec<WineProcess>>,
    others: OpenFiles,
    open_fails: bool,
    quits: Arc<Mutex<Vec<u32>>>,
    /// How often the open files of every process were listed.
    opened: Arc<AtomicUsize>,
}

impl ProcessProbe for Probe {
    fn executables(&self) -> std::result::Result<Vec<PathBuf>, String> {
        Ok(self.executables.lock().unwrap().clone())
    }

    fn wine_processes(&self) -> Listing {
        let mut listings = self.listings.lock().unwrap();
        let listing = if listings.len() > 1 {
            listings.pop_front().unwrap()
        } else {
            listings.front().unwrap().clone()
        };
        *self.last.lock().unwrap() = listing.clone().unwrap_or_default();
        listing
    }

    fn force_quit(&self, pid: u32) -> std::result::Result<(), String> {
        self.quits.lock().unwrap().push(pid);
        Ok(())
    }

    fn open_files(&self) -> std::result::Result<OpenFiles, String> {
        self.opened.fetch_add(1, Ordering::SeqCst);
        if self.open_fails {
            return Err("lsof failed".into());
        }
        let mut open = self.others.clone();
        for process in self.last.lock().unwrap().iter() {
            open.insert(process.pid, process.files.clone());
        }
        Ok(open)
    }
}

/// A CrossOver the engine finds, with a cache folder for its games.
struct World {
    _dir: tempfile::TempDir,
    app: PathBuf,
    other: PathBuf,
    caches: PathBuf,
}

impl World {
    fn new() -> World {
        let dir = tempdir();
        let app = dir.path().join("CrossOver.app");
        let other = dir.path().join("CrossOver Preview.app");
        crossover_bundle(&app, true);
        crossover_bundle(&other, true);
        let caches = dir.path().join("caches");
        World {
            _dir: dir,
            app,
            other,
            caches,
        }
    }

    /// An engine seeing `probe`'s processes, which knows the cache folder
    /// when `caches`.
    fn engine(&self, probe: Probe, caches: bool) -> Engine {
        let mut paths = Paths::under_home(&self.app.with_file_name("home"));
        paths.caches = caches.then(|| self.caches.clone());
        Engine::new(paths).with_process_probe(Box::new(probe))
    }

    fn ntdll(&self, app: &Path) -> PathBuf {
        app.join("Contents/SharedSupport/CrossOver/lib/wine/x86_64-unix/ntdll.so")
    }

    fn wineserver(&self) -> PathBuf {
        self.app
            .join("Contents/SharedSupport/CrossOver/bin/wineserver-x86")
    }

    /// A Windows process of the runner at `app` named `name`, at `path`,
    /// with `more` open besides its Wine.
    fn process(
        &self,
        app: &Path,
        pid: u32,
        name: &str,
        path: &str,
        more: &[PathBuf],
    ) -> WineProcess {
        let mut files = vec![self.ntdll(app)];
        files.extend_from_slice(more);
        WineProcess {
            pid,
            name: name.into(),
            path: path.into(),
            files,
        }
    }

    /// `game`'s D3DMetal shaders.
    fn shaders(&self, game: &str) -> PathBuf {
        self.caches
            .join("d3dm")
            .join(game)
            .join("shaders.cache/libraries.data")
    }

    fn handler(&self, pid: u32, game: &str) -> WineProcess {
        let path = format!(r"C:\Program Files\Game\{CRASHPAD}");
        self.process(&self.app, pid, CRASHPAD, &path, &[self.shaders(game)])
    }

    fn game(&self, pid: u32) -> WineProcess {
        self.process(&self.app, pid, GAME, r"C:\Program Files\Game\Game.exe", &[])
    }

    fn probe(
        &self,
        executables: Vec<PathBuf>,
        listings: Vec<Listing>,
    ) -> (Probe, Arc<Mutex<Vec<u32>>>) {
        let quits = Arc::default();
        let probe = Probe {
            executables: Arc::new(Mutex::new(executables)),
            listings: Mutex::new(listings.into()),
            last: Mutex::default(),
            others: OpenFiles::new(),
            open_fails: false,
            quits: Arc::clone(&quits),
            opened: Arc::default(),
        };
        (probe, quits)
    }
}

fn left(pid: u32, game: &str) -> LeftHandler {
    LeftHandler {
        pid,
        name: CRASHPAD.into(),
        game: game.into(),
    }
}

#[test]
fn a_runner_kept_in_use_by_a_handler_alone_lists_it() {
    let w = World::new();
    let (probe, _) = w.probe(vec![w.wineserver()], vec![Ok(vec![w.handler(10, GAME)])]);
    let read = w.engine(probe, true).running(std::slice::from_ref(&w.app));
    assert_eq!(
        read,
        vec![RunnerRunning {
            path: w.app.clone(),
            blockers: Some(vec![
                Blocker::Running { app: w.app.clone() },
                Blocker::InUse {
                    app: w.app.clone(),
                    pid: 10,
                    name: CRASHPAD.into()
                }
            ]),
            handlers: vec![left(10, GAME)],
            only_handlers: true,
        }]
    );
}

#[test]
fn a_runner_with_more_running_lists_its_handler_but_not_as_alone() {
    let w = World::new();
    let explorer = w.process(&w.app, 20, "explorer.exe", r"C:\windows\explorer.exe", &[]);
    let (probe, _) = w.probe(
        vec![w.wineserver()],
        vec![Ok(vec![w.handler(10, GAME), explorer])],
    );
    let read = w.engine(probe, true).running(std::slice::from_ref(&w.app));
    assert_eq!(read[0].handlers, [left(10, GAME)]);
    assert!(!read[0].only_handlers);
}

#[test]
fn the_runner_s_own_app_running_is_more_than_its_handler() {
    let w = World::new();
    let app = w.app.join("Contents/MacOS/CrossOver");
    let (probe, _) = w.probe(
        vec![w.wineserver(), app],
        vec![Ok(vec![w.handler(10, GAME)])],
    );
    let read = w.engine(probe, true).running(std::slice::from_ref(&w.app));
    assert_eq!(read[0].handlers, [left(10, GAME)]);
    assert!(!read[0].only_handlers);
}

#[test]
fn a_handler_is_listed_for_its_own_runner_only() {
    let w = World::new();
    let (probe, _) = w.probe(Vec::new(), vec![Ok(vec![w.handler(10, GAME)])]);
    let read = w
        .engine(probe, true)
        .running(&[w.app.clone(), w.other.clone()]);
    assert_eq!(read[0].handlers, [left(10, GAME)]);
    assert_eq!(read[1].handlers, []);
    assert!(!read[1].only_handlers);
}

#[test]
fn a_path_with_no_runner_has_no_handlers() {
    let w = World::new();
    let gone = w.app.with_file_name("Gone.app");
    let (probe, _) = w.probe(Vec::new(), vec![Ok(vec![w.handler(10, GAME)])]);
    let read = w.engine(probe, true).running(std::slice::from_ref(&gone));
    assert_eq!(
        read,
        vec![RunnerRunning {
            path: gone,
            blockers: None,
            handlers: Vec::new(),
            only_handlers: false,
        }]
    );
}

#[test]
fn a_yaagl_folder_lists_its_handlers_and_its_wineserver_alone_keeps_nothing() {
    let w = World::new();
    let yaagl = w.app.with_file_name("Yaagl OS");
    std::fs::create_dir_all(yaagl.join("wine/bin")).unwrap();
    let handler = WineProcess {
        files: vec![
            yaagl.join("wine/lib/wine/x86_64-unix/ntdll.so"),
            w.shaders(GAME),
        ],
        ..w.handler(10, GAME)
    };
    let (probe, _) = w.probe(
        vec![yaagl.join("wine/bin/wineserver")],
        vec![Ok(vec![handler])],
    );
    let read = w.engine(probe, true).running(std::slice::from_ref(&yaagl));
    assert_eq!(read[0].handlers, [left(10, GAME)]);
    assert!(read[0].only_handlers);
}

#[test]
fn a_handler_still_left_at_the_click_is_force_quit() {
    let w = World::new();
    let (probe, quits) = w.probe(Vec::new(), vec![Ok(vec![w.handler(10, GAME)]), Ok(vec![])]);
    let results = w
        .engine(probe, true)
        .force_quit_handlers(&w.app, &[left(10, GAME)]);
    assert_eq!(*quits.lock().unwrap(), [10]);
    assert_eq!(
        results,
        vec![QuitResult {
            pid: 10,
            name: Some(CRASHPAD.into()),
            outcome: QuitOutcome::Quit,
        }]
    );
    assert_eq!(
        results[0].message(),
        "crashpad_handler.exe (pid 10) has ended."
    );
}

#[test]
fn a_game_started_between_the_listing_and_the_click_keeps_its_handler_running() {
    let w = World::new();
    let (probe, quits) = w.probe(
        Vec::new(),
        vec![
            Ok(vec![w.handler(10, GAME)]),
            Ok(vec![w.handler(10, GAME), w.game(20)]),
        ],
    );
    let engine = w.engine(probe, true);
    let listed = engine.running(std::slice::from_ref(&w.app));
    assert_eq!(listed[0].handlers, [left(10, GAME)]);
    let results = engine.force_quit_handlers(&w.app, &listed[0].handlers);
    assert!(quits.lock().unwrap().is_empty());
    assert_eq!(
        results[0].outcome,
        QuitOutcome::LeftRunning {
            why: "crashpad_handler.exe (pid 10) was left running: Game.exe is running.".into()
        }
    );
}

#[test]
fn a_handler_gone_before_the_click_is_not_signalled() {
    let w = World::new();
    let (probe, quits) = w.probe(Vec::new(), vec![Ok(vec![])]);
    let results = w
        .engine(probe, true)
        .force_quit_handlers(&w.app, &[left(10, GAME)]);
    assert!(quits.lock().unwrap().is_empty());
    assert_eq!(results[0].outcome, QuitOutcome::Gone);
}

#[test]
fn a_pid_now_holding_another_game_s_cache_is_left_running() {
    let w = World::new();
    let (probe, quits) = w.probe(Vec::new(), vec![Ok(vec![w.handler(10, "Other.exe")])]);
    let results = w
        .engine(probe, true)
        .force_quit_handlers(&w.app, &[left(10, GAME)]);
    assert!(quits.lock().unwrap().is_empty());
    assert_eq!(
        results[0].message(),
        "crashpad_handler.exe (pid 10) was left running: it is no longer the crash handler of Game.exe that was listed."
    );
}

#[test]
fn a_program_holding_the_cache_at_the_click_keeps_the_handler_running() {
    let w = World::new();
    let (mut probe, quits) = w.probe(Vec::new(), vec![Ok(vec![w.handler(10, GAME)])]);
    probe.others.insert(
        30,
        vec![w.caches.join("dxmt").join(GAME).join("shaders_1.db")],
    );
    let results = w
        .engine(probe, true)
        .force_quit_handlers(&w.app, &[left(10, GAME)]);
    assert!(quits.lock().unwrap().is_empty());
    assert_eq!(
        results[0].message(),
        "crashpad_handler.exe (pid 10) was left running: another program (pid 30) has Game.exe's shader cache open."
    );
}

#[test]
fn nothing_is_signalled_when_the_open_files_cannot_be_listed_at_the_click() {
    let w = World::new();
    let (mut probe, quits) = w.probe(Vec::new(), vec![Ok(vec![w.handler(10, GAME)])]);
    probe.open_fails = true;
    let results = w
        .engine(probe, true)
        .force_quit_handlers(&w.app, &[left(10, GAME)]);
    assert!(quits.lock().unwrap().is_empty());
    assert_eq!(
        results[0].message(),
        "crashpad_handler.exe (pid 10) was left running: what has the shader cache open could not be listed (lsof failed)."
    );
}

#[test]
fn nothing_is_signalled_when_the_wine_processes_cannot_be_listed_at_the_click() {
    let w = World::new();
    let (probe, quits) = w.probe(Vec::new(), vec![Err("ps failed".into())]);
    let results = w
        .engine(probe, true)
        .force_quit_handlers(&w.app, &[left(10, GAME)]);
    assert!(quits.lock().unwrap().is_empty());
    assert_eq!(
        results[0].message(),
        "crashpad_handler.exe (pid 10) was left running: the Wine processes could not be listed (ps failed)."
    );
}

#[test]
fn nothing_is_signalled_without_the_cache_folder() {
    let w = World::new();
    let (probe, quits) = w.probe(Vec::new(), vec![Ok(vec![w.handler(10, GAME)])]);
    let results = w
        .engine(probe, false)
        .force_quit_handlers(&w.app, &[left(10, GAME)]);
    assert!(quits.lock().unwrap().is_empty());
    assert_eq!(
        results[0].message(),
        "crashpad_handler.exe (pid 10) was left running: the folder macOS keeps shaders in is not known."
    );
}

#[test]
fn nothing_is_signalled_for_a_runner_no_longer_there() {
    let w = World::new();
    let gone = w.app.with_file_name("Gone.app");
    let (probe, quits) = w.probe(Vec::new(), vec![Ok(vec![w.handler(10, GAME)])]);
    let results = w
        .engine(probe, true)
        .force_quit_handlers(&gone, &[left(10, GAME)]);
    assert!(quits.lock().unwrap().is_empty());
    assert_eq!(
        results[0].message(),
        format!(
            "crashpad_handler.exe (pid 10) was left running: no runner Cuvee knows is at {} any more.",
            gone.display()
        )
    );
}

#[test]
fn a_handler_of_another_runner_is_not_signalled_for_this_one() {
    let w = World::new();
    let (probe, quits) = w.probe(Vec::new(), vec![Ok(vec![w.handler(10, GAME)])]);
    let results = w
        .engine(probe, true)
        .force_quit_handlers(&w.other, &[left(10, GAME)]);
    assert!(quits.lock().unwrap().is_empty());
    assert!(
        matches!(&results[0].outcome, QuitOutcome::LeftRunning { why } if why.ends_with("it no longer runs on this runner's Wine.")),
        "{results:?}"
    );
}

#[test]
fn a_repeated_handler_is_force_quit_once_and_none_asks_nothing() {
    let w = World::new();
    let (probe, quits) = w.probe(Vec::new(), vec![Ok(vec![w.handler(10, GAME)]), Ok(vec![])]);
    let engine = w.engine(probe, true);
    assert_eq!(engine.force_quit_handlers(&w.app, &[]), []);
    let results = engine.force_quit_handlers(&w.app, &[left(10, GAME), left(10, GAME)]);
    assert_eq!(results.len(), 1);
    assert_eq!(*quits.lock().unwrap(), [10]);
}

#[test]
fn two_runners_with_a_handler_each_list_the_open_files_once_in_one_read() {
    let w = World::new();
    let on_other = WineProcess {
        files: vec![w.ntdll(&w.other), w.shaders("Other.exe")],
        ..w.handler(11, "Other.exe")
    };
    let (probe, _) = w.probe(Vec::new(), vec![Ok(vec![w.handler(10, GAME), on_other])]);
    let opened = Arc::clone(&probe.opened);
    let read = w
        .engine(probe, true)
        .running(&[w.app.clone(), w.other.clone()]);
    assert_eq!(read[0].handlers, [left(10, GAME)]);
    assert_eq!(read[1].handlers, [left(11, "Other.exe")]);
    assert_eq!(opened.load(Ordering::SeqCst), 1);
}

#[test]
fn a_later_read_with_the_same_processes_reuses_the_open_files() {
    let w = World::new();
    let (probe, _) = w.probe(Vec::new(), vec![Ok(vec![w.handler(10, GAME)])]);
    let opened = Arc::clone(&probe.opened);
    let engine = w.engine(probe, true);
    for _ in 0..3 {
        assert_eq!(
            engine.running(std::slice::from_ref(&w.app))[0].handlers,
            [left(10, GAME)]
        );
    }
    assert_eq!(opened.load(Ordering::SeqCst), 1);
}

#[test]
fn the_click_lists_the_open_files_again_right_after_a_read() {
    let w = World::new();
    let left_running = Ok(vec![w.handler(10, GAME)]);
    let (probe, quits) = w.probe(
        Vec::new(),
        vec![left_running.clone(), left_running, Ok(vec![])],
    );
    let opened = Arc::clone(&probe.opened);
    let engine = w.engine(probe, true);
    engine.running(std::slice::from_ref(&w.app));
    engine.force_quit_handlers(&w.app, &[left(10, GAME)]);
    assert_eq!(*quits.lock().unwrap(), [10]);
    assert_eq!(opened.load(Ordering::SeqCst), 2);
}

#[test]
fn the_runner_s_app_started_between_reads_lists_the_open_files_again() {
    let w = World::new();
    let (probe, _) = w.probe(Vec::new(), vec![Ok(vec![w.handler(10, GAME)])]);
    let (opened, programs) = (Arc::clone(&probe.opened), Arc::clone(&probe.executables));
    let engine = w.engine(probe, true);
    engine.running(std::slice::from_ref(&w.app));
    programs
        .lock()
        .unwrap()
        .push(PathBuf::from("/usr/libexec/helper"));
    engine.running(std::slice::from_ref(&w.app));
    assert_eq!(opened.load(Ordering::SeqCst), 1);
    programs
        .lock()
        .unwrap()
        .push(w.app.join("Contents/MacOS/Menu Helper"));
    engine.running(std::slice::from_ref(&w.app));
    assert_eq!(opened.load(Ordering::SeqCst), 2);
}

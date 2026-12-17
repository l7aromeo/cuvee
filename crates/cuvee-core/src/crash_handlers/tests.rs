//! The rules a crash handler left running is listed by, on made-up
//! processes. Nothing here lists or signals a process of the Mac.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::*;
use crate::crossover::OpenFiles;

/// The runner asked about.
const RUNNER: &str = "/Apps/CrossOver.app";
/// The user's cache folder.
const CACHES: &str = "/caches";
/// A game whose handler is left.
const GAME: &str = "Game.exe";

/// Made-up processes: these Windows ones, and these open files for every
/// process of the user.
struct Probe {
    wine: Result<Vec<WineProcess>, String>,
    open: Result<OpenFiles, String>,
    /// How often the open files of every process were listed.
    asked: AtomicUsize,
}

impl Probe {
    /// `wine`, with each of them holding its own files and `others` theirs.
    fn new(wine: Vec<WineProcess>, others: &[(u32, &[&str])]) -> Probe {
        let mut open: OpenFiles = wine.iter().map(|p| (p.pid, p.files.clone())).collect();
        for (pid, files) in others {
            open.insert(*pid, files.iter().map(PathBuf::from).collect());
        }
        Probe {
            wine: Ok(wine),
            open: Ok(open),
            asked: AtomicUsize::new(0),
        }
    }

    fn left(&self) -> Vec<LeftHandler> {
        left(Path::new(RUNNER), Some(Path::new(CACHES)), self)
    }
}

impl ProcessProbe for Probe {
    fn executables(&self) -> Result<Vec<PathBuf>, String> {
        Ok(Vec::new())
    }

    fn wine_processes(&self) -> Result<Vec<WineProcess>, String> {
        self.wine.clone()
    }

    fn force_quit(&self, pid: u32) -> Result<(), String> {
        Err(format!("no test of this probe quits pid {pid}"))
    }

    fn open_files(&self) -> Result<OpenFiles, String> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.open.clone()
    }
}

/// A Windows process `name` with `files` open.
fn wine(pid: u32, name: &str, files: &[String]) -> WineProcess {
    WineProcess {
        pid,
        name: name.into(),
        path: format!(r"C:\Program Files\Game\{name}"),
        files: files.iter().map(PathBuf::from).collect(),
    }
}

/// A file of the runner's Wine, which each of its processes has open.
fn ntdll() -> String {
    format!("{RUNNER}/Contents/SharedSupport/CrossOver/lib/wine/x86_64-unix/ntdll.so")
}

/// A file of D3DMetal's shader cache of `game`.
fn d3dm(game: &str) -> String {
    format!("{CACHES}/d3dm/{game}/shaders.cache/libraries.data")
}

/// A handler named `name` on the runner, holding `game`'s D3DMetal cache.
fn handler(pid: u32, name: &str, game: &str) -> WineProcess {
    wine(pid, name, &[ntdll(), d3dm(game)])
}

fn listed(pid: u32, name: &str, game: &str) -> LeftHandler {
    LeftHandler {
        pid,
        name: name.into(),
        game: game.into(),
    }
}

#[test]
fn a_handler_a_closed_game_left_is_listed_with_its_game() {
    let probe = Probe::new(vec![handler(10, "crashpad_handler.exe", GAME)], &[]);
    assert_eq!(probe.left(), [listed(10, "crashpad_handler.exe", GAME)]);
}

#[test]
fn unity_s_64_bit_handler_is_known_and_its_32_bit_one_is_not() {
    let probe = Probe::new(
        vec![
            handler(10, "UnityCrashHandler64.exe", "A.exe"),
            handler(11, "UnityCrashHandler32.exe", "B.exe"),
        ],
        &[],
    );
    assert_eq!(
        probe.left(),
        [listed(10, "UnityCrashHandler64.exe", "A.exe")]
    );
}

#[test]
fn a_handler_s_name_is_known_in_any_letters() {
    let probe = Probe::new(vec![handler(10, "CrashPad_Handler.EXE", GAME)], &[]);
    assert_eq!(probe.left(), [listed(10, "CrashPad_Handler.EXE", GAME)]);
}

#[test]
fn another_program_holding_the_cache_is_not_a_handler() {
    let probe = Probe::new(vec![handler(10, "winedevice.exe", GAME)], &[]);
    assert_eq!(probe.left(), []);
}

#[test]
fn a_handler_with_no_cache_open_is_not_listed() {
    let probe = Probe::new(vec![wine(10, "crashpad_handler.exe", &[ntdll()])], &[]);
    assert_eq!(probe.left(), []);
}

#[test]
fn a_file_elsewhere_in_a_game_s_cache_folder_does_not_name_the_game() {
    let probe = Probe::new(
        vec![wine(
            10,
            "crashpad_handler.exe",
            &[ntdll(), format!("{CACHES}/d3dm/{GAME}/other/file")],
        )],
        &[],
    );
    assert_eq!(probe.left(), []);
}

#[test]
fn the_metal_cache_dxmt_keeps_names_the_game_too() {
    let probe = Probe::new(
        vec![wine(
            10,
            "crashpad_handler.exe",
            &[
                ntdll(),
                format!("{CACHES}/dxmt/{GAME}/com.apple.metal/functions.data"),
            ],
        )],
        &[],
    );
    assert_eq!(probe.left(), [listed(10, "crashpad_handler.exe", GAME)]);
}

#[test]
fn a_handler_holding_two_games_caches_is_not_listed() {
    let probe = Probe::new(
        vec![wine(
            10,
            "crashpad_handler.exe",
            &[ntdll(), d3dm("A.exe"), d3dm("B.exe")],
        )],
        &[],
    );
    assert_eq!(probe.left(), []);
}

#[test]
fn a_handler_on_another_runner_s_wine_is_not_listed() {
    let probe = Probe::new(
        vec![wine(
            10,
            "crashpad_handler.exe",
            &[
                "/Apps/Other.app/lib/wine/x86_64-unix/ntdll.so".into(),
                d3dm(GAME),
            ],
        )],
        &[],
    );
    assert_eq!(probe.left(), []);
}

#[test]
fn a_game_running_keeps_its_handler_off_the_list_whatever_its_letters() {
    let probe = Probe::new(
        vec![
            handler(10, "crashpad_handler.exe", GAME),
            wine(20, "GAME.EXE", &[ntdll()]),
        ],
        &[],
    );
    assert_eq!(probe.left(), []);
}

#[test]
fn of_two_games_only_the_closed_one_s_handler_is_listed() {
    let probe = Probe::new(
        vec![
            handler(10, "crashpad_handler.exe", "Closed.exe"),
            handler(11, "crashpad_handler.exe", "Open.exe"),
            wine(20, "Open.exe", &[ntdll(), d3dm("Open.exe")]),
        ],
        &[],
    );
    assert_eq!(
        probe.left(),
        [listed(10, "crashpad_handler.exe", "Closed.exe")]
    );
}

#[test]
fn of_two_copies_of_a_game_one_still_running_keeps_both_handlers() {
    let probe = Probe::new(
        vec![
            handler(10, "crashpad_handler.exe", GAME),
            handler(11, "crashpad_handler.exe", GAME),
            wine(20, GAME, &[ntdll(), d3dm(GAME)]),
        ],
        &[],
    );
    assert_eq!(probe.left(), []);
}

#[test]
fn two_handlers_of_one_closed_game_are_both_listed() {
    let probe = Probe::new(
        vec![
            handler(10, "crashpad_handler.exe", GAME),
            handler(11, "UnityCrashHandler64.exe", GAME),
        ],
        &[],
    );
    assert_eq!(
        probe.left(),
        [
            listed(10, "crashpad_handler.exe", GAME),
            listed(11, "UnityCrashHandler64.exe", GAME)
        ]
    );
}

/// A game started from its CrossOver app runs inside that app, which ps
/// lists by its macOS path, and DXMT's database lies outside the part of
/// the cache a handler holds.
#[test]
fn a_program_of_any_kind_holding_just_dxmt_s_database_keeps_the_handler_off() {
    let database = format!("{CACHES}/dxmt/{GAME}/shaders_1.db");
    let probe = Probe::new(
        vec![handler(10, "crashpad_handler.exe", GAME)],
        &[(30, &[database.as_str()])],
    );
    assert_eq!(probe.left(), []);
}

#[test]
fn a_program_holding_another_game_s_cache_does_not_keep_the_handler_off() {
    let other = d3dm("Other.exe");
    let probe = Probe::new(
        vec![handler(10, "crashpad_handler.exe", GAME)],
        &[(30, &[other.as_str()])],
    );
    assert_eq!(probe.left(), [listed(10, "crashpad_handler.exe", GAME)]);
}

#[test]
fn when_the_open_files_cannot_be_listed_no_handler_is() {
    let mut probe = Probe::new(vec![handler(10, "crashpad_handler.exe", GAME)], &[]);
    probe.open = Err("lsof failed".into());
    assert_eq!(probe.left(), []);
}

#[test]
fn when_the_wine_processes_cannot_be_listed_no_handler_is() {
    let mut probe = Probe::new(vec![handler(10, "crashpad_handler.exe", GAME)], &[]);
    probe.wine = Err("ps failed".into());
    assert_eq!(probe.left(), []);
}

#[test]
fn without_the_cache_folder_no_handler_is_listed() {
    let probe = Probe::new(vec![handler(10, "crashpad_handler.exe", GAME)], &[]);
    assert_eq!(left(Path::new(RUNNER), None, &probe), []);
}

#[test]
fn the_open_files_of_every_process_are_listed_only_for_a_handler_that_may_be_left() {
    let probe = Probe::new(
        vec![
            handler(10, "winedevice.exe", GAME),
            wine(11, "crashpad_handler.exe", &[ntdll()]),
        ],
        &[],
    );
    probe.left();
    assert_eq!(probe.asked.load(Ordering::SeqCst), 0);
}

#[test]
fn judging_says_why_a_process_is_no_handler_left() {
    let probe = Probe::new(
        vec![
            handler(10, "crashpad_handler.exe", GAME),
            wine(20, GAME, &[ntdll()]),
        ],
        &[],
    );
    let listed = probe.wine_processes().unwrap();
    let why = |process: &WineProcess| {
        judge(
            process,
            Path::new(RUNNER),
            Path::new(CACHES),
            &listed,
            &probe,
        )
    };
    assert_eq!(why(&listed[0]), Err(format!("{GAME} is running")));
    assert_eq!(
        why(&listed[1]),
        Err("it is not a crash handler Cuvee knows".into())
    );
}

// What keeps a runner in use besides its handlers.

fn wineserver() -> PathBuf {
    PathBuf::from(format!(
        "{RUNNER}/Contents/SharedSupport/CrossOver/bin/wineserver-x86"
    ))
}

fn service(pid: u32, exe: &str) -> WineProcess {
    WineProcess {
        pid,
        name: exe.rsplit('\\').next().unwrap_or(exe).into(),
        path: exe.into(),
        files: vec![PathBuf::from(ntdll())],
    }
}

#[test]
fn handlers_with_wineservers_and_wine_s_services_are_all_that_runs() {
    let handlers = [listed(10, "crashpad_handler.exe", GAME)];
    let mut wine = vec![handler(10, "crashpad_handler.exe", GAME)];
    wine.extend(
        WINE_SERVICES
            .iter()
            .zip(20..)
            .map(|(exe, pid)| service(pid, exe)),
    );
    wine.push(service(30, r"c:\WINDOWS\System32\services.exe"));
    assert!(only_handlers(&handlers, Some(&[wineserver()]), &wine));
}

#[test]
fn with_no_handler_the_runner_is_not_in_use_by_handlers_alone() {
    assert!(!only_handlers(&[], Some(&[wineserver()]), &[]));
}

#[test]
fn programs_that_could_not_be_listed_count_as_more() {
    let handlers = [listed(10, "crashpad_handler.exe", GAME)];
    let wine = [handler(10, "crashpad_handler.exe", GAME)];
    assert!(!only_handlers(&handlers, None, &wine));
}

#[test]
fn the_runner_s_own_app_running_is_more_than_handlers() {
    let handlers = [listed(10, "crashpad_handler.exe", GAME)];
    let wine = [handler(10, "crashpad_handler.exe", GAME)];
    let app = PathBuf::from(format!("{RUNNER}/Contents/MacOS/CrossOver"));
    assert!(!only_handlers(&handlers, Some(&[wineserver(), app]), &wine));
}

#[test]
fn explorer_and_a_service_s_name_elsewhere_are_more_than_handlers() {
    let handlers = [listed(10, "crashpad_handler.exe", GAME)];
    for other in [
        r"C:\windows\explorer.exe",
        r"C:\Program Files\Game\services.exe",
    ] {
        let wine = [
            handler(10, "crashpad_handler.exe", GAME),
            service(20, other),
        ];
        assert!(
            !only_handlers(&handlers, Some(&[wineserver()]), &wine),
            "{other}"
        );
    }
}

// The open files of every process, reused between reads.

/// Processes that change between reads: these programs and Windows
/// processes, and an answer for the open files, counted each time asked.
#[derive(Default)]
struct Changing {
    programs: Mutex<Vec<PathBuf>>,
    wine: Mutex<Vec<WineProcess>>,
    open_fails: Mutex<bool>,
    lists_fail: Mutex<bool>,
    asked: AtomicUsize,
}

impl ProcessProbe for Changing {
    fn executables(&self) -> Result<Vec<PathBuf>, String> {
        if *self.lists_fail.lock().unwrap() {
            return Err("ps failed".into());
        }
        Ok(self.programs.lock().unwrap().clone())
    }

    fn wine_processes(&self) -> Result<Vec<WineProcess>, String> {
        Ok(self.wine.lock().unwrap().clone())
    }

    fn force_quit(&self, pid: u32) -> Result<(), String> {
        Err(format!("no test of this probe quits pid {pid}"))
    }

    fn open_files(&self) -> Result<OpenFiles, String> {
        let n = self.asked.fetch_add(1, Ordering::SeqCst);
        if *self.open_fails.lock().unwrap() {
            return Err("lsof failed".into());
        }
        Ok(OpenFiles::from([(
            1,
            vec![PathBuf::from(format!("/listing/{n}"))],
        )]))
    }
}

/// Those of `all` inside the runner.
fn in_runner(all: &[PathBuf]) -> Vec<PathBuf> {
    all.iter()
        .filter(|p| p.starts_with(RUNNER))
        .cloned()
        .collect()
}

/// Reads the open files of `probe` through `held` at `seconds` after
/// `start`.
fn read_at(
    probe: &Changing,
    held: &Mutex<Held>,
    start: Instant,
    seconds: u64,
) -> Result<OpenFiles, String> {
    Reusing::new(
        probe,
        held,
        start + Duration::from_secs(seconds),
        &in_runner,
    )
    .open_files()
}

#[test]
fn the_open_files_are_reused_while_the_same_processes_run() {
    let probe = Changing::default();
    let (held, start) = (Mutex::default(), Instant::now());
    let first = read_at(&probe, &held, start, 0);
    assert_eq!(read_at(&probe, &held, start, 29), first);
    assert_eq!(probe.asked.load(Ordering::SeqCst), 1);
}

#[test]
fn the_open_files_are_listed_again_once_the_last_listing_is_30_s_old() {
    let probe = Changing::default();
    let (held, start) = (Mutex::default(), Instant::now());
    let first = read_at(&probe, &held, start, 0);
    assert_ne!(read_at(&probe, &held, start, 30), first);
    assert_eq!(probe.asked.load(Ordering::SeqCst), 2);
}

/// A game double-clicked in its CrossOver app runs inside a program of
/// the runner.
#[test]
fn a_program_of_the_runner_started_since_lists_the_open_files_again() {
    let probe = Changing::default();
    let (held, start) = (Mutex::default(), Instant::now());
    read_at(&probe, &held, start, 0).unwrap();
    probe.programs.lock().unwrap().push(PathBuf::from(format!(
        "{RUNNER}/Contents/MacOS/Menu Helper"
    )));
    read_at(&probe, &held, start, 1).unwrap();
    assert_eq!(probe.asked.load(Ordering::SeqCst), 2);
}

#[test]
fn programs_coming_and_going_elsewhere_reuse_the_open_files() {
    let probe = Changing::default();
    let (held, start) = (Mutex::default(), Instant::now());
    read_at(&probe, &held, start, 0).unwrap();
    probe
        .programs
        .lock()
        .unwrap()
        .push(PathBuf::from("/usr/libexec/helper"));
    read_at(&probe, &held, start, 1).unwrap();
    assert_eq!(probe.asked.load(Ordering::SeqCst), 1);
}

#[test]
fn a_windows_process_started_since_lists_the_open_files_again() {
    let probe = Changing::default();
    let (held, start) = (Mutex::default(), Instant::now());
    read_at(&probe, &held, start, 0).unwrap();
    probe
        .wine
        .lock()
        .unwrap()
        .push(wine(20, "launcher.exe", &[ntdll()]));
    read_at(&probe, &held, start, 1).unwrap();
    assert_eq!(probe.asked.load(Ordering::SeqCst), 2);
}

#[test]
fn a_listing_that_failed_is_not_kept() {
    let probe = Changing::default();
    let (held, start) = (Mutex::default(), Instant::now());
    *probe.open_fails.lock().unwrap() = true;
    assert!(read_at(&probe, &held, start, 0).is_err());
    *probe.open_fails.lock().unwrap() = false;
    assert!(read_at(&probe, &held, start, 1).is_ok());
    assert_eq!(probe.asked.load(Ordering::SeqCst), 2);
}

#[test]
fn nothing_is_reused_while_the_programs_cannot_be_listed() {
    let probe = Changing::default();
    let (held, start) = (Mutex::default(), Instant::now());
    *probe.lists_fail.lock().unwrap() = true;
    read_at(&probe, &held, start, 0).unwrap();
    read_at(&probe, &held, start, 1).unwrap();
    assert_eq!(probe.asked.load(Ordering::SeqCst), 2);
}

#[test]
fn reusing_passes_every_other_question_to_the_probe_it_reads() {
    let probe = Changing::default();
    probe.programs.lock().unwrap().push(PathBuf::from("/bin/x"));
    probe.wine.lock().unwrap().push(wine(20, "a.exe", &[]));
    let held = Mutex::default();
    let reusing = Reusing::new(&probe, &held, Instant::now(), &in_runner);
    assert_eq!(reusing.executables(), Ok(vec![PathBuf::from("/bin/x")]));
    assert_eq!(reusing.wine_processes().unwrap()[0].pid, 20);
    assert_eq!(
        reusing.force_quit(7),
        Err("no test of this probe quits pid 7".into())
    );
}

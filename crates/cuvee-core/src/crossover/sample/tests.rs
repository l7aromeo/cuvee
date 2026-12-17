//! Each test that confines does so in its own process, which nextest runs
//! alone.

use super::testing::declaration;
use super::*;
use crate::testing::sample_tempdir;

/// A folder this process is confined to, as a sample engine's disk is.
fn confined() -> (tempfile::TempDir, PathBuf) {
    let dir = sample_tempdir();
    let root = dir.path().canonicalize().unwrap();
    crate::fsx::confine_to(&root).unwrap();
    (dir, root)
}

fn leftover(disk: &Path, pid: u32) -> WineProcess {
    WineProcess {
        pid,
        name: "winedevice.exe".into(),
        path: "winedevice.exe".into(),
        files: vec![disk.join("home/Bottles/D3DMetal/drive_c/windows")],
    }
}

/// A game's crash handler on the CrossOver at `disk`, holding its shaders.
fn handler(disk: &Path, pid: u32) -> WineProcess {
    WineProcess {
        pid,
        name: "crashpad_handler.exe".into(),
        path: r"C:\Program Files\Game\crashpad_handler.exe".into(),
        files: vec![
            disk.join("Applications/CrossOver.app/Contents/SharedSupport/CrossOver/lib/wine"),
            disk.join("caches/d3dm/Game.exe/shaders.cache/functions.data"),
        ],
    }
}

/// The game itself, on the same CrossOver.
fn game(disk: &Path) -> WineProcess {
    WineProcess {
        pid: 100_100,
        name: "Game.exe".into(),
        path: r"C:\Program Files\Game\Game.exe".into(),
        files: vec![
            disk.join("Applications/CrossOver.app/Contents/SharedSupport/CrossOver/lib/wine"),
        ],
    }
}

fn declared(disk: &Path, running: &Running) {
    std::fs::write(disk.join(PROCESSES_FILE), declaration(running, disk)).unwrap();
}

#[test]
fn a_declaration_reads_back_as_what_it_declares() {
    let disk = Path::new("/disk");
    let running = Running {
        runners: [disk.join("Applications/CrossOver.app")].into(),
        windows: vec![leftover(disk, 100_000), handler(disk, 103_310)],
        stuck: [103_310, 100_100].into(),
        starts: vec![(disk.join("Applications/CrossOver.app"), game(disk))],
    };
    assert_eq!(read(&declaration(&running, disk), disk), Ok(running));
}

#[test]
fn a_declaration_without_starts_starts_nothing() {
    let disk = Path::new("/disk");
    let running = read(br#"{"running": [], "windows": []}"#, disk).unwrap();
    assert!(running.starts.is_empty());
}

#[test]
fn a_process_without_its_windows_path_is_refused() {
    let disk = Path::new("/disk");
    let json = br#"{"running": [], "windows": [{"pid": 100000, "name": "a.exe", "files": [], "ends": true}]}"#;
    assert_eq!(read(json, disk), Err("a process's path is missing".into()));
}

#[test]
fn a_starting_process_without_its_runner_is_refused() {
    let disk = Path::new("/disk");
    let json = br#"{"running": [], "windows": [], "starts": [{"pid": 100000, "name": "a.exe", "path": "a.exe", "files": [], "ends": true}]}"#;
    assert_eq!(
        read(json, disk),
        Err("a starting process names no runner".into())
    );
}

#[test]
fn a_starting_process_with_a_pid_of_the_mac_is_refused() {
    let disk = Path::new("/disk");
    let running = Running {
        starts: vec![(
            disk.join("Applications/CrossOver.app"),
            WineProcess {
                pid: 1,
                ..game(disk)
            },
        )],
        ..Running::default()
    };
    let why = read(&declaration(&running, disk), disk).unwrap_err();
    assert!(why.contains("pid 1 could name"), "{why}");
}

#[test]
fn a_pid_that_could_be_the_mac_s_is_refused() {
    let disk = Path::new("/disk");
    for pid in [1, 99_999] {
        let running = Running {
            windows: vec![leftover(disk, pid)],
            ..Running::default()
        };
        let why = read(&declaration(&running, disk), disk).unwrap_err();
        assert!(why.contains(&format!("pid {pid} could name")), "{why}");
    }
}

#[test]
fn a_path_off_the_disk_is_refused() {
    let disk = Path::new("/disk");
    for path in ["../outside", "/Applications/CrossOver.app", "", "a/../../b"] {
        let json = format!(r#"{{"running": [{path:?}], "windows": []}}"#);
        let why = read(json.as_bytes(), disk).unwrap_err();
        assert!(why.contains("is not a path on the disk"), "{path}: {why}");
    }
}

#[test]
fn made_up_processes_exist_only_for_a_process_confined_to_their_disk() {
    let dir = sample_tempdir();
    let error = SampleProcesses::of_sample_disk(dir.path()).unwrap_err();
    assert!(matches!(error, Error::NotSampleDisk { .. }), "{error}");
}

#[test]
fn made_up_processes_are_not_read_from_another_disk() {
    let (_dir, _root) = confined();
    let other = sample_tempdir();
    let error = SampleProcesses::of_sample_disk(other.path()).unwrap_err();
    assert!(matches!(error, Error::NotSampleDisk { .. }), "{error}");
}

#[test]
fn a_disk_declaring_a_pid_of_the_mac_runs_nothing() {
    let (_dir, root) = confined();
    declared(
        &root,
        &Running {
            windows: vec![leftover(&root, std::process::id())],
            ..Running::default()
        },
    );
    let error = SampleProcesses::of_sample_disk(&root).unwrap_err();
    assert!(
        matches!(&error, Error::NotSampleDisk { why, .. } if why.contains("could name a process of the Mac")),
        "{error}"
    );
}

#[test]
fn a_declaration_that_cannot_be_read_is_an_error_not_nothing_running() {
    let (_dir, root) = confined();
    std::fs::create_dir(root.join(PROCESSES_FILE)).unwrap();
    let error = SampleProcesses::of_sample_disk(&root).unwrap_err();
    assert!(
        matches!(&error, Error::Io { path, .. } if *path == root.join(PROCESSES_FILE)),
        "{error}"
    );
}

#[test]
fn a_disk_that_declares_nothing_runs_nothing() {
    let (_dir, root) = confined();
    let processes = SampleProcesses::of_sample_disk(&root).unwrap();
    assert_eq!(processes.executables(), Ok(Vec::new()));
    assert_eq!(processes.wine_processes(), Ok(Vec::new()));
}

#[test]
fn a_force_quit_ends_only_a_made_up_leftover_that_ends() {
    let (_dir, root) = confined();
    declared(
        &root,
        &Running {
            windows: vec![leftover(&root, 100_001), leftover(&root, 100_002)],
            stuck: [100_002].into(),
            ..Running::default()
        },
    );
    let processes = SampleProcesses::of_sample_disk(&root).unwrap();
    assert_eq!(processes.force_quit(100_002), Err(CANNOT_END.into()));
    assert_eq!(processes.force_quit(100_001), Ok(()));
    assert_eq!(
        processes.force_quit(std::process::id()),
        Err(format!(
            "pid {} is no process of the sample disk",
            std::process::id()
        ))
    );
    assert_eq!(
        processes.wine_processes(),
        Ok(vec![leftover(&root, 100_002)])
    );
}

#[test]
fn a_runner_opened_runs_until_it_is_quit() {
    let (_dir, root) = confined();
    let processes = SampleProcesses::of_sample_disk(&root).unwrap();
    let app = root.join("Applications/CrossOver.app");
    processes.set_running(&app, true).unwrap();
    assert_eq!(processes.executables(), Ok(vec![app.clone()]));
    processes.set_running(&app, false).unwrap();
    assert_eq!(processes.executables(), Ok(Vec::new()));
}

#[test]
fn opening_a_runner_starts_what_starts_with_it_and_nothing_else() {
    let (_dir, root) = confined();
    let app = root.join("Applications/CrossOver.app");
    let other = root.join("Applications/CrossOver Preview.app");
    let elsewhere = WineProcess {
        pid: 100_200,
        ..game(&root)
    };
    declared(
        &root,
        &Running {
            windows: vec![handler(&root, 100_001)],
            starts: vec![
                (app.clone(), game(&root)),
                (other.clone(), elsewhere.clone()),
            ],
            ..Running::default()
        },
    );
    let processes = SampleProcesses::of_sample_disk(&root).unwrap();
    assert_eq!(
        processes.wine_processes(),
        Ok(vec![handler(&root, 100_001)])
    );
    processes.set_running(&app, true).unwrap();
    assert_eq!(
        processes.wine_processes(),
        Ok(vec![handler(&root, 100_001), game(&root)])
    );
    processes.set_running(&app, false).unwrap();
    processes.set_running(&app, true).unwrap();
    assert_eq!(
        processes.wine_processes(),
        Ok(vec![handler(&root, 100_001), game(&root)]),
        "a program starts once"
    );
    processes.set_running(&other, true).unwrap();
    assert_eq!(
        processes.wine_processes(),
        Ok(vec![handler(&root, 100_001), game(&root), elsewhere])
    );
}

#[test]
fn every_made_up_process_has_its_files_open_and_no_other_does() {
    let (_dir, root) = confined();
    declared(
        &root,
        &Running {
            windows: vec![leftover(&root, 100_001), handler(&root, 100_002)],
            ..Running::default()
        },
    );
    let processes = SampleProcesses::of_sample_disk(&root).unwrap();
    assert_eq!(
        processes.open_files(),
        Ok([
            (100_001, leftover(&root, 100_001).files),
            (100_002, handler(&root, 100_002).files),
        ]
        .into())
    );
    processes.force_quit(100_002).unwrap();
    assert_eq!(
        processes.open_files(),
        Ok([(100_001, leftover(&root, 100_001).files)].into())
    );
}

#[test]
fn a_runner_off_the_disk_is_never_opened() {
    let (_dir, root) = confined();
    let processes = SampleProcesses::of_sample_disk(&root).unwrap();
    let error = processes
        .set_running(Path::new("/Applications/CrossOver.app"), true)
        .unwrap_err();
    assert!(matches!(error, Error::NotSampleDisk { .. }), "{error}");
    assert_eq!(processes.executables(), Ok(Vec::new()));
}

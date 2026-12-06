use std::os::unix::fs::{PermissionsExt, symlink};
use std::process::Command;

use super::*;
use crate::testing::{sample_tempdir, tempdir};

/// What the made-up disk's one file holds as built.
const BUILT: &str = "as built";
/// What an earlier launch wrote over it.
const WRITTEN: &str = "written by a launch";
/// The file a disk holds, below its root.
const FILE: &str = "home/file";

/// A marked sample disk among the sample disks, holding [`FILE`].
fn built() -> tempfile::TempDir {
    let dir = sample_tempdir();
    std::fs::write(dir.path().join(SAMPLE_MARKER), SAMPLE_MARK).unwrap();
    std::fs::create_dir(dir.path().join("home")).unwrap();
    std::fs::write(dir.path().join(FILE), BUILT).unwrap();
    dir
}

/// A process that runs until ended: a launch that has not quit yet, whose
/// copy no other test's sweep removes meanwhile.
struct Launch(std::process::Child);

impl Launch {
    fn new() -> Launch {
        Launch(Command::new("/bin/sleep").arg("60").spawn().unwrap())
    }

    fn id(&self) -> u32 {
        self.0.id()
    }

    /// Ends it, as a crash would.
    fn end(mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
}

/// The id of a process that has ended.
fn ended() -> u32 {
    let mut child = Command::new("/usr/bin/true").spawn().unwrap();
    child.wait().unwrap();
    child.id()
}

fn mode(path: &Path) -> u32 {
    std::fs::symlink_metadata(path)
        .unwrap()
        .permissions()
        .mode()
        & 0o777
}

/// Declares `locks` on the disk at `root`, as the build does.
fn declare(root: &Path, locks: &str) {
    std::fs::write(root.join(SAMPLE_LOCKS), locks).unwrap();
}

fn read(disk: &Path) -> String {
    std::fs::read_to_string(disk.join(FILE)).unwrap()
}

#[test]
fn a_launch_starts_from_the_built_disk_whatever_an_earlier_launch_wrote() {
    let built = built();
    let running = Launch::new();
    let earlier = copy_for_launch(built.path(), running.id()).unwrap();
    std::fs::write(earlier.join(FILE), WRITTEN).unwrap();
    std::fs::write(earlier.join("home/new"), WRITTEN).unwrap();

    let launch = copy_for_launch(built.path(), std::process::id()).unwrap();
    assert_eq!(read(&launch), BUILT);
    assert!(!launch.join("home/new").exists());
    assert_eq!(
        read(built.path()),
        BUILT,
        "a launch wrote to the built disk"
    );
    for folder in [earlier, launch] {
        std::fs::remove_dir_all(folder).unwrap();
    }
    // Only now: an ended launch's copy is any test process's to remove.
    running.end();
}

#[test]
fn a_copy_an_earlier_process_with_this_id_left_is_replaced() {
    let built = built();
    let own = std::process::id();
    let earlier = copy_for_launch(built.path(), own).unwrap();
    std::fs::write(earlier.join(FILE), WRITTEN).unwrap();

    let launch = copy_for_launch(built.path(), own).unwrap();
    assert_eq!(launch, earlier);
    assert_eq!(read(&launch), BUILT);
    assert_eq!(
        std::fs::read_dir(&launch).unwrap().count(),
        std::fs::read_dir(built.path()).unwrap().count(),
        "the built disk was copied into the old copy"
    );
    std::fs::remove_dir_all(launch).unwrap();
}

#[test]
fn a_crashed_launch_s_copy_is_removed_by_the_next_launch() {
    // Apart from the sample disks, where every test process's first sweep
    // removes an ended process's copy before this launch can.
    let disks = tempdir();
    let built = disk_in(disks.path(), "typical");
    let crashed = copy_in(disks.path(), ended());

    let launch = copy_beside(&built, std::process::id()).unwrap();
    assert!(!crashed.exists(), "an ended launch's copy stayed");
    assert_eq!(read(&launch), BUILT);
}

/// A launch's copy of [`built`] made by process `pid` in `disks`, a
/// folder of the test's own: the tests' own sweep clears every ended
/// process's folder among the sample disks, so what a launch's sweep must
/// leave, or must be the one to remove, is set out apart from them.
fn copy_in(disks: &Path, pid: u32) -> PathBuf {
    disk_in(disks, &format!("{pid}-typical"))
}

/// A marked disk holding [`FILE`] as built, `name` in `disks`.
fn disk_in(disks: &Path, name: &str) -> PathBuf {
    let disk = disks.join(name);
    std::fs::create_dir_all(disk.join("home")).unwrap();
    std::fs::write(disk.join(SAMPLE_MARKER), SAMPLE_MARK).unwrap();
    std::fs::write(disk.join(FILE), BUILT).unwrap();
    disk
}

#[test]
fn a_running_launch_s_copy_and_this_process_s_are_left_alone() {
    let disks = tempdir();
    let running = Launch::new();
    let live = copy_in(disks.path(), running.id());
    let own = copy_in(disks.path(), std::process::id());
    sweep(disks.path());
    running.end();
    assert!(live.exists(), "a running launch's copy was removed");
    assert!(own.exists(), "this launch's own copy was removed");
}

#[test]
fn an_ended_launch_s_folder_without_its_own_mark_is_left_alone() {
    let disks = tempdir();
    let wrong = copy_in(disks.path(), ended());
    std::fs::write(wrong.join(SAMPLE_MARKER), "not the mark").unwrap();
    let missing = disks.path().join(format!("{}-missing", ended()));
    std::fs::create_dir(&missing).unwrap();
    // Its mark is a link to another disk's: no mark of its own.
    let elsewhere = built_elsewhere();
    let linked = disks.path().join(format!("{}-linked", ended()));
    std::fs::create_dir(&linked).unwrap();
    symlink(
        elsewhere.path().join(SAMPLE_MARKER),
        linked.join(SAMPLE_MARKER),
    )
    .unwrap();

    sweep(disks.path());
    assert!(wrong.exists(), "a folder with another mark was removed");
    assert!(missing.exists(), "a folder without a mark was removed");
    assert!(linked.exists(), "a folder whose mark is a link was removed");
}

#[test]
fn a_link_named_as_an_ended_launch_s_copy_is_left_and_not_followed() {
    let disks = tempdir();
    let elsewhere = built_elsewhere();
    let link = disks.path().join(format!("{}-link", ended()));
    symlink(elsewhere.path(), &link).unwrap();

    sweep(disks.path());
    assert_eq!(
        read(elsewhere.path()),
        BUILT,
        "the folder a link led to went"
    );
    assert!(link.is_symlink(), "a link was taken for a copy");
}

#[test]
fn a_link_inside_an_ended_launch_s_copy_is_not_followed() {
    let disks = tempdir();
    let crashed = copy_in(disks.path(), ended());
    let elsewhere = built_elsewhere();
    symlink(elsewhere.path(), crashed.join("home/out")).unwrap();

    sweep(disks.path());
    assert!(!crashed.exists(), "an ended launch's copy stayed");
    assert_eq!(read(elsewhere.path()), BUILT, "removal followed a link");
}

#[test]
fn an_ended_launch_s_copy_with_a_locked_folder_is_removed() {
    let disks = tempdir();
    let crashed = copy_in(disks.path(), ended());
    std::fs::set_permissions(crashed.join("home"), std::fs::Permissions::from_mode(0o555)).unwrap();

    sweep(disks.path());
    assert!(!crashed.exists(), "a copy with a locked folder stayed");
}

#[test]
fn a_link_where_the_copy_goes_is_refused_and_left() {
    let built = built();
    let elsewhere = tempdir();
    let mut name = OsString::from(format!("{}-", std::process::id()));
    name.push(built.path().file_name().unwrap());
    let target = built.path().parent().unwrap().join(name);
    symlink(elsewhere.path(), &target).unwrap();

    let error = copy_for_launch(built.path(), std::process::id()).unwrap_err();
    assert!(
        matches!(&error, Error::NotSampleDisk { why, .. } if why.contains("no copy this launch may replace")),
        "{error}"
    );
    assert_eq!(std::fs::read_dir(elsewhere.path()).unwrap().count(), 0);
    std::fs::remove_file(target).unwrap();
}

#[test]
fn a_folder_that_is_no_sample_disk_is_not_copied() {
    let unmarked = sample_tempdir();
    let error = copy_for_launch(unmarked.path(), std::process::id()).unwrap_err();
    assert!(matches!(error, Error::NotSampleDisk { .. }), "{error}");
    let mut name = OsString::from(format!("{}-", std::process::id()));
    name.push(unmarked.path().file_name().unwrap());
    assert!(!unmarked.path().parent().unwrap().join(name).exists());
}

#[test]
fn a_copy_keeps_links_modes_and_times_as_built() {
    use std::os::unix::fs::PermissionsExt;
    let built = built();
    let file = built.path().join(FILE);
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o751)).unwrap();
    let then = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(then)
        .unwrap();
    symlink("file", built.path().join("home/link")).unwrap();

    let launch = copy_for_launch(built.path(), std::process::id()).unwrap();
    let copied = std::fs::metadata(launch.join(FILE)).unwrap();
    assert_eq!(copied.permissions().mode() & 0o777, 0o751);
    assert_eq!(copied.modified().unwrap(), then);
    assert_eq!(
        std::fs::read_link(launch.join("home/link")).unwrap(),
        Path::new("file")
    );
    std::fs::remove_dir_all(launch).unwrap();
}

#[test]
fn no_built_scenario_is_named_as_a_launch_s_copy() {
    for scenario in crate::testing::sample::SCENARIOS {
        assert_eq!(owner(OsStr::new(scenario)), None, "{scenario}");
    }
}

#[test]
fn only_a_pid_and_a_dash_name_a_launch() {
    assert_eq!(
        owner(OsStr::new("123-typical")).map(Pid::as_raw_pid),
        Some(123)
    );
    for name in [
        "typical",
        "-typical",
        "+1-typical",
        "0-typical",
        "12a-x",
        "99999999999-x",
    ] {
        assert_eq!(owner(OsStr::new(name)), None, "{name}");
    }
}

/// launchd's id: a process of root's, which `kill` answers with EPERM.
const LAUNCHD: i32 = 1;

#[test]
fn a_process_runs_until_it_ends_whoever_runs_it() {
    let pid = |id: u32| Pid::from_raw(i32::try_from(id).unwrap()).unwrap();
    assert!(running(pid(std::process::id())));
    assert!(running(Pid::from_raw(LAUNCHD).unwrap()));
    assert!(!running(pid(ended())));
}

#[test]
fn a_process_is_there_until_it_ends_whoever_runs_it() {
    let pid = |id: u32| Pid::from_raw(i32::try_from(id).unwrap()).unwrap();
    assert!(exists(pid(std::process::id())));
    assert!(exists(Pid::from_raw(LAUNCHD).unwrap()));
    assert!(!exists(pid(ended())));
}

/// A check that says every process is there, and one that says none is.
fn there(_: Pid) -> bool {
    true
}
fn gone(_: Pid) -> bool {
    false
}

#[test]
fn an_ended_launch_s_copy_goes_only_when_both_checks_say_it_ended() {
    let disks = tempdir();
    let copy = copy_in(disks.path(), ended());
    for (runs, is) in [
        (there as fn(Pid) -> bool, gone as fn(Pid) -> bool),
        (gone, there),
    ] {
        sweep_with(disks.path(), runs, is);
        assert!(copy.exists(), "removed while one check says it runs");
    }
    sweep_with(disks.path(), gone, gone);
    assert!(!copy.exists());
}

/// A marked disk outside the sample disks, which no removal may reach.
fn built_elsewhere() -> tempfile::TempDir {
    let dir = tempdir();
    std::fs::write(dir.path().join(SAMPLE_MARKER), SAMPLE_MARK).unwrap();
    std::fs::create_dir(dir.path().join("home")).unwrap();
    std::fs::write(dir.path().join(FILE), BUILT).unwrap();
    dir
}

#[test]
fn a_disk_declaring_a_file_no_one_may_read_is_copied_and_locked_on_opening() {
    let built = built();
    declare(built.path(), r#"[["home/file", 0], ["home", 365]]"#);

    let launch = copy_for_launch(built.path(), std::process::id()).unwrap();
    crate::Engine::sample(&launch).unwrap();
    assert_eq!(mode(&launch.join(FILE)), 0o000);
    assert_eq!(mode(&launch.join("home")), 0o555);
    assert_eq!(
        mode(&built.path().join(FILE)),
        0o644,
        "the built disk was locked"
    );
}

#[test]
fn a_disk_declaring_no_locks_opens_as_it_is() {
    let built = built();
    apply_locks(built.path()).unwrap();
    assert_eq!(mode(&built.path().join(FILE)), 0o644);
}

#[test]
fn a_lock_not_plainly_below_the_disk_is_refused() {
    for path in [
        "../file",
        "/etc/hosts",
        "",
        "home/../home/file",
        "./home/file",
    ] {
        let built = built();
        declare(built.path(), &format!("[[{path:?}, 0]]"));
        let error = apply_locks(built.path()).unwrap_err();
        assert!(
            matches!(&error, Error::NotSampleDisk { why, .. } if why.contains("is not a path below the disk")),
            "{path}: {error}"
        );
        assert_eq!(mode(&built.path().join(FILE)), 0o644, "{path}");
    }
}

#[test]
fn a_lock_declaration_that_cannot_be_read_is_refused() {
    let built = built();
    declare(built.path(), "not json");
    let error = apply_locks(built.path()).unwrap_err();
    assert!(matches!(error, Error::NotSampleDisk { .. }), "{error}");
}

#[test]
fn a_scenario_s_launch_runs_on_a_copy_named_after_this_process() {
    let built = built();
    let scenario = built.path().file_name().unwrap().to_str().unwrap();
    let launch = sample_launch(scenario).unwrap();
    assert_eq!(
        launch,
        crate::paths::sample_disks().join(format!("{}-{scenario}", std::process::id()))
    );
    assert_eq!(read(&launch), BUILT);
    std::fs::remove_dir_all(launch).unwrap();
}

#[test]
fn a_lock_declaration_that_cannot_be_opened_is_an_error_not_no_locks() {
    let built = built();
    std::fs::create_dir(built.path().join(SAMPLE_LOCKS)).unwrap();
    let error = apply_locks(built.path()).unwrap_err();
    assert!(
        matches!(&error, Error::Io { path, .. } if *path == built.path().join(SAMPLE_LOCKS)),
        "{error}"
    );
}

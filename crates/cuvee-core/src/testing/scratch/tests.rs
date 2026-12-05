use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{remove, root, sweep, tempdir};
use crate::dmg::Attached;
use crate::dmg::testing::{make_image, mounts_under};

/// A process id no process can have: macOS's highest is 99999.
const ENDED: u32 = 100_000;

fn own() -> u32 {
    std::process::id()
}

/// A folder `name` in `root` holding a file, as a stopped test leaves it.
fn leftover(root: &Path, name: &str) -> PathBuf {
    let folder = root.join(name);
    fs::create_dir_all(folder.join("bottle")).unwrap();
    fs::write(folder.join("bottle/cxbottle.conf"), "[Bottle]\n").unwrap();
    folder
}

fn names(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn chmod(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn a_test_s_folder_is_named_after_its_process_in_cuvee_tests() {
    let dir = tempdir();
    let name = dir.path().file_name().unwrap().to_str().unwrap();
    assert!(name.starts_with(&format!("{}-", own())), "{name}");
    assert_eq!(dir.path().parent().unwrap(), root());
    assert_eq!(root().file_name().unwrap(), "cuvee-tests");
    assert_eq!(names(dir.path()), Vec::<String>::new());
}

/// What [`MAKES_A_FOLDER`] prints before the folder it made.
const MADE: &str = "made: ";
/// The test a process of its own runs to make one folder and end.
const MAKES_A_FOLDER: &str = "testing::scratch::tests::makes_a_folder_and_ends";

#[test]
#[ignore = "a_process_whose_tests_end_leaves_nothing runs it in a process of its own"]
fn makes_a_folder_and_ends() {
    let dir = tempdir();
    println!("{MADE}{}", dir.path().display());
}

#[test]
fn a_process_whose_tests_end_leaves_nothing() {
    // This process sweeps now, before the child runs, so whatever the
    // child leaves is still there to be seen.
    let root = root();
    let test = std::env::current_exe().unwrap();
    let child = Command::new(test)
        .args(["--exact", MAKES_A_FOLDER, "--ignored", "--nocapture"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let made = stdout
        .lines()
        .find_map(|line| line.strip_prefix(MADE))
        .unwrap_or_else(|| panic!("the test made no folder: {stdout}"));
    // The child's folders are where this one looks for what it left.
    assert!(Path::new(made).starts_with(root), "{made}");
    let left: Vec<String> = names(root)
        .into_iter()
        .filter(|name| name.starts_with(&format!("{pid}-")))
        .collect();
    assert_eq!(left, Vec::<String>::new(), "left by process {pid}");
}

#[test]
fn an_ended_process_s_folders_go_whether_empty_or_not() {
    let root = tempdir();
    leftover(root.path(), &format!("{ENDED}-stopped"));
    fs::create_dir(root.path().join(format!("{ENDED}-passed"))).unwrap();
    sweep(root.path(), own());
    assert_eq!(names(root.path()), Vec::<String>::new());
}

#[test]
fn a_running_process_s_folder_stays_whoever_runs_it() {
    let root = tempdir();
    let mut child = Command::new("/bin/sleep").arg("60").spawn().unwrap();
    let mine = format!("{}-running", child.id());
    leftover(root.path(), &mine);
    // launchd, pid 1, runs as root: kill answers EPERM, not ESRCH.
    leftover(root.path(), "1-another-user");
    sweep(root.path(), own());
    let left = names(root.path());
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(left, ["1-another-user".to_string(), mine]);
}

#[test]
fn an_earlier_process_with_this_process_s_id_is_cleared() {
    let root = tempdir();
    leftover(root.path(), &format!("{}-earlier", own()));
    sweep(root.path(), own());
    assert_eq!(names(root.path()), Vec::<String>::new());
}

#[test]
fn folders_not_named_after_a_process_stay() {
    let root = tempdir();
    // Sorted, as `names` lists them.
    let others = [
        "+5-plus",
        "-1",
        ".tmpAbC123",
        "0-no-process",
        "100000",
        "99999999999-too-big",
        "abc-1",
        "cuvee-other",
    ];
    for name in others {
        leftover(root.path(), name);
    }
    sweep(root.path(), own());
    assert_eq!(names(root.path()), others);
}

#[test]
fn a_missing_root_is_nothing_to_sweep() {
    let dir = tempdir();
    let root = dir.path().join("absent");
    sweep(&root, own());
    assert!(!root.exists());
}

#[test]
fn an_image_left_mounted_is_detached_before_its_folder_goes() {
    let dir = tempdir();
    let image = make_image(dir.path(), "Leftover", |source| {
        fs::write(source.join("data"), "made up").unwrap();
    });
    let root = dir.path().join("root");
    let folder = leftover(&root, &format!("{ENDED}-stopped"));
    let attached = Attached::attach(&image, &folder.join("mounts")).unwrap();
    // A stopped test never detaches: its process ends before any drop.
    std::mem::forget(attached);
    assert_eq!(mounts_under(&root).len(), 1);
    sweep(&root, own());
    assert_eq!(mounts_under(&root), Vec::<PathBuf>::new());
    assert_eq!(names(&root), Vec::<String>::new());
}

#[test]
fn a_read_only_leftover_is_made_writable_and_goes() {
    let root = tempdir();
    let folder = leftover(root.path(), &format!("{ENDED}-read-only"));
    chmod(&folder.join("bottle/cxbottle.conf"), 0o444);
    chmod(&folder.join("bottle"), 0o555);
    // macOS 15 refuses to rename a folder its owner cannot write; macOS 27
    // renames it, so only an older macOS, such as CI's, fails here without
    // the unlock before the claim.
    chmod(&folder, 0o500);
    sweep(root.path(), own());
    assert_eq!(names(root.path()), Vec::<String>::new());
}

/// Sets the user immutable flag on `path`, as `chflags uchg` does.
fn lock(path: &Path) {
    let status = Command::new("/usr/bin/chflags")
        .arg("uchg")
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn an_immutable_file_in_a_leftover_is_unlocked_and_goes() {
    let root = tempdir();
    let folder = leftover(root.path(), &format!("{ENDED}-locked"));
    lock(&folder.join("bottle/cxbottle.conf"));
    sweep(root.path(), own());
    assert_eq!(names(root.path()), Vec::<String>::new());
}

#[test]
fn an_immutable_leftover_folder_is_unlocked_before_it_is_claimed() {
    let root = tempdir();
    let folder = leftover(root.path(), &format!("{ENDED}-locked"));
    // An immutable folder cannot be renamed, on any macOS.
    lock(&folder);
    sweep(root.path(), own());
    assert_eq!(names(root.path()), Vec::<String>::new());
}

#[test]
fn a_folder_another_sweep_already_took_is_left_to_it() {
    let root = tempdir();
    remove(
        root.path(),
        &root.path().join(format!("{ENDED}-taken")),
        own(),
    );
    assert_eq!(names(root.path()), Vec::<String>::new());
}

#[test]
fn a_leftover_that_cannot_go_fails_saying_how_to_clear_it() {
    let root = tempdir();
    let folder = leftover(root.path(), &format!("{ENDED}-stuck"));
    // Without write permission on the root, nothing in it can be renamed.
    chmod(root.path(), 0o555);
    let failure = catch_unwind(AssertUnwindSafe(|| sweep(root.path(), own())));
    chmod(root.path(), 0o755);
    let message = *failure.unwrap_err().downcast::<String>().unwrap();
    for part in [
        format!("test leftovers in {} cannot be removed", folder.display()),
        "Permission denied".to_string(),
        "hdiutil detach -force <mount>".to_string(),
        format!("chflags -R nouchg {}", folder.display()),
        format!("rm -rf {}", folder.display()),
    ] {
        assert!(message.contains(&part), "{part:?} not in {message:?}");
    }
    assert!(folder.exists());
}

#[test]
fn a_root_that_cannot_be_read_fails_saying_how_to_clear_it() {
    let dir = tempdir();
    let root = dir.path().join("root");
    leftover(&root, &format!("{ENDED}-stopped"));
    chmod(&root, 0o300);
    let failure = catch_unwind(AssertUnwindSafe(|| sweep(&root, own())));
    chmod(&root, 0o755);
    let message = *failure.unwrap_err().downcast::<String>().unwrap();
    let expected = format!("test leftovers in {} cannot be removed", root.display());
    assert!(message.contains(&expected), "{message}");
}

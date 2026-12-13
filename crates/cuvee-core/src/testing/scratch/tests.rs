use std::cell::Cell;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output};
use std::time::{Duration, UNIX_EPOCH};

use super::{SHARED, build_key, remove, root, shared, shared_in, sweep, sweep_with, tempdir};
use rustix::process::Pid;

use crate::dmg::Attached;
use crate::dmg::testing::{make_image, mounts_under, volumes_under};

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
    // What an ended run shared.
    leftover(root.path(), &format!("{ENDED}-{SHARED}"));
    sweep(root.path(), own());
    assert_eq!(names(root.path()), Vec::<String>::new());
}

/// A `make` for [`shared_in`] that writes `bytes` and counts its calls in
/// `made`.
fn writes<'a>(made: &'a Cell<u32>, bytes: &'static [u8]) -> impl FnOnce(&Path) + 'a {
    move |path| {
        made.set(made.get() + 1);
        fs::write(path, bytes).unwrap();
    }
}

#[test]
fn a_shared_file_is_made_once_per_build_and_read_after() {
    let dir = tempdir();
    let folder = dir.path().join("run");
    let made = Cell::new(0);
    assert_eq!(
        shared_in(&folder, "one", "f", writes(&made, b"first")),
        b"first"
    );
    assert_eq!(
        shared_in(&folder, "one", "f", writes(&made, b"again")),
        b"first"
    );
    assert_eq!(made.get(), 1);
    // Another build of the binary makes its own.
    assert_eq!(
        shared_in(&folder, "two", "f", writes(&made, b"other")),
        b"other"
    );
    assert_eq!(made.get(), 2);
    assert_eq!(names(&folder), ["one-f", "two-f"]);
}

#[test]
fn a_file_whose_making_fails_is_not_shared() {
    let dir = tempdir();
    let folder = dir.path().join("run");
    let failed = catch_unwind(AssertUnwindSafe(|| {
        shared_in(&folder, "one", "f", |path| {
            fs::write(path, b"half").unwrap();
            panic!("hdiutil failed");
        })
    }));
    assert!(failed.is_err());
    assert!(!folder.join("one-f").exists());
    let made = Cell::new(0);
    assert_eq!(
        shared_in(&folder, "one", "f", writes(&made, b"whole")),
        b"whole"
    );
    assert_eq!(made.get(), 1);
}

#[test]
fn a_shared_file_that_cannot_be_read_fails_naming_it() {
    let dir = tempdir();
    let folder = dir.path().join("run");
    let file = folder.join("one-f");
    fs::create_dir_all(&file).unwrap();
    let made = Cell::new(0);
    let failed = catch_unwind(AssertUnwindSafe(|| {
        shared_in(&folder, "one", "f", writes(&made, b"made"))
    }));
    let message = *failed.unwrap_err().downcast::<String>().unwrap();
    assert!(
        message.starts_with(&file.display().to_string()),
        "{message}"
    );
    assert_eq!(made.get(), 0);
}

#[test]
fn a_binary_linked_again_has_another_key() {
    let dir = tempdir();
    let binary = dir.path().join("cuvee_core-1");
    fs::write(&binary, b"build").unwrap();
    let linked = |secs: u64| {
        let file = fs::File::options().write(true).open(&binary).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(secs))
            .unwrap();
    };
    linked(1);
    assert_eq!(build_key(&binary), "cuvee_core-1-5-1000000000");
    // The same size, linked a second later.
    linked(2);
    assert_eq!(build_key(&binary), "cuvee_core-1-5-2000000000");
    // Another size at the same time.
    fs::write(&binary, b"build 2").unwrap();
    linked(2);
    assert_eq!(build_key(&binary), "cuvee_core-1-7-2000000000");
    // Another binary of the run, the same in all else.
    let other = dir.path().join("cuvee_ffi-1");
    fs::copy(&binary, &other).unwrap();
    let file = fs::File::options().write(true).open(&other).unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_secs(2))
        .unwrap();
    assert_eq!(build_key(&other), "cuvee_ffi-1-7-2000000000");
}

/// What [`SHARES_A_FILE`] shares.
const PROBE: &[u8] = b"probe";
/// The test a process of its own runs to share a file and end.
const SHARES_A_FILE: &str = "testing::scratch::tests::shares_a_file_and_ends";

#[test]
#[ignore = "a_test_s_shared_file_is_in_its_runner_s_folder runs it in a process of its own"]
fn shares_a_file_and_ends() {
    assert_eq!(
        shared("probe", |path| fs::write(path, PROBE).unwrap()),
        PROBE
    );
}

#[test]
fn a_test_s_shared_file_is_in_its_runner_s_folder() {
    let root = root();
    let test = std::env::current_exe().unwrap();
    // This process runs the child test, as nextest runs each test.
    let output = Command::new(&test)
        .args(["--exact", SHARES_A_FILE, "--ignored"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let folder = root.join(format!("{}-{SHARED}", own()));
    let file = folder.join(format!("{}-probe", build_key(&test)));
    let read = fs::read(&file);
    fs::remove_dir_all(&folder).unwrap();
    assert_eq!(read.unwrap(), PROBE);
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
fn an_earlier_process_s_folder_with_this_process_s_id_waits_for_it() {
    let root = tempdir();
    let earlier = format!("{}-earlier", own());
    leftover(root.path(), &earlier);
    sweep(root.path(), own());
    assert_eq!(names(root.path()), [earlier]);
}

/// A check that says every process is there, and one that says none is.
fn there(_: Pid) -> bool {
    true
}
fn gone(_: Pid) -> bool {
    false
}

#[test]
fn an_ended_process_s_folder_goes_only_when_both_checks_say_it_ended() {
    let root = tempdir();
    let name = format!("{ENDED}-stopped");
    leftover(root.path(), &name);
    for (runs, is) in [
        (there as fn(Pid) -> bool, gone as fn(Pid) -> bool),
        (gone, there),
    ] {
        sweep_with(root.path(), own(), runs, is);
        assert_eq!(names(root.path()), std::slice::from_ref(&name));
    }
    sweep_with(root.path(), own(), gone, gone);
    assert_eq!(names(root.path()), Vec::<String>::new());
}

/// The sample disks' build lock is a plain file in the folder the sweep
/// of sample folders reads: a plain file named after an ended process would
/// fail that sweep, and this one must not.
#[test]
fn the_sample_disks_build_lock_stays_through_a_sweep() {
    let root = tempdir();
    fs::write(root.path().join(crate::testing::sample::BUILD_LOCK), "").unwrap();
    leftover(root.path(), &format!("{ENDED}-stopped"));
    sweep_with(root.path(), own(), gone, gone);
    assert_eq!(names(root.path()), [crate::testing::sample::BUILD_LOCK]);
}

/// Every checkout builds its sample disks in the one folder, so the lock
/// that keeps two builds apart is there too.
#[test]
fn the_sample_disks_build_lock_is_among_the_disks() {
    assert_eq!(
        crate::testing::sample::build_lock(),
        crate::paths::sample_disks().join(crate::testing::sample::BUILD_LOCK)
    );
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
fn an_image_left_mounted_in_a_folder_renamed_since_is_detached() {
    let dir = tempdir();
    let image = make_image(dir.path(), "Leftover", |source| {
        fs::write(source.join("data"), "made up").unwrap();
    });
    let root = dir.path().join("root");
    let folder = leftover(&root, &format!("{ENDED}-stopped"));
    let attached = Attached::attach(&image, &folder.join("mounts")).unwrap();
    std::mem::forget(attached);
    // An earlier sweep that could not detach it claimed the folder anyway;
    // Disk tools cannot unmount a volume whose mount point has moved.
    let claimed = root.join(format!("{ENDED}-removing-{ENDED}-stopped"));
    fs::rename(&folder, &claimed).unwrap();
    let [volume] = volumes_under(&root).try_into().unwrap();
    sweep(&root, own());
    assert_eq!(mounts_under(&root), Vec::<PathBuf>::new());
    assert_ejected(&image, &volume.device);
    assert_eq!(names(&root), Vec::<String>::new());
}

/// macOS's tool that prints the I/O Registry, where the kernel keeps each
/// attached disk image above the disks it provides.
const IOREG: &str = "/usr/sbin/ioreg";
/// How many times one class's entries are read before ioreg's failure is
/// believed. ioreg exits 1, "can't obtain child.", when an entry goes away
/// while it walks the registry, as a parallel test's image does when it is
/// detached. With six images attaching and detaching around it, about one
/// walk in 600 failed that way, so failing every time means something else
/// is wrong.
const IOREG_ATTEMPTS: usize = 5;
/// The registry classes of an attached disk image, each with the property
/// naming its file: hdiutil's, and the one an image the Finder attached
/// shows as, whose property is a `file://` URL.
const IMAGE_CLASSES: [(&str, &str); 2] = [
    ("IOHDIXHDDriveOutKernel", "image-path"),
    ("AppleDiskImageDevice", "DiskImageURL"),
];
/// The registry properties of a disk's BSD name, such as `disk4s2`, and of
/// an entry's children.
const BSD_NAME: &str = "BSD Name";
const CHILDREN: &str = "IORegistryEntryChildren";
/// How a registry entry's URL to a file starts.
const FILE_URL: &str = "file://";

/// Asserts that `image` was ejected, not only unmounted: it no longer
/// holds `device`. macOS gives a freed disk number to the next image
/// attached anywhere on the Mac, a parallel test's say, so the node may be
/// back, held by another image. The registry is read rather than
/// `hdiutil info`, which leaves out images while another is being attached
/// or detached.
fn assert_ejected(image: &Path, device: &Path) {
    let image = image.canonicalize().unwrap();
    if !device.exists() {
        return;
    }
    match image_holding(device) {
        Some(holder) => assert_ne!(
            holder,
            image,
            "{} still holds {}",
            image.display(),
            device.display()
        ),
        // Freed again since it was seen, or held by no disk image at all.
        None => assert!(!device.exists(), "no disk image holds {}", device.display()),
    }
}

/// The file of the disk image that provides `device`, such as
/// `/dev/disk4s2`, as the I/O Registry names it; `None` when no attached
/// image provides it.
fn image_holding(device: &Path) -> Option<PathBuf> {
    let name = device.file_name()?.to_str()?;
    IMAGE_CLASSES.iter().find_map(|(class, key)| {
        let entries = registry(|| {
            Command::new(IOREG)
                .args(["-a", "-l", "-r", "-c", class])
                .output()
        });
        // No image of the class: ioreg prints nothing.
        if entries.is_empty() {
            return None;
        }
        let images = plist::Value::from_reader_xml(entries.as_slice()).unwrap();
        images
            .as_array()?
            .iter()
            .filter_map(plist::Value::as_dictionary)
            .find(|image| provides(image, name))
            .and_then(|image| image_file(image.get(key)?))
    })
}

/// What the first successful run of `ioreg` prints, each failed one run
/// again up to [`IOREG_ATTEMPTS`] times; panics with the last failure's
/// stderr when none succeeds.
fn registry(mut ioreg: impl FnMut() -> std::io::Result<Output>) -> Vec<u8> {
    let mut failed = None;
    for _ in 0..IOREG_ATTEMPTS {
        let output = ioreg().unwrap();
        if output.status.success() {
            return output.stdout;
        }
        failed = Some(output);
    }
    let failed = failed.unwrap();
    panic!(
        "{IOREG} failed {IOREG_ATTEMPTS} times, last with {}: {}",
        failed.status,
        String::from_utf8_lossy(&failed.stderr).trim()
    )
}

/// Whether the registry entry `entry`, or one below it, is the disk whose
/// BSD name is `name`.
fn provides(entry: &plist::Dictionary, name: &str) -> bool {
    entry.get(BSD_NAME).and_then(plist::Value::as_string) == Some(name)
        || entry
            .get(CHILDREN)
            .and_then(plist::Value::as_array)
            .is_some_and(|children| {
                children
                    .iter()
                    .filter_map(plist::Value::as_dictionary)
                    .any(|child| provides(child, name))
            })
}

/// An image's file as its registry entry names it: a path as bytes, or a
/// `file://` URL with its bytes percent-encoded.
fn image_file(value: &plist::Value) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let bytes = match value {
        plist::Value::Data(path) => path.clone(),
        plist::Value::String(url) => percent_decoded(url.strip_prefix(FILE_URL)?)?,
        _ => return None,
    };
    Some(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

/// `text` with each `%XX` turned back into its byte.
fn percent_decoded(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        if byte == b'%' {
            let hex = std::str::from_utf8(after.get(..2)?).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            rest = &after[2..];
        } else {
            bytes.push(byte);
            rest = after;
        }
    }
    Some(bytes)
}

#[test]
fn a_disk_image_s_file_is_read_from_its_registry_entry() {
    assert_eq!(
        image_file(&plist::Value::Data(b"/tmp/a b.dmg".to_vec())),
        Some(PathBuf::from("/tmp/a b.dmg"))
    );
    assert_eq!(
        image_file(&plist::Value::String("file:///tmp/a%20b%C3%A9.dmg".into())),
        Some(PathBuf::from("/tmp/a bé.dmg"))
    );
    for broken in ["/tmp/a.dmg", "file:///tmp/a%2", "file:///tmp/a%zz.dmg"] {
        assert_eq!(
            image_file(&plist::Value::String(broken.into())),
            None,
            "{broken}"
        );
    }
    assert_eq!(image_file(&plist::Value::Boolean(true)), None);
}

/// What ioreg prints when an entry goes away while it walks the registry.
const CHILD_GONE: &str = "ioreg: error: can't obtain child.\n";

/// A finished run that exited with `code` and printed `stdout` and `stderr`.
fn ran(code: i32, stdout: &str, stderr: &str) -> std::io::Result<Output> {
    use std::os::unix::process::ExitStatusExt;
    Ok(Output {
        status: ExitStatus::from_raw(code << 8),
        stdout: stdout.into(),
        stderr: stderr.into(),
    })
}

#[test]
fn a_registry_walk_failed_by_an_entry_going_is_walked_again() {
    let mut runs = 0;
    let entries = registry(|| {
        runs += 1;
        if runs == 1 {
            ran(1, "", CHILD_GONE)
        } else {
            ran(0, "<plist/>", "")
        }
    });
    assert_eq!(entries, b"<plist/>");
    assert_eq!(runs, 2);
}

#[test]
fn a_registry_walk_that_keeps_failing_says_what_ioreg_said() {
    let mut runs = 0;
    let failure = catch_unwind(AssertUnwindSafe(|| {
        registry(|| {
            runs += 1;
            ran(1, "", CHILD_GONE)
        })
    }))
    .unwrap_err();
    let message = failure.downcast_ref::<String>().unwrap();
    assert!(
        message.ends_with("last with exit status: 1: ioreg: error: can't obtain child."),
        "{message}"
    );
    assert_eq!(runs, IOREG_ATTEMPTS);
}

#[test]
fn an_attached_image_is_found_holding_its_disks_and_a_detached_one_is_not() {
    let dir = tempdir();
    let image = make_image(dir.path(), "Held", |source| {
        fs::write(source.join("data"), "made up").unwrap();
    });
    let attached = Attached::attach(&image, &dir.path().join("mounts")).unwrap();
    let [volume] = volumes_under(dir.path()).try_into().unwrap();
    assert_eq!(
        image_holding(&volume.device),
        Some(image.canonicalize().unwrap())
    );
    let whole = PathBuf::from(volume.device.to_str().unwrap().rsplit_once('s').unwrap().0);
    assert_eq!(image_holding(&whole), Some(image.canonicalize().unwrap()));
    attached.detach().unwrap();
    assert_ne!(
        image_holding(&volume.device),
        Some(image.canonicalize().unwrap())
    );
    assert_eq!(image_holding(Path::new("/dev/no-such-disk")), None);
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
        "`umount -f <mount>` and `diskutil eject <device>`".to_string(),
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

use super::*;
use crate::testing::tempdir;
use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;

#[test]
fn replacement_keeps_the_mode_of_the_replaced_file() {
    let dir = tempdir();
    let path = dir.path().join("lib.so");
    fs::write(&path, b"old").unwrap();
    fs::set_permissions(&path, Permissions::from_mode(0o751)).unwrap();
    write_atomically(&path, b"new", None).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"new");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o751
    );
    assert!(!temp_path(&path).exists());
}

#[test]
fn a_note_is_written_whole_into_a_folder_made_for_it() {
    let dir = tempdir();
    let path = dir.path().join("keep/notes/record");
    write_note(&path, b"one\n").unwrap();
    write_note(&path, b"two\n").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"two\n");
    fs::write(dir.path().join("file"), b"").unwrap();
    let error = write_note(&dir.path().join("file/record"), b"").unwrap_err();
    assert!(error.contains("could not be created"), "{error}");
}

#[test]
fn removing_a_file_that_is_gone_is_not_an_error_but_any_other_failure_is() {
    let dir = tempdir();
    let path = dir.path().join("marker");
    fs::write(&path, b"").unwrap();
    remove_if_present(&path).unwrap();
    assert!(!path.exists());
    remove_if_present(&path).unwrap();
    let error = remove_if_present(dir.path()).unwrap_err();
    assert!(error.contains("could not be removed"), "{error}");
    assert!(dir.path().exists());
}

#[test]
fn copy_creates_folders_and_keeps_the_source_mode() {
    let dir = tempdir();
    let from = dir.path().join("a");
    fs::write(&from, b"bytes").unwrap();
    fs::set_permissions(&from, Permissions::from_mode(0o755)).unwrap();
    let to = dir.path().join("x/y/a");
    copy_atomically(&from, &to).unwrap();
    assert_eq!(fs::read(&to).unwrap(), b"bytes");
    assert_eq!(
        fs::metadata(&to).unwrap().permissions().mode() & 0o777,
        0o755
    );
}

/// A sample disk this process's writes are kept in, and a folder outside
/// it. Each test runs in its own process, so the confinement it sets ends
/// with it.
fn confined() -> (tempfile::TempDir, tempfile::TempDir) {
    let disk = crate::testing::sample_tempdir();
    let outside = tempdir();
    confine_to(&disk.path().canonicalize().unwrap()).unwrap();
    (disk, outside)
}

fn refused<T: std::fmt::Debug>(result: std::io::Result<T>) -> String {
    let error = result.unwrap_err();
    assert_eq!(
        error.kind(),
        std::io::ErrorKind::PermissionDenied,
        "{error}"
    );
    error.to_string()
}

#[test]
fn with_no_sample_disk_every_write_is_let_through() {
    let dir = tempdir();
    assert_eq!(confined_to(), None);
    may_write(Path::new("/")).unwrap();
    fs::write(dir.path().join("file"), b"x").unwrap();
    codesign_sign(Path::new("/"), None).unwrap();
    command_ending_processes("/bin/kill").unwrap();
}

#[test]
fn a_write_inside_the_disk_goes_ahead() {
    let (disk, _) = confined();
    let file = disk.path().join("home/Bottles/a/cxbottle.conf");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, b"x").unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"x");
}

#[test]
fn a_write_outside_the_disk_is_refused_and_nothing_is_written() {
    let (disk, outside) = confined();
    let file = outside.path().join("file");
    let why = refused(fs::write(&file, b"x"));
    assert!(why.contains("is outside the sample disk"), "{why}");
    assert!(why.contains(&disk.path().canonicalize().unwrap().display().to_string()));
    assert!(!file.exists());
}

#[test]
fn a_write_through_a_link_in_the_disk_to_a_folder_outside_is_refused() {
    let (disk, outside) = confined();
    let windows = disk.path().join("home/Bottles/Games/drive_c/windows");
    std::fs::create_dir_all(&windows).unwrap();
    std::os::unix::fs::symlink(outside.path(), windows.join("system32")).unwrap();
    let nvapi = windows.join("system32/nvapi64.dll");
    refused(fs::write(&nvapi, b"x"));
    refused(fs::create_dir_all(windows.join("system32/new/deeper")));
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[test]
fn a_link_in_the_disk_leading_to_nothing_outside_it_takes_no_write() {
    let (disk, outside) = confined();
    let target = outside.path().join("escaped");
    let link = disk.path().join("link");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let inside = disk.path().join("inside");
    std::fs::write(&inside, b"in").unwrap();
    refused(may_write(&link));
    refused(fs::write(&link, b"x"));
    refused(fs::create(&link));
    refused(fs::open_with(&link, |o| o.write(true).create(true)));
    refused(fs::copy(&inside, &link));
    assert!(!target.exists());
}

#[test]
fn a_temporary_name_leading_out_of_the_disk_takes_no_atomic_write() {
    let (disk, outside) = confined();
    let file = disk.path().join("record");
    let target = outside.path().join("escaped");
    std::os::unix::fs::symlink(&target, temp_path(&file)).unwrap();
    assert!(write_atomically(&file, b"x", None).is_err());
    assert!(!target.exists());
}

#[test]
fn a_link_in_the_disk_leading_to_nothing_yet_inside_it_is_checked_where_it_leads() {
    let (disk, _) = confined();
    let link = disk.path().join("link");
    std::os::unix::fs::symlink(disk.path().join("later/file"), &link).unwrap();
    may_write(&link).unwrap();
}

#[test]
fn a_loop_of_links_in_the_disk_takes_no_write() {
    let (disk, _) = confined();
    let (a, b) = (disk.path().join("a"), disk.path().join("b"));
    std::os::unix::fs::symlink(&b, &a).unwrap();
    std::os::unix::fs::symlink(&a, &b).unwrap();
    refused(may_write(&a));
}

/// What a link put in place between the check and the write meets: on a
/// disk no write follows a link at its last name, even one the check let
/// through because it leads inside.
#[test]
fn on_a_disk_no_write_follows_a_link_at_its_last_name() {
    let (disk, _) = confined();
    let real = disk.path().join("real");
    std::fs::write(&real, b"in").unwrap();
    let link = disk.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    may_write(&link).unwrap();
    assert!(fs::write(&link, b"x").is_err());
    assert!(fs::create(&link).is_err());
    assert!(fs::open_with(&link, |o| o.write(true)).is_err());
    assert!(fs::copy(&real, &link).is_err());
    assert_eq!(std::fs::read(&real).unwrap(), b"in");
}

#[test]
fn off_a_disk_a_write_through_a_link_goes_ahead_as_ever() {
    let dir = tempdir();
    let (real, source) = (dir.path().join("real"), dir.path().join("source"));
    std::fs::write(&real, b"in").unwrap();
    std::fs::write(&source, b"copied").unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    fs::write(&link, b"x").unwrap();
    assert_eq!(std::fs::read(&real).unwrap(), b"x");
    fs::copy(&source, &link).unwrap();
    assert_eq!(std::fs::read(&real).unwrap(), b"copied");
}

#[test]
fn a_path_climbing_out_of_the_disk_is_refused() {
    let (disk, outside) = confined();
    let name = outside.path().file_name().unwrap();
    let climbing = disk
        .path()
        .join("home/../../..")
        .join(outside.path().parent().unwrap().file_name().unwrap())
        .join(name)
        .join("file");
    refused(fs::write(&climbing, b"x"));
    refused(fs::write(disk.path().join("missing/../../file"), b"x"));
}

#[test]
fn the_disk_is_named_once_and_never_changed() {
    let (disk, outside) = confined();
    let root = disk.path().canonicalize().unwrap();
    assert_eq!(confine_to(outside.path()), Err(root.clone()));
    assert_eq!(confine_to(&root), Ok(()));
    assert_eq!(confined_to(), Some(root.as_path()));
}

#[test]
fn every_way_to_change_a_file_is_refused_outside_the_disk() {
    let (disk, outside) = confined();
    let inside = disk.path().join("inside");
    std::fs::write(&inside, b"in").unwrap();
    let existing = outside.path().join("existing");
    std::fs::write(&existing, b"out").unwrap();
    let dir = outside.path().join("dir");
    std::fs::create_dir(&dir).unwrap();
    let new = outside.path().join("new");
    refused(fs::write(&existing, b"x"));
    refused(fs::create(&existing));
    refused(fs::open_with(&existing, |o| o.append(true)));
    refused(fs::rename(&existing, disk.path().join("taken")));
    refused(fs::rename(&inside, &new));
    refused(fs::copy(&inside, &new));
    refused(fs::hard_link(&inside, &new));
    refused(fs::create_dir(&new));
    refused(fs::create_dir_all(new.join("a")));
    refused(fs::create_dir_with(&new, |b| b.recursive(true)));
    refused(fs::remove_file(&existing));
    refused(fs::remove_dir(&dir));
    refused(fs::remove_dir_all(&dir));
    refused(fs::set_permissions(
        &existing,
        Permissions::from_mode(0o777),
    ));
    refused(codesign_sign(&existing, None));
    assert_eq!(std::fs::read(&existing).unwrap(), b"out");
    assert!(dir.exists() && !new.exists());
    assert_eq!(std::fs::read(&inside).unwrap(), b"in");
}

/// A whole disk as diskutil names one.
const DISK: &str = "disk9";

/// Every program fsx sets up, each with the path it changes as `changed`
/// and any it only reads as `read`.
fn programs(read: &Path, changed: &Path) -> Vec<(&'static str, std::io::Result<Program>)> {
    vec![
        ("codesign_sign", codesign_sign(changed, Some("cuvee.test"))),
        ("ditto_copy", ditto_copy(read, changed)),
        ("ditto_unzip", ditto_unzip(read, changed)),
        ("tar_extract", tar_extract(read, changed)),
        ("hdiutil_attach", hdiutil_attach(read, changed)),
        ("diskutil_eject", diskutil_eject(changed, DISK)),
        (
            "diskutil_unmount_forced",
            diskutil_unmount_forced(changed, DISK),
        ),
    ]
}

#[test]
fn a_program_that_changes_a_path_off_the_disk_is_refused() {
    let (disk, outside) = confined();
    let inside = disk.path().join("inside");
    let out = outside.path().join("out");
    for (program, result) in programs(&inside, &out) {
        let why = refused(result);
        assert!(
            why.contains("is outside the sample disk"),
            "{program}: {why}"
        );
    }
    // What a program only reads may be anywhere, as any read may.
    for (program, result) in programs(&out, &inside) {
        assert!(result.is_ok(), "{program}: {result:?}");
    }
    for verify in [
        codesign_verify(&out),
        codesign_verify_apple(&out),
        codesign_verify_program(&out, "anchor apple"),
    ] {
        verify.unwrap();
    }
}

#[test]
fn a_program_is_handed_only_full_paths() {
    let full = Path::new("/");
    // Relative, a name starting with `-` would be read as an option.
    let option = Path::new("--help");
    let mut results = programs(full, option);
    results.extend(programs(option, full).into_iter().filter(|(program, _)| {
        // codesign_sign and the diskutil programs take only the one path.
        !program.starts_with("codesign") && !program.starts_with("diskutil")
    }));
    results.push(("codesign_verify", codesign_verify(option)));
    results.push(("codesign_verify_apple", codesign_verify_apple(option)));
    results.push((
        "codesign_verify_program",
        codesign_verify_program(option, "anchor apple"),
    ));
    results.push(("diskutil_info", diskutil_info(option)));
    assert_eq!(results.len(), 15);
    for (program, result) in results {
        let error = result.unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput, "{program}");
        assert!(
            error.to_string().contains("--help is not a full path"),
            "{program}: {error}"
        );
    }
}

#[test]
fn diskutil_is_handed_only_a_whole_disk() {
    let mount = Path::new("/");
    for name in [
        "disk",
        "disk9s1",
        "diskX",
        "/dev/disk9",
        "-force",
        "rdisk9",
        "",
    ] {
        for result in [
            diskutil_eject(mount, name),
            diskutil_unmount_forced(mount, name),
        ] {
            let error = result.unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput, "{name}");
            assert_eq!(error.to_string(), format!("{name} is not a whole disk"));
        }
    }
    for name in ["disk0", "disk9", "disk123"] {
        assert!(diskutil_eject(mount, name).is_ok(), "{name}");
        assert!(diskutil_unmount_forced(mount, name).is_ok(), "{name}");
    }
}

#[test]
fn no_process_is_listed_or_ended_while_a_sample_disk_is_named() {
    let _disk = confined();
    let why = refused(command_ending_processes("/bin/kill"));
    assert!(why.contains("no process of this Mac is ended"), "{why}");
    for program in ["/bin/ps", "/usr/sbin/lsof"] {
        let why = refused(command_listing_processes(program));
        assert!(why.contains("no process of this Mac is listed"), "{why}");
    }
    assert_eq!(
        PROCESS_PROGRAMS.load(std::sync::atomic::Ordering::SeqCst),
        0
    );
}

#[test]
fn engine_helpers_report_a_refused_write_as_an_error() {
    let (_, outside) = confined();
    let file = outside.path().join("note");
    let error = write_note(&file, b"x").unwrap_err();
    assert!(error.contains("is outside the sample disk"), "{error}");
    let error = write_atomically(&file, b"x", None).unwrap_err();
    assert!(
        error.to_string().contains("is outside the sample disk"),
        "{error}"
    );
    assert!(remove_if_present(&file).is_err());
    assert!(!file.exists());
}

#[test]
fn only_the_mac_s_own_listers_list_processes() {
    for program in ["/bin/rm", "ps", "/bin/../bin/ps"] {
        let why = refused(command_listing_processes(program));
        assert!(why.contains("not a program that only lists"), "{why}");
    }
    for program in [PS, LSOF] {
        let command = command_listing_processes(program).unwrap();
        assert!(
            command
                .get_envs()
                .any(|(name, value)| name == "LC_ALL" && value.is_some_and(|v| v == "en_US.UTF-8")),
            "{program} escapes letters such as ü without it"
        );
    }
}

#[test]
fn only_the_mac_s_own_signal_sender_ends_processes() {
    for program in ["/bin/rm", "kill"] {
        let why = refused(command_ending_processes(program));
        assert!(why.contains("not the program that ends"), "{why}");
    }
    command_ending_processes(KILL).unwrap();
}

#[test]
fn only_a_program_known_to_read_is_started_to_read() {
    for program in ["/bin/rm", "defaults", "/usr/bin/../../bin/rm"] {
        let why = refused(command_reading(Path::new(program)));
        assert!(why.contains("not a program that only reads"), "{why}");
    }
    command_reading(Path::new(DEFAULTS)).unwrap();
}

#[test]
fn only_cuvee_s_own_check_program_is_run_and_as_the_code_asked_for() {
    let dir = tempdir();
    let program = dir.path().join(METAL_CHECK);
    for (arch, flag) in [(Arch::Intel, "-x86_64"), (Arch::Arm, "-arm64")] {
        let Program(command) = metal_check(&program, arch).unwrap();
        assert_eq!(command.get_program(), ARCH);
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, [OsStr::new(flag), program.as_os_str()]);
    }
    refused(metal_check(Path::new("/bin/rm"), Arch::Arm));
}

#[test]
fn a_test_s_stand_in_reads_only_from_among_the_test_folders() {
    let dir = tempdir();
    let stand_in = dir.path().join("defaults");
    std::fs::write(&stand_in, "#!/bin/sh\n").unwrap();
    command_reading(&stand_in).unwrap();
    // Neither a path through the test folders nor a link in them leads out.
    std::os::unix::fs::symlink("/bin/rm", dir.path().join("rm")).unwrap();
    for program in [
        dir.path().join("../../../../../../../../../../bin/rm"),
        dir.path().join("rm"),
        dir.path().join("missing"),
    ] {
        refused(command_reading(&program));
    }
}

#[test]
fn a_file_s_time_is_set_inside_the_disk_alone() {
    let (disk, outside) = confined();
    let then = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    let inside = disk.path().join("record");
    std::fs::write(&inside, b"").unwrap();
    fs::set_modified(&inside, then).unwrap();
    assert_eq!(
        std::fs::metadata(&inside).unwrap().modified().unwrap(),
        then
    );
    let out = outside.path().join("record");
    std::fs::write(&out, b"").unwrap();
    let before = std::fs::metadata(&out).unwrap().modified().unwrap();
    refused(fs::set_modified(&out, then));
    assert_eq!(std::fs::metadata(&out).unwrap().modified().unwrap(), before);
}

//! Attaching synthetic images made with `hdiutil makehybrid` in a temporary
//! folder. Each test attaches under a mount root of its own.

use std::mem;

use super::testing::{
    DATA_FILE, attach_unchecked, compressed_image, eject as eject_unchecked, make_image,
    mounts_under, run as run_checked, volumes_under,
};
use super::*;
use crate::fsx::{DISKUTIL, HDIUTIL};
use crate::testing::tempdir;

/// An exit status of 1, as hdiutil and diskutil fail with.
fn failed() -> ExitStatus {
    std::os::unix::process::ExitStatusExt::from_raw(1 << 8)
}

/// What `run_checked` panics with when `command` fails.
fn failure_of(command: std::process::Command) -> String {
    let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_checked(command)))
        .unwrap_err();
    failure.downcast_ref::<String>().unwrap().clone()
}

#[test]
fn a_failed_tool_names_each_path_it_was_given_that_is_gone() {
    let dir = tempdir();
    let gone = dir.path().join("gone");
    let deeper = gone.join("deeper").join("file");
    let mut command = std::process::Command::new("/bin/ls");
    command.arg("-d").arg(dir.path()).arg(&deeper);
    let message = failure_of(command);
    assert!(
        message.ends_with(&format!(
            "\nGone when it failed: {}, from {} on.",
            deeper.display(),
            gone.display()
        )),
        "{message}"
    );
}

#[test]
fn a_failed_tool_whose_paths_are_all_there_says_so() {
    let dir = tempdir();
    let mut command = std::process::Command::new("/usr/bin/false");
    command.arg("-d").arg(dir.path());
    let message = failure_of(command);
    assert!(
        message.ends_with("\nEvery path it was given was there when it failed."),
        "{message}"
    );
}

#[test]
fn a_failed_tool_given_no_path_adds_nothing() {
    let message = failure_of(std::process::Command::new("/usr/bin/false"));
    assert!(
        message.ends_with("failed (exit status: 1):  "),
        "{message:?}"
    );
}

/// The note newer hdiutils print on every attach and detach, in its shape.
const NOTE_LINE: &str = "hdiutil: attach: WARNING: hdiutil is deprecated, use diskutil image";

#[test]
fn a_failure_says_what_hdiutil_said_without_the_note_or_blank_lines() {
    let stderr = format!(
        "{NOTE_LINE}\n\n  hdiutil: attach failed - no mountable file systems  \n\nsecond line\n"
    );
    assert_eq!(
        failure(HDIUTIL, stderr.as_bytes(), failed()),
        "hdiutil: attach failed - no mountable file systems second line"
    );
}

#[test]
fn a_failure_with_nothing_but_the_note_gives_the_exit_status() {
    for stderr in [
        format!("{NOTE_LINE}\n"),
        format!("\n{NOTE_LINE}\n\n"),
        String::new(),
    ] {
        assert_eq!(
            failure(HDIUTIL, stderr.as_bytes(), failed()),
            "hdiutil failed (exit status: 1)",
            "{stderr:?}"
        );
    }
    assert_eq!(
        failure(DISKUTIL, b"", failed()),
        "diskutil failed (exit status: 1)"
    );
}

fn note(dir: &Path) {
    fs::write(dir.join("note.txt"), b"made up").unwrap();
}

#[test]
fn an_image_is_attached_read_only_under_the_mount_root_and_detached() {
    let dir = tempdir();
    let image = make_image(dir.path(), "Sample", note);
    let root = dir.path().join("mounts");
    let attached = Attached::attach(&image, &root).unwrap();
    let mount = attached.mount_point().to_path_buf();
    assert!(
        mount.starts_with(root.canonicalize().unwrap()),
        "{}",
        mount.display()
    );
    assert_eq!(fs::read(mount.join("note.txt")).unwrap(), b"made up");
    assert!(fs::write(mount.join("new.txt"), b"x").is_err());
    assert_eq!(mounts_under(&root), [mount.as_path()]);
    // Hidden from the Finder's sidebar and desktop. hdiutil opens no window
    // for an image unless asked to (`-autoopen`), and nothing asks it.
    let options = volumes_under(&root).remove(0).options;
    assert!(options.contains("read-only"), "{options}");
    assert!(options.contains("nobrowse"), "{options}");
    attached.detach().unwrap();
    assert_eq!(mounts_under(&root), Vec::<PathBuf>::new());
    assert!(!mount.exists());
}

#[test]
fn dropping_the_guard_detaches_the_image() {
    let dir = tempdir();
    let image = make_image(dir.path(), "Dropped", note);
    let attached = Attached::attach(&image, &dir.path().join("mounts")).unwrap();
    let mount = attached.mount_point().to_path_buf();
    drop(attached);
    assert_eq!(mounts_under(dir.path()), Vec::<PathBuf>::new());
    assert!(!mount.exists());
}

#[test]
fn an_image_with_a_file_open_in_it_is_still_detached() {
    let dir = tempdir();
    let image = make_image(dir.path(), "Held", note);
    let root = dir.path().join("mounts");
    let attached = Attached::attach(&image, &root).unwrap();
    let mount = attached.mount_point().to_path_buf();
    let held = fs::File::open(mount.join("note.txt")).unwrap();
    attached.detach().unwrap();
    assert_eq!(mounts_under(&root), Vec::<PathBuf>::new());
    assert!(!mount.exists());
    drop(held);
}

#[test]
fn an_image_ejected_elsewhere_is_no_longer_mounted() {
    let dir = tempdir();
    let image = make_image(dir.path(), "Ejected", note);
    let attached = Attached::attach(&image, &dir.path().join("mounts")).unwrap();
    assert!(attached.is_mounted());
    detach(attached.mount_point()).unwrap();
    assert!(!attached.is_mounted());
}

#[test]
fn detaching_an_image_ejected_elsewhere_reports_the_failure() {
    let dir = tempdir();
    let image = make_image(dir.path(), "Ejected", note);
    let attached = Attached::attach(&image, &dir.path().join("mounts")).unwrap();
    let mount = attached.mount_point().to_path_buf();
    detach(&mount).unwrap();
    let error = attached.detach().unwrap_err();
    assert!(
        matches!(&error, DmgError::Detach { mount: path, .. } if path == &mount),
        "{error:?}"
    );
}

#[test]
fn an_image_open_elsewhere_is_refused_as_busy_and_left_open() {
    let dir = tempdir();
    let image = make_image(dir.path(), "Open", note);
    // Stands for the image opened in the Finder before Cuvee attaches it.
    let theirs = Attached::attach(&image, &dir.path().join("theirs")).unwrap();
    let error = Attached::attach(&image, &dir.path().join("ours")).unwrap_err();
    let DmgError::Attach { why, .. } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(why, "hdiutil: attach failed - Resource busy");
    assert_eq!(
        fs::read(theirs.mount_point().join("note.txt")).unwrap(),
        b"made up"
    );
    theirs.detach().unwrap();
}

#[test]
fn a_damaged_image_fails_its_checksum_and_is_not_attached() {
    let dir = tempdir();
    let image = compressed_image(dir.path());
    let mut bytes = fs::read(&image).unwrap();
    let middle = bytes.len() / 3;
    for byte in &mut bytes[middle..middle + 64] {
        *byte ^= 0x5a;
    }
    fs::write(&image, bytes).unwrap();
    // The damage is in a chunk of the file's data, not in the file system
    // or the image's own tables: unchecked, the image mounts and serves
    // other bytes. Only the checksums can tell.
    let unchecked = dir.path().join("unchecked");
    attach_unchecked(&image, &unchecked);
    let served = fs::read(unchecked.join(DATA_FILE));
    eject_unchecked(&unchecked);
    let written = fs::read(dir.path().join("Compressed-source").join(DATA_FILE)).unwrap();
    assert!(served.is_ok_and(|served| served != written));
    let error = Attached::attach(&image, &dir.path().join("mounts")).unwrap_err();
    assert!(
        matches!(&error, DmgError::Attach { image: path, .. } if path == &image),
        "{error:?}"
    );
    assert_eq!(mounts_under(dir.path()), Vec::<PathBuf>::new());
}

#[test]
fn what_hdiutil_cannot_mount_is_refused_with_its_reason() {
    let dir = tempdir();
    let reason = |file: &Path| {
        let error = Attached::attach(file, &dir.path().join("mounts")).unwrap_err();
        assert_eq!(mounts_under(dir.path()), Vec::<PathBuf>::new());
        match error {
            DmgError::Attach { why, .. } => why,
            other => panic!("{other:?}"),
        }
    };
    // hdiutil's own words, without its deprecation warning.
    let text = dir.path().join("not.dmg");
    fs::write(&text, b"<html>Sign in</html>").unwrap();
    assert_eq!(
        reason(&text),
        "hdiutil: attach failed - image not recognized"
    );
    // A disk with no file system on it: hdiutil refuses it itself, before
    // Cuvee counts volumes.
    let blank = dir.path().join("blank.dmg");
    fs::write(&blank, vec![0; 1 << 20]).unwrap();
    assert_eq!(
        reason(&blank),
        "hdiutil: attach failed - no mountable file systems"
    );
    let absent = reason(&dir.path().join("absent.dmg"));
    assert!(absent.starts_with("hdiutil: attach failed"), "{absent}");
}

#[test]
fn a_mount_root_that_cannot_be_made_is_an_io_error() {
    let dir = tempdir();
    let file = dir.path().join("file");
    fs::write(&file, b"").unwrap();
    let error = Attached::attach(&file, &file.join("mounts")).unwrap_err();
    assert!(
        matches!(&error, DmgError::Io { path, .. } if path == &file.join("mounts")),
        "{error:?}"
    );
}

#[test]
fn sweep_detaches_what_a_crash_left_and_clears_empty_folders() {
    let dir = tempdir();
    let image = make_image(dir.path(), "Left", note);
    let root = dir.path().join("mounts");
    let left = Attached::attach(&image, &root).unwrap();
    let mount = left.mount_point().to_path_buf();
    mem::forget(left);
    fs::create_dir(root.join("empty")).unwrap();
    fs::create_dir(root.join("kept")).unwrap();
    fs::write(root.join("kept/file"), b"").unwrap();

    let elsewhere = make_image(dir.path(), "Elsewhere", note);
    let other = Attached::attach(&elsewhere, &dir.path().join("other-root")).unwrap();

    let detached = sweep(&root).unwrap();
    assert_eq!(detached, [mount]);
    assert_eq!(mounts_under(&root), Vec::<PathBuf>::new());
    assert!(!root.join("empty").exists());
    assert!(root.join("kept/file").exists());
    assert_eq!(
        mounts_under(&dir.path().join("other-root")),
        [other.mount_point()]
    );
    other.detach().unwrap();

    assert_eq!(sweep(&root).unwrap(), Vec::<PathBuf>::new());
    assert_eq!(
        sweep(&dir.path().join("never-made")).unwrap(),
        Vec::<PathBuf>::new()
    );
}

#[test]
fn a_mount_root_that_cannot_be_listed_is_an_io_error_in_sweep() {
    let dir = tempdir();
    let file = dir.path().join("file");
    fs::write(&file, b"").unwrap();
    assert!(matches!(sweep(&file), Err(DmgError::Io { .. })));
    // A root under a file cannot even be resolved, which is no "not made
    // yet".
    assert!(matches!(
        sweep(&file.join("mounts")),
        Err(DmgError::Io { .. })
    ));
}

#[test]
fn detaching_what_is_not_attached_fails_and_says_so() {
    let dir = tempdir();
    let nothing = dir.path().join("nothing");
    let error = detach(&nothing).unwrap_err();
    let DmgError::Detach { mount, why } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(mount, &nothing);
    assert_eq!(why, &format!("Could not find disk: {}", nothing.display()));
}

#[test]
fn answers_are_read_for_their_mount_points_and_whole_disks() {
    let answer = |entities: &str| {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>system-entities</key><array>{entities}</array></dict></plist>"#
        )
    };
    let entity = |dev: &str, mount: Option<&str>| {
        let mount = mount
            .map(|m| format!("<key>mount-point</key><string>{m}</string>"))
            .unwrap_or_default();
        format!("<dict><key>dev-entry</key><string>{dev}</string>{mount}</dict>")
    };
    let text = answer(
        &[
            entity("/dev/disk9", None),
            entity("/dev/disk9s1", None),
            entity("/dev/disk10s1", Some("/tmp/m/dmg.x")),
            entity("/dev/disk10", None),
            entity("/dev/disk", None),
            entity("/dev/diskX", None),
            entity("/dev/rdisk3", None),
            entity("disk11", None),
        ]
        .concat(),
    );
    let (mounts, disks) = attached_image(text.as_bytes()).unwrap();
    assert_eq!(mounts, [PathBuf::from("/tmp/m/dmg.x")]);
    assert_eq!(disks, ["disk9", "disk10"]);
    assert_eq!(
        attached_image(answer("").as_bytes()).unwrap(),
        (vec![], vec![])
    );
    assert!(matches!(
        attached_image(b"not a plist"),
        Err(DmgError::Unreadable(_))
    ));
}

#[test]
fn the_disk_ejected_is_the_disk_image_mounted_exactly_there() {
    let mount = Path::new("/tmp/m/dmg.x");
    let answer = |entries: &[(&str, &str)]| {
        let entries: String = entries
            .iter()
            .map(|(key, value)| format!("<key>{key}</key><string>{value}</string>"))
            .collect();
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>{entries}</dict></plist>"#
        )
    };
    let image = [
        ("MountPoint", "/tmp/m/dmg.x"),
        ("BusProtocol", "Disk Image"),
        ("ParentWholeDisk", "disk9"),
    ];
    assert_eq!(
        image_disk(answer(&image).as_bytes(), mount).unwrap(),
        "disk9"
    );
    // diskutil found nothing there: its own words.
    assert_eq!(
        image_disk(
            answer(&[
                ("Error", "true"),
                ("ErrorMessage", "Could not find disk: /tmp/m/dmg.x")
            ])
            .as_bytes(),
            mount
        )
        .unwrap_err(),
        "Could not find disk: /tmp/m/dmg.x"
    );
    // A folder inside a volume, which diskutil answers for that volume.
    let mut inside = image;
    inside[0] = ("MountPoint", "/tmp/m");
    assert_eq!(
        image_disk(answer(&inside).as_bytes(), mount).unwrap_err(),
        "no volume is mounted at /tmp/m/dmg.x"
    );
    let mut internal = image;
    internal[1] = ("BusProtocol", "Apple Fabric");
    assert_eq!(
        image_disk(answer(&internal).as_bytes(), mount).unwrap_err(),
        "/tmp/m/dmg.x is not a disk image's volume"
    );
    assert_eq!(
        image_disk(answer(&image[..2]).as_bytes(), mount).unwrap_err(),
        "diskutil names no disk for /tmp/m/dmg.x"
    );
    let unreadable = image_disk(b"not a plist", mount).unwrap_err();
    assert!(
        unreadable.starts_with("diskutil's answer could not be read"),
        "{unreadable}"
    );
}

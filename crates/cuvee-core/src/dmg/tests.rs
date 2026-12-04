//! Attaching synthetic images made with `hdiutil makehybrid` in a temporary
//! folder. Each test attaches under a mount root of its own.

use std::mem;

use super::testing::{compressed_image, hdiutil_lock, make_image, mounts_under};
use super::*;

/// An exit status of 1, as hdiutil fails with.
fn failed() -> ExitStatus {
    std::os::unix::process::ExitStatusExt::from_raw(1 << 8)
}

/// The note newer hdiutils print on every attach and detach, in its shape.
const NOTE_LINE: &str = "hdiutil: attach: WARNING: hdiutil is deprecated, use diskutil image";

#[test]
fn a_failure_says_what_hdiutil_said_without_the_note_or_blank_lines() {
    let stderr = format!(
        "{NOTE_LINE}\n\n  hdiutil: attach failed - no mountable file systems  \n\nsecond line\n"
    );
    assert_eq!(
        failure(stderr.as_bytes(), failed()),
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
            failure(stderr.as_bytes(), failed()),
            "hdiutil failed (exit status: 1)",
            "{stderr:?}"
        );
    }
}

fn note(dir: &Path) {
    fs::write(dir.join("note.txt"), b"made up").unwrap();
}

#[test]
fn an_image_is_attached_read_only_under_the_mount_root_and_detached() {
    let _hdiutil = hdiutil_lock();
    let dir = tempfile::tempdir().unwrap();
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
    attached.detach().unwrap();
    assert_eq!(mounts_under(&root), Vec::<PathBuf>::new());
    assert!(!mount.exists());
}

#[test]
fn dropping_the_guard_detaches_the_image() {
    let _hdiutil = hdiutil_lock();
    let dir = tempfile::tempdir().unwrap();
    let image = make_image(dir.path(), "Dropped", note);
    let attached = Attached::attach(&image, &dir.path().join("mounts")).unwrap();
    let mount = attached.mount_point().to_path_buf();
    drop(attached);
    assert_eq!(mounts_under(dir.path()), Vec::<PathBuf>::new());
    assert!(!mount.exists());
}

#[test]
fn detaching_an_image_ejected_elsewhere_reports_the_failure() {
    let _hdiutil = hdiutil_lock();
    let dir = tempfile::tempdir().unwrap();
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
    let _hdiutil = hdiutil_lock();
    let dir = tempfile::tempdir().unwrap();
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
    let _hdiutil = hdiutil_lock();
    let dir = tempfile::tempdir().unwrap();
    let image = compressed_image(dir.path());
    let mut bytes = fs::read(&image).unwrap();
    let middle = bytes.len() / 3;
    for byte in &mut bytes[middle..middle + 64] {
        *byte ^= 0x5a;
    }
    fs::write(&image, bytes).unwrap();
    let error = Attached::attach(&image, &dir.path().join("mounts")).unwrap_err();
    assert!(
        matches!(&error, DmgError::Attach { image: path, .. } if path == &image),
        "{error:?}"
    );
    assert_eq!(mounts_under(dir.path()), Vec::<PathBuf>::new());
}

#[test]
fn what_hdiutil_cannot_mount_is_refused_with_its_reason() {
    let _hdiutil = hdiutil_lock();
    let dir = tempfile::tempdir().unwrap();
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
    let dir = tempfile::tempdir().unwrap();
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
    let _hdiutil = hdiutil_lock();
    let dir = tempfile::tempdir().unwrap();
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
    let _hdiutil = hdiutil_lock();
    let dir = tempfile::tempdir().unwrap();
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
    let _hdiutil = hdiutil_lock();
    let dir = tempfile::tempdir().unwrap();
    let error = detach(&dir.path().join("nothing")).unwrap_err();
    assert!(
        matches!(&error, DmgError::Detach { mount, .. } if mount == &dir.path().join("nothing"))
    );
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
        ]
        .concat(),
    );
    let (mounts, disks) = attached_image(text.as_bytes()).unwrap();
    assert_eq!(mounts, [PathBuf::from("/tmp/m/dmg.x")]);
    assert_eq!(
        disks,
        [PathBuf::from("/dev/disk9"), PathBuf::from("/dev/disk10")]
    );
    assert_eq!(
        attached_image(answer("").as_bytes()).unwrap(),
        (vec![], vec![])
    );
    assert!(matches!(
        attached_image(b"not a plist"),
        Err(DmgError::Unreadable(_))
    ));
}

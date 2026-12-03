//! App Management: which bundle a path is in, which refusals it explains,
//! and the write a job tries first. macOS's own refusal cannot be made in a
//! test, so it is stood in for by a write that fails with EPERM.

use super::*;
use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use tempfile::TempDir;

fn eperm(_: &Path) -> io::Result<()> {
    Err(io::Error::from_raw_os_error(
        rustix::io::Errno::PERM.raw_os_error(),
    ))
}

fn eacces(_: &Path) -> io::Result<()> {
    Err(io::Error::from_raw_os_error(
        rustix::io::Errno::ACCESS.raw_os_error(),
    ))
}

/// Sets or clears the owner's immutable flag on `path`.
fn lock(path: &Path, locked: bool) {
    let flag = if locked { "uchg" } else { "nouchg" };
    let status = Command::new("chflags")
        .arg(flag)
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn a_path_in_a_bundle_belongs_to_the_outermost_app() {
    let file = Path::new("/Applications/CrossOver.app/Contents/Helpers/Wine.app/Contents/lib/x.so");
    assert_eq!(
        bundle_of(file),
        Some(PathBuf::from("/Applications/CrossOver.app"))
    );
    assert_eq!(
        bundle_of(Path::new("/Applications/CrossOver.app")),
        Some(PathBuf::from("/Applications/CrossOver.app"))
    );
}

#[test]
fn a_path_outside_any_bundle_has_none() {
    assert_eq!(
        bundle_of(Path::new(
            "/Users/me/Library/Application Support/Yaagl OS/wine"
        )),
        None
    );
    assert_eq!(
        bundle_of(Path::new("/Applications/notes.application/x")),
        None
    );
}

#[test]
fn eperm_in_a_bundle_is_app_management() {
    let dir = TempDir::new().unwrap();
    let lib = dir.path().join("CrossOver.app/Contents/lib");
    fs::create_dir_all(&lib).unwrap();
    assert_eq!(
        refusing_bundle(&lib, true),
        Some(dir.path().join("CrossOver.app"))
    );
}

#[test]
fn another_refusal_in_a_bundle_is_not() {
    let dir = TempDir::new().unwrap();
    let lib = dir.path().join("CrossOver.app/Contents/lib");
    fs::create_dir_all(&lib).unwrap();
    assert_eq!(refusing_bundle(&lib, false), None);
}

#[test]
fn eperm_outside_a_bundle_is_not() {
    let dir = TempDir::new().unwrap();
    assert_eq!(refusing_bundle(dir.path(), true), None);
}

#[test]
fn a_locked_file_in_a_bundle_is_not() {
    let dir = TempDir::new().unwrap();
    let lib = dir.path().join("CrossOver.app/Contents/lib");
    fs::create_dir_all(&lib).unwrap();
    lock(&lib, true);
    let found = refusing_bundle(&lib, true);
    lock(&lib, false);
    assert_eq!(found, None);
}

/// The owner's hidden flag (`chflags hidden`): a flag that locks nothing.
const UF_HIDDEN: u32 = 0x0000_8000;

#[test]
fn either_immutable_flag_alone_locks_a_file() {
    assert!(locked_by(libc_flags::UF_IMMUTABLE));
    // Only root can set it, so it is tested on the flags alone.
    assert!(locked_by(libc_flags::SF_IMMUTABLE));
    assert!(locked_by(libc_flags::UF_IMMUTABLE | UF_HIDDEN));
}

#[test]
fn other_flags_lock_nothing() {
    assert!(!locked_by(0));
    assert!(!locked_by(UF_HIDDEN));
}

#[test]
fn a_refused_write_blocks_its_bundle_once() {
    let dir = TempDir::new().unwrap();
    let crossover = dir.path().join("CrossOver.app");
    let other = dir.path().join("Other.app");
    for d in [
        "CrossOver.app/Contents/lib/wine",
        "CrossOver.app/Contents/lib/dxmt",
        "Other.app/Contents",
    ] {
        fs::create_dir_all(dir.path().join(d)).unwrap();
    }
    let dirs = [
        crossover.join("Contents/lib/wine"),
        crossover.join("Contents/lib/dxmt"),
        other.join("Contents"),
    ];
    assert_eq!(
        probe_with(&dirs, &eperm),
        vec![
            Blocker::NeedsAppManagement { app: crossover },
            Blocker::NeedsAppManagement { app: other }
        ]
    );
}

#[test]
fn one_write_answers_for_a_whole_bundle() {
    let dir = TempDir::new().unwrap();
    let app = dir.path().join("CrossOver.app");
    fs::create_dir_all(app.join("Contents/lib/wine")).unwrap();
    fs::create_dir_all(app.join("Contents/lib/dxmt")).unwrap();
    let tried = RefCell::new(Vec::new());
    let write = |file: &Path| {
        tried.borrow_mut().push(file.to_path_buf());
        Ok(())
    };
    let found = probe_with(
        &[app.join("Contents/lib/wine"), app.join("Contents/lib/dxmt")],
        &write,
    );
    assert_eq!(found, vec![]);
    assert_eq!(
        *tried.borrow(),
        vec![app.join("Contents/lib/wine").join(PROBE_NAME)]
    );
}

#[test]
fn another_failed_write_is_left_to_the_access_check() {
    let dir = TempDir::new().unwrap();
    let lib = dir.path().join("CrossOver.app/Contents/lib");
    fs::create_dir_all(&lib).unwrap();
    assert_eq!(probe_with(&[lib], &eacces), vec![]);
}

#[test]
fn a_folder_outside_a_bundle_is_not_written() {
    let dir = TempDir::new().unwrap();
    let tried = RefCell::new(0);
    let write = |_: &Path| {
        *tried.borrow_mut() += 1;
        eperm(Path::new(""))
    };
    assert_eq!(probe_with(&[dir.path().to_path_buf()], &write), vec![]);
    assert_eq!(*tried.borrow(), 0);
}

#[test]
fn a_folder_still_to_be_made_is_tried_in_the_one_above() {
    let dir = TempDir::new().unwrap();
    let app = dir.path().join("CrossOver.app");
    fs::create_dir_all(app.join("Contents/lib")).unwrap();
    let tried = RefCell::new(Vec::new());
    let write = |file: &Path| {
        tried.borrow_mut().push(file.to_path_buf());
        Ok(())
    };
    probe_with(&[app.join("Contents/lib/dxmt")], &write);
    assert_eq!(
        *tried.borrow(),
        vec![app.join("Contents/lib").join(PROBE_NAME)]
    );
}

#[test]
fn a_locked_folder_refusing_the_write_is_not_app_management() {
    let dir = TempDir::new().unwrap();
    let lib = dir.path().join("CrossOver.app/Contents/lib");
    fs::create_dir_all(&lib).unwrap();
    lock(&lib, true);
    let found = probe_with(std::slice::from_ref(&lib), &try_write);
    lock(&lib, false);
    assert_eq!(found, vec![]);
}

#[test]
fn the_write_is_a_real_one() {
    let dir = TempDir::new().unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
    let result = try_write(&dir.path().join(PROBE_NAME));
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        result.map_err(|e| e.kind()),
        Err(io::ErrorKind::PermissionDenied)
    );
}

#[test]
fn the_write_leaves_nothing_behind() {
    let dir = TempDir::new().unwrap();
    let lib = dir.path().join("CrossOver.app/Contents/lib");
    fs::create_dir_all(&lib).unwrap();
    assert_eq!(probe_with(std::slice::from_ref(&lib), &try_write), vec![]);
    assert_eq!(fs::read_dir(&lib).unwrap().count(), 0);
}

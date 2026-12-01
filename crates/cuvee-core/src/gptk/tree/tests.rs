//! Trees of made-up files in a temporary folder.

use std::os::unix::fs::{PermissionsExt, symlink};

use super::*;

/// A small tree under `dir` holding `text`, a nested file and a link.
fn tree(dir: &Path, text: &str) {
    fs::create_dir_all(dir.join("a/b")).unwrap();
    fs::write(dir.join("top.txt"), text).unwrap();
    fs::write(dir.join("a/b/deep.bin"), [0u8, 1, 2]).unwrap();
    symlink("b/deep.bin", dir.join("a/link")).unwrap();
}

fn text(dir: &Path) -> String {
    fs::read_to_string(dir.join("top.txt")).unwrap()
}

#[test]
fn a_copy_keeps_links_modes_and_contents_and_refuses_an_existing_target() {
    let tmp = tempfile::tempdir().unwrap();
    let from = tmp.path().join("from");
    tree(&from, "one");
    fs::set_permissions(from.join("top.txt"), fs::Permissions::from_mode(0o751)).unwrap();
    let to = tmp.path().join("to");
    copy(&from, &to).unwrap();
    assert_eq!(text(&to), "one");
    assert_eq!(
        fs::read_link(to.join("a/link")).unwrap(),
        Path::new("b/deep.bin")
    );
    let mode = fs::metadata(to.join("top.txt"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o751);
    let again = copy(&from, &to).unwrap_err();
    assert!(again.contains("already exists"), "{again}");
    let missing = copy(&tmp.path().join("none"), &tmp.path().join("other")).unwrap_err();
    assert!(!missing.is_empty());
}

#[test]
fn the_incoming_tree_takes_the_place_of_the_old_one() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("apple_gptk");
    tree(&dir, "old");
    tree(&incoming(&dir), "new");
    assert_eq!(swap(&dir).unwrap(), None);
    assert_eq!(text(&dir), "new");
    assert!(!incoming(&dir).exists());
    assert!(!previous(&dir).exists());
}

#[test]
fn the_incoming_tree_goes_in_where_there_was_none() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("apple_gptk");
    tree(&incoming(&dir), "new");
    assert_eq!(swap(&dir).unwrap(), None);
    assert_eq!(text(&dir), "new");
}

#[test]
fn when_the_new_tree_cannot_go_in_the_old_one_goes_back() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("apple_gptk");
    tree(&dir, "old");
    let error = swap(&dir).unwrap_err();
    assert!(error.contains("the old one is back"), "{error}");
    assert_eq!(text(&dir), "old");
    assert!(!previous(&dir).exists());
}

#[test]
fn an_old_tree_that_cannot_be_moved_aside_leaves_everything_as_it_was() {
    let tmp = tempfile::tempdir().unwrap();
    let parent = tmp.path().join("lib");
    let dir = parent.join("apple_gptk");
    tree(&dir, "old");
    tree(&incoming(&dir), "new");
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o555)).unwrap();
    let result = swap(&dir);
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o755)).unwrap();
    let error = result.unwrap_err();
    assert!(error.contains("could not be moved aside"), "{error}");
    assert_eq!(text(&dir), "old");
    assert_eq!(text(&incoming(&dir)), "new");
}

#[test]
fn an_old_tree_that_cannot_be_deleted_is_reported_and_repaired_later() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("apple_gptk");
    tree(&dir, "old");
    tree(&incoming(&dir), "new");
    let locked = dir.join("a");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    let note = swap(&dir);
    let moved = previous(&dir).join("a");
    fs::set_permissions(&moved, fs::Permissions::from_mode(0o755)).unwrap();
    let note = note.unwrap().unwrap();
    assert!(note.contains("goes on the next run"), "{note}");
    assert_eq!(text(&dir), "new");
    let lines = repair(&dir).unwrap();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(!previous(&dir).exists());
    assert_eq!(text(&dir), "new");
}

#[test]
fn a_crash_between_the_renames_is_undone() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("apple_gptk");
    tree(&previous(&dir), "old");
    tree(&incoming(&dir), "new");
    let lines = repair(&dir).unwrap();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].contains("put back"), "{lines:?}");
    assert!(lines[1].contains("was building"), "{lines:?}");
    assert_eq!(text(&dir), "old");
    assert!(!previous(&dir).exists());
    assert!(!incoming(&dir).exists());
}

#[test]
fn a_crash_after_the_renames_is_finished() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("apple_gptk");
    tree(&dir, "new");
    tree(&previous(&dir), "old");
    let lines = repair(&dir).unwrap();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("deleted the old tree"), "{lines:?}");
    assert_eq!(text(&dir), "new");
    assert!(!previous(&dir).exists());
}

#[test]
fn nothing_to_repair_changes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("apple_gptk");
    tree(&dir, "same");
    assert_eq!(repair(&dir).unwrap(), Vec::<String>::new());
    assert_eq!(text(&dir), "same");
    assert_eq!(
        repair(&tmp.path().join("none")).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn what_cannot_be_repaired_is_an_error_naming_it() {
    let tmp = tempfile::tempdir().unwrap();
    let parent = tmp.path().join("lib");
    let dir = parent.join("apple_gptk");
    tree(&previous(&dir), "old");
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o555)).unwrap();
    let back = repair(&dir);
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(back.unwrap_err().contains("could not be put back"));

    tree(&dir, "new");
    let locked = previous(&dir).join("a");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    let old = repair(&dir);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(old.unwrap_err().contains("could not be deleted"));

    fs::remove_dir_all(previous(&dir)).unwrap();
    tree(&incoming(&dir), "new");
    let locked = incoming(&dir).join("a");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    let building = repair(&dir);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(building.unwrap_err().contains("could not be deleted"));
}

#[test]
fn a_manifest_records_contents_and_links_and_matches_only_the_same_tree() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("tree");
    tree(&dir, "one");
    let manifest = Manifest::of_tree(&dir, Some("Release 1".into())).unwrap();
    assert_eq!(
        manifest.files.keys().collect::<Vec<_>>(),
        ["a/b/deep.bin", "a/link", "top.txt"]
    );
    assert_eq!(manifest.files["a/link"], "link:b/deep.bin");
    assert_eq!(
        manifest.files["a/b/deep.bin"],
        "sha256:ae4b3280e56e2faf83f414a6e3dabe9d5fbe18976544c05fed121accb85b53fc"
    );
    assert!(manifest.matches(&dir).unwrap());
    fs::write(dir.join("top.txt"), "two").unwrap();
    assert!(!manifest.matches(&dir).unwrap());
    fs::write(dir.join("top.txt"), "one").unwrap();
    fs::write(dir.join("extra"), "").unwrap();
    assert!(!manifest.matches(&dir).unwrap());
    fs::remove_file(dir.join("extra")).unwrap();
    fs::remove_file(dir.join("a/link")).unwrap();
    symlink("elsewhere", dir.join("a/link")).unwrap();
    assert!(!manifest.matches(&dir).unwrap());
    assert!(manifest.matches(&tmp.path().join("none")).is_err());
}

#[test]
fn a_manifest_is_written_and_read_back() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("tree");
    tree(&dir, "one");
    let path = tmp.path().join("Installed/CrossOver/1.json");
    for release in [Some("Release 1".to_owned()), None] {
        let manifest = Manifest::of_tree(&dir, release).unwrap();
        manifest.write(&path).unwrap();
        assert_eq!(Manifest::read(&path).unwrap(), Some(manifest));
    }
    assert_eq!(Manifest::read(&tmp.path().join("none.json")).unwrap(), None);
}

#[test]
fn a_file_that_is_not_a_manifest_is_refused_naming_it() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("m.json");
    for text in [
        "not json",
        "{}",
        r#"{"release":1,"files":{}}"#,
        r#"{"release":null,"files":[]}"#,
        r#"{"release":null,"files":{"a":1}}"#,
    ] {
        fs::write(&path, text).unwrap();
        let error = Manifest::read(&path).unwrap_err();
        assert!(
            error.contains("not a manifest Cuvee wrote"),
            "{text}: {error}"
        );
    }
    fs::write(&path, r#"{"files":{"a":"sha256:00"}}"#).unwrap();
    let read = Manifest::read(&path).unwrap().unwrap();
    assert_eq!(read.release, None);
    assert!(
        Manifest::read(tmp.path())
            .unwrap_err()
            .contains("could not be read")
    );
}

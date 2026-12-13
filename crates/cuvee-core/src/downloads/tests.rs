//! The shelf on temporary folders: keeping, checking, pruning and clearing.

use super::*;
use crate::testing::{Immutable, tempdir};

struct Setup {
    tmp: tempfile::TempDir,
    paths: Paths,
}

fn setup() -> Setup {
    let tmp = tempdir();
    let paths = Paths::under_home(&tmp.path().join("home"));
    Setup { tmp, paths }
}

impl Setup {
    fn shelf(&self, kind: Kind) -> Shelf {
        Shelf::new(&self.paths, kind)
    }

    /// A file named `name` holding `data`, outside the shelf.
    fn file(&self, name: &str, data: &[u8]) -> PathBuf {
        let path = self.tmp.path().join(name);
        fs::write(&path, data).unwrap();
        path
    }

    /// Keeps one file `name` holding `data` as the entry `entry`.
    fn keep(&self, kind: Kind, entry: &str, name: &str, data: &[u8]) -> PathBuf {
        let from = self.file(name, data);
        self.shelf(kind).keep(entry, &[(&from, name)]).unwrap()
    }

    fn entries(&self, kind: Kind) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(kept_dir(&self.paths).join(kind.folder()))
            .map(|items| {
                items
                    .map(|item| item.unwrap().file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }
}

fn expected(name: &str, data: &[u8]) -> Expected {
    Expected {
        name: name.into(),
        size: data.len() as u64,
        sha256: digest::sha256_hex(data),
    }
}

// MARK: rule 1, kept whole

#[test]
fn a_kept_file_is_moved_in_and_found_by_its_record() {
    let s = setup();
    let from = s.file("image.dmg", b"image");
    let entry = s
        .shelf(Kind::Gptk)
        .keep("9.0", &[(&from, "image.dmg")])
        .unwrap();
    assert!(!from.exists());
    assert_eq!(fs::read(entry.join("image.dmg")).unwrap(), b"image");
    assert_eq!(
        s.shelf(Kind::Gptk).find("9.0", None),
        Found::Ready(entry.clone())
    );
    assert_eq!(
        fs::read_to_string(entry.join(RECORD)).unwrap(),
        format!("{}  5  image.dmg\n", digest::sha256_hex(b"image"))
    );
}

#[test]
fn a_keep_that_fails_leaves_no_entry_and_the_files_not_moved() {
    let s = setup();
    let first = s.file("a.zip", b"a");
    let missing = s.tmp.path().join("b.zip");
    let error = s
        .shelf(Kind::Dxmt)
        .keep("run-1", &[(&first, "a.zip"), (&missing, "b.zip")])
        .unwrap_err();
    assert!(matches!(error, crate::error::Error::Io { .. }), "{error:?}");
    assert_eq!(s.entries(Kind::Dxmt), Vec::<String>::new());
    assert_eq!(s.shelf(Kind::Dxmt).find("run-1", None), Found::Missing);
}

#[test]
fn a_hidden_folder_an_interrupted_keep_left_is_replaced() {
    let s = setup();
    let staging = kept_dir(&s.paths).join("DXMT").join(".v0.80");
    fs::create_dir_all(&staging).unwrap();
    fs::write(staging.join("stale"), b"half").unwrap();
    s.keep(Kind::Dxmt, "v0.80", "a.tar.gz", b"a");
    assert_eq!(s.entries(Kind::Dxmt), ["v0.80"]);
}

#[test]
fn keeping_again_under_the_same_name_replaces_the_entry() {
    let s = setup();
    s.keep(Kind::Gptk, "9.0", "old.dmg", b"old");
    let entry = s.keep(Kind::Gptk, "9.0", "new.dmg", b"new");
    assert!(!entry.join("old.dmg").exists());
    assert_eq!(s.shelf(Kind::Gptk).find("9.0", None), Found::Ready(entry));
}

// MARK: rule 2, checked before reuse

#[test]
fn an_entry_passes_the_checksums_a_listing_gives() {
    let s = setup();
    let entry = s.keep(Kind::Dxmt, "v0.80", "a.tar.gz", b"archive");
    let wanted = [expected("a.tar.gz", b"archive")];
    assert_eq!(
        s.shelf(Kind::Dxmt).find("v0.80", Some(&wanted)),
        Found::Ready(entry)
    );
}

#[test]
fn a_file_changed_after_it_was_kept_is_refused_and_removed() {
    let s = setup();
    let entry = s.keep(Kind::Gptk, "9.0", "image.dmg", b"image");
    // Same size, other bytes: only the checksum tells.
    fs::write(entry.join("image.dmg"), b"imagf").unwrap();
    assert_eq!(
        s.shelf(Kind::Gptk).find("9.0", None),
        Found::Refused("image.dmg's checksum is not the one expected".into())
    );
    assert!(!entry.exists());
}

#[test]
fn a_file_of_another_size_is_refused() {
    let s = setup();
    let entry = s.keep(Kind::Gptk, "9.0", "image.dmg", b"image");
    fs::write(entry.join("image.dmg"), b"im").unwrap();
    assert_eq!(
        s.shelf(Kind::Gptk).find("9.0", None),
        Found::Refused("image.dmg holds 2 bytes, not the 5 expected".into())
    );
}

#[test]
fn an_entry_that_is_not_what_the_listing_gives_is_refused() {
    let s = setup();
    s.keep(Kind::Dxmt, "v0.80", "a.tar.gz", b"archive");
    let wanted = [expected("a.tar.gz", b"another")];
    assert_eq!(
        s.shelf(Kind::Dxmt).find("v0.80", Some(&wanted)),
        Found::Refused("a.tar.gz's checksum is not the one expected".into())
    );
}

#[test]
fn a_missing_file_is_refused() {
    let s = setup();
    let entry = s.keep(Kind::Dxmt, "run-1", "a.zip", b"a");
    let wanted = [expected("a.zip", b"a"), expected("b.zip", b"b")];
    assert_eq!(
        s.shelf(Kind::Dxmt).find("run-1", Some(&wanted)),
        Found::Refused("b.zip is missing".into())
    );
    assert!(!entry.exists());
}

#[test]
fn a_name_that_leaves_the_entry_is_refused() {
    let s = setup();
    for name in ["../a.tar.gz", "..", "record", ""] {
        s.keep(Kind::Dxmt, "v0.80", "a.tar.gz", b"a");
        let wanted = [Expected {
            name: name.into(),
            size: 1,
            sha256: digest::sha256_hex(b"a"),
        }];
        assert_eq!(
            s.shelf(Kind::Dxmt).find("v0.80", Some(&wanted)),
            Found::Refused(format!("{name} is not a file name"))
        );
    }
}

#[test]
fn an_entry_without_a_readable_record_is_refused() {
    let s = setup();
    let entry = s.keep(Kind::Gptk, "9.0", "image.dmg", b"image");
    fs::remove_file(entry.join(RECORD)).unwrap();
    let Found::Refused(why) = s.shelf(Kind::Gptk).find("9.0", None) else {
        panic!("found without a record");
    };
    assert!(why.starts_with("its record could not be read"), "{why}");
    assert!(!entry.exists());
}

#[test]
fn a_record_line_that_cannot_be_read_is_refused() {
    let s = setup();
    for (line, why) in [
        (
            "only-a-checksum\n",
            "its record has a line that is not checksum, size and name: only-a-checksum",
        ),
        (
            "abc  many  image.dmg\n",
            "its record gives image.dmg the size \"many\"",
        ),
    ] {
        let entry = s.keep(Kind::Gptk, "9.0", "image.dmg", b"image");
        fs::write(entry.join(RECORD), line).unwrap();
        assert_eq!(
            s.shelf(Kind::Gptk).find("9.0", None),
            Found::Refused(why.into())
        );
    }
}

#[test]
fn nothing_kept_is_missing() {
    let s = setup();
    assert_eq!(s.shelf(Kind::Gptk).find("9.0", None), Found::Missing);
}

// MARK: rule 3, the two most recent

#[test]
fn only_the_two_most_recent_of_a_kind_are_kept() {
    let s = setup();
    s.keep(Kind::Dxmt, "v0.71", "a", b"1");
    s.keep(Kind::Dxmt, "v0.74", "a", b"2");
    s.keep(Kind::Gptk, "3.0", "a", b"3");
    s.keep(Kind::Dxmt, "v0.80", "a", b"4");
    assert_eq!(s.entries(Kind::Dxmt), ["v0.74", "v0.80"]);
    assert_eq!(s.entries(Kind::Gptk), ["3.0"]);
}

#[test]
fn a_reused_entry_counts_as_the_most_recent() {
    let s = setup();
    s.keep(Kind::Dxmt, "v0.71", "a", b"1");
    s.keep(Kind::Dxmt, "v0.74", "a", b"2");
    assert!(matches!(
        s.shelf(Kind::Dxmt).find("v0.71", None),
        Found::Ready(_)
    ));
    s.keep(Kind::Dxmt, "v0.80", "a", b"3");
    assert_eq!(s.entries(Kind::Dxmt), ["v0.71", "v0.80"]);
}

#[test]
fn an_entry_without_a_record_goes_at_the_next_prune() {
    let s = setup();
    let stray = kept_dir(&s.paths).join("DXMT").join("stray");
    fs::create_dir_all(&stray).unwrap();
    s.keep(Kind::Dxmt, "v0.80", "a", b"1");
    assert_eq!(s.entries(Kind::Dxmt), ["v0.80"]);
}

#[test]
fn an_entry_a_prune_cannot_remove_is_named_once_for_the_log() {
    let s = setup();
    let stray = kept_dir(&s.paths).join("DXMT").join("stray");
    fs::create_dir_all(&stray).unwrap();
    fs::write(stray.join("a"), b"1").unwrap();
    let _locked = Immutable::set(&stray.join("a"));
    let shelf = s.shelf(Kind::Dxmt);
    let from = s.file("a", b"2");
    shelf.keep("v0.80", &[(&from, "a")]).unwrap();
    let left = shelf.left_behind();
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(
        left[0].starts_with(
            "DXMT stray kept in Downloads has no record, and it could not be removed: "
        ),
        "{}",
        left[0]
    );
    assert!(
        left[0].ends_with(&format!(" Remove {} by hand.", stray.display())),
        "{}",
        left[0]
    );
    assert!(shelf.left_behind().is_empty());
    assert!(nothing_left_behind(&shelf).is_ok());
    // A later prune finds it again, and a keep with no log fails on it.
    shelf.find("v0.80", None);
    assert!(nothing_left_behind(&shelf).is_err());
}

// MARK: rule 4, space and clearing

#[test]
fn the_space_is_every_byte_kept_and_clearing_frees_it() {
    let s = setup();
    assert_eq!(size(&s.paths).unwrap(), 0);
    let gptk = s.keep(Kind::Gptk, "9.0", "image.dmg", b"image");
    let dxmt = s.keep(Kind::Dxmt, "v0.80", "a.tar.gz", b"archive");
    let records = fs::metadata(gptk.join(RECORD)).unwrap().len()
        + fs::metadata(dxmt.join(RECORD)).unwrap().len();
    let total = 5 + 7 + records;
    assert_eq!(size(&s.paths).unwrap(), total);
    assert_eq!(clear(&s.paths).unwrap(), total);
    assert_eq!(size(&s.paths).unwrap(), 0);
    assert!(!kept_dir(&s.paths).exists());
    assert_eq!(clear(&s.paths).unwrap(), 0);
}

#[test]
fn another_keep_s_unfinished_folder_is_left_to_it() {
    let s = setup();
    let other = kept_dir(&s.paths).join("DXMT").join(".v0.74");
    fs::create_dir_all(&other).unwrap();
    s.keep(Kind::Dxmt, "v0.80", "a", b"1");
    assert!(other.exists());
    assert_eq!(s.entries(Kind::Dxmt), [".v0.74", "v0.80"]);
}

// MARK: rule 5, asking changes nothing

#[test]
fn a_kept_entry_is_held_by_its_record_or_by_what_is_wanted() {
    let s = setup();
    s.keep(Kind::Dxmt, "v0.80", "a.tar.gz", b"archive");
    let shelf = s.shelf(Kind::Dxmt);
    assert!(shelf.holds("v0.80", None));
    assert!(shelf.holds("v0.80", Some(&[expected("a.tar.gz", b"archive")])));
}

#[test]
fn nothing_kept_is_not_held() {
    let s = setup();
    assert!(!s.shelf(Kind::Gptk).holds("9.0", None));
}

#[test]
fn an_entry_not_whole_is_not_held_and_is_left_as_it_is() {
    let s = setup();
    for (case, spoil) in [
        (
            "another size",
            (|entry: &Path| fs::write(entry.join("image.dmg"), b"imag").unwrap()) as fn(&Path),
        ),
        ("missing file", |entry: &Path| {
            fs::remove_file(entry.join("image.dmg")).unwrap()
        }),
        ("no record", |entry: &Path| {
            fs::remove_file(entry.join(RECORD)).unwrap()
        }),
        ("unreadable record", |entry: &Path| {
            fs::write(entry.join(RECORD), "only-a-checksum\n").unwrap()
        }),
    ] {
        let entry = s.keep(Kind::Gptk, "9.0", "image.dmg", b"image");
        spoil(&entry);
        assert!(!s.shelf(Kind::Gptk).holds("9.0", None), "{case}");
        assert!(entry.is_dir(), "{case}: the entry was removed");
    }
}

#[test]
fn an_entry_without_a_file_the_listing_wants_is_not_held() {
    let s = setup();
    s.keep(Kind::Dxmt, "run-1", "x86_64.zip", b"64");
    let wanted = [expected("x86_64.zip", b"64"), expected("x86.zip", b"32")];
    assert!(!s.shelf(Kind::Dxmt).holds("run-1", Some(&wanted)));
    let other_size = [expected("x86_64.zip", b"sixty-four")];
    assert!(!s.shelf(Kind::Dxmt).holds("run-1", Some(&other_size)));
}

#[test]
fn a_file_of_the_size_kept_is_held_until_reuse_checks_its_checksum() {
    // Asking reads no file whole; reuse does, and refuses the entry.
    let s = setup();
    let entry = s.keep(Kind::Gptk, "9.0", "image.dmg", b"image");
    fs::write(entry.join("image.dmg"), b"IMAGE").unwrap();
    assert!(s.shelf(Kind::Gptk).holds("9.0", None));
    assert!(matches!(
        s.shelf(Kind::Gptk).find("9.0", None),
        Found::Refused(_)
    ));
}

#[test]
fn asking_makes_no_entry_the_most_recent() {
    let s = setup();
    s.keep(Kind::Dxmt, "v0.71", "a", b"1");
    s.keep(Kind::Dxmt, "v0.74", "a", b"2");
    assert!(s.shelf(Kind::Dxmt).holds("v0.71", None));
    s.keep(Kind::Dxmt, "v0.80", "a", b"3");
    assert_eq!(s.entries(Kind::Dxmt), ["v0.74", "v0.80"]);
}

/// Sets `dir`'s permissions to `mode`, and back to the owner's full
/// access when dropped, so the temporary folder can be removed.
struct Locked<'a>(&'a Path);

impl<'a> Locked<'a> {
    fn new(dir: &'a Path, mode: u32) -> Locked<'a> {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(mode)).unwrap();
        Locked(dir)
    }
}

impl Drop for Locked<'_> {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(self.0, fs::Permissions::from_mode(0o700));
    }
}

#[test]
fn a_kept_folder_that_cannot_be_looked_into_is_an_error_not_nothing() {
    let s = setup();
    s.keep(Kind::Gptk, "9.0", "image.dmg", b"image");
    let downloads = s.paths.downloads();
    let _locked = Locked::new(&downloads, 0o000);
    assert!(matches!(
        size(&s.paths),
        Err(crate::error::Error::Io { .. })
    ));
}

#[test]
fn a_clear_that_cannot_remove_the_entries_is_an_error() {
    let s = setup();
    s.keep(Kind::Gptk, "9.0", "image.dmg", b"image");
    let gptk = kept_dir(&s.paths).join("GPTK");
    // Readable, so the space is read; not writable, so nothing goes.
    let _locked = Locked::new(&gptk, 0o500);
    assert!(matches!(
        clear(&s.paths),
        Err(crate::error::Error::Io { .. })
    ));
}

//! Listings read from zips written byte by byte.

use super::*;
use crate::dxmt::unpack::tests::zips::Zip;

const LINK: u32 = 0o120_000;
const FIFO: u32 = 0o010_000;

fn entry(name: &[u8], kind: Option<u32>) -> Entry {
    Entry {
        name: name.to_vec(),
        kind,
    }
}

fn names(zip: &Zip) -> Vec<Entry> {
    entries(&zip.bytes()).unwrap()
}

/// Where the end record of `data` starts; the writer adds no comment.
fn end(data: &[u8]) -> usize {
    data.len() - END_LEN
}

#[test]
fn every_entry_is_listed_with_its_kind() {
    let zip = Zip::new()
        .folder("v0.80/")
        .file("v0.80/d3d11.dll", b"dll")
        .plain("readme", b"text")
        .link("out", "/etc")
        .fifo("pipe");
    assert_eq!(
        names(&zip),
        [
            entry(b"v0.80/", Some(FOLDER)),
            entry(b"v0.80/d3d11.dll", Some(FILE)),
            entry(b"readme", None),
            entry(b"out", Some(LINK)),
            entry(b"pipe", Some(FIFO)),
        ]
    );
}

#[test]
fn a_zip64_archive_lists_the_same_entries() {
    let zip = Zip::new().folder("v0.80/").file("v0.80/d3d11.dll", b"dll");
    assert_eq!(
        names(&zip.zip64()),
        names(&Zip::new().folder("v0.80/").file("v0.80/d3d11.dll", b"dll"))
    );
}

#[test]
fn a_zip64_archive_with_its_sizes_in_the_extra_field_lists_the_same_entries() {
    let zip = || {
        Zip::new()
            .file("v0.80/d3d11.dll", b"dll")
            .file("v0.80/d3d12.dll", b"d3d12")
    };
    assert_eq!(names(&zip().zip64_sizes()), names(&zip()));
}

#[test]
fn entry_comments_are_read_past() {
    let zip = Zip::new()
        .file("a.dll", b"a")
        .comment("built by CI")
        .file("b.dll", b"b");
    assert_eq!(
        names(&zip),
        [entry(b"a.dll", Some(FILE)), entry(b"b.dll", Some(FILE))]
    );
}

#[test]
fn an_empty_archive_lists_nothing() {
    assert_eq!(names(&Zip::new()), []);
}

#[test]
fn only_relative_names_of_files_and_folders_are_safe() {
    for (name, kind, safe) in [
        (&b"a/b.dll"[..], Some(FILE), true),
        (b"a/", Some(FOLDER), true),
        (b"readme", None, true),
        (b"./a", Some(FILE), true),
        (b"a/..b", Some(FILE), true),
        (b"../x", Some(FILE), false),
        (b"a/../../x", Some(FILE), false),
        (b"a/..", Some(FILE), false),
        (b"/etc/x", Some(FILE), false),
        (b"a\\..\\x", Some(FILE), false),
        (b"a\0/../x", Some(FILE), false),
        (b"", Some(FILE), false),
        (b"out", Some(LINK), false),
        (b"pipe", Some(FIFO), false),
    ] {
        assert_eq!(entry(name, kind).is_safe(), safe, "{name:?}");
    }
}

#[test]
fn a_name_is_shown_without_a_folder_slash() {
    assert_eq!(entry(b"v0.80/", Some(FOLDER)).shown(), "v0.80");
    assert_eq!(entry(b"a/b\xff", None).shown(), "a/b\u{fffd}");
}

#[test]
fn a_header_naming_something_else_than_the_listing_is_refused() {
    let zip = Zip::new().file("a.dll", b"x").local_name("../a.dll");
    assert!(
        entries(&zip.bytes())
            .unwrap_err()
            .contains("header of entry 0")
    );
}

#[test]
fn a_header_naming_something_else_is_refused_in_zip64_too() {
    let zip = Zip::new()
        .file("a.dll", b"x")
        .local_name("../a.dll")
        .zip64();
    assert!(
        entries(&zip.bytes())
            .unwrap_err()
            .contains("header of entry 0")
    );
}

#[test]
fn more_entries_claimed_than_listed_is_refused() {
    let zip = Zip::new().file("a", b"x").file("b", b"y").claiming(3);
    assert!(entries(&zip.bytes()).unwrap_err().contains("entry 2"));
}

#[test]
fn fewer_entries_claimed_than_listed_is_refused() {
    let zip = Zip::new().file("a", b"x").file("b", b"y").claiming(1);
    assert!(entries(&zip.bytes()).unwrap_err().contains("not the size"));
}

#[test]
fn a_file_that_is_not_a_zip_has_no_end_record() {
    for data in [&b""[..], b"short", &[0u8; 64]] {
        assert_eq!(entries(data).unwrap_err(), "it has no end record");
    }
}

#[test]
fn bytes_after_the_end_record_are_refused() {
    let mut data = Zip::new().file("a", b"x").bytes();
    data.extend(b"more");
    assert_eq!(entries(&data).unwrap_err(), "it has no end record");
}

#[test]
fn an_end_record_comment_is_read_past() {
    let mut data = Zip::new().file("a", b"x").bytes();
    let at = end(&data);
    data[at + 20..at + 22].copy_from_slice(&4u16.to_le_bytes());
    data.extend(b"note");
    assert_eq!(entries(&data).unwrap(), [entry(b"a", Some(FILE))]);
}

#[test]
fn an_archive_over_several_disks_is_refused() {
    for field in [4, 6] {
        let mut data = Zip::new().file("a", b"x").bytes();
        let at = end(&data) + field;
        data[at..at + 2].copy_from_slice(&1u16.to_le_bytes());
        assert_eq!(entries(&data).unwrap_err(), "it spans several disks");
    }
}

#[test]
fn a_listing_outside_the_file_is_refused() {
    let mut data = Zip::new().file("a", b"x").bytes();
    let at = end(&data) + 16;
    data[at..at + 4].copy_from_slice(&0x00FF_FFFFu32.to_le_bytes());
    assert_eq!(
        entries(&data).unwrap_err(),
        "its listing lies outside the file"
    );
}

#[test]
fn a_full_end_record_field_without_a_zip64_record_is_refused() {
    for (field, len) in [(10, 2), (12, 4), (16, 4)] {
        let mut data = Zip::new().file("a", b"x").bytes();
        let at = end(&data) + field;
        data[at..at + len].fill(0xFF);
        assert_eq!(
            entries(&data).unwrap_err(),
            "its zip64 end record is missing"
        );
    }
}

#[test]
fn a_zip64_locator_pointing_elsewhere_is_refused() {
    let mut data = Zip::new().file("a", b"x").zip64().bytes();
    let at = end(&data) - ZIP64_LOCATOR_LEN + 8;
    data[at..at + 8].copy_from_slice(&0u64.to_le_bytes());
    assert_eq!(
        entries(&data).unwrap_err(),
        "its zip64 end record is missing"
    );
}

#[test]
fn an_entry_without_its_zip64_offset_is_refused() {
    let mut data = Zip::new().file("a", b"x").zip64().bytes();
    // The extra field's id, right after the name in the listing.
    let id = data
        .windows(4)
        .position(|w| w == 0x0201_4b50u32.to_le_bytes())
        .unwrap()
        + CENTRAL_LEN
        + 1;
    data[id..id + 2].copy_from_slice(&0x9999u16.to_le_bytes());
    assert_eq!(
        entries(&data).unwrap_err(),
        "entry 0 has no offset of its own header"
    );
}

//! Each way the held folder is found, and what is done with it.

use super::*;

#[test]
fn the_kept_folder_lies_beside_metals_own() {
    assert_eq!(
        kept_beside(Path::new("/caches/app.id/com.apple.metal")),
        Some(PathBuf::from("/caches/app.id/com.apple.metal.cuvee"))
    );
}

#[test]
fn a_path_not_naming_metals_folder_is_not_held() {
    assert_eq!(
        kept_beside(Path::new("/caches/app.id/com.apple.metalfe")),
        None
    );
    assert_eq!(
        kept_beside(Path::new("/caches/app.id/com.apple.metal/")),
        None
    );
    assert_eq!(kept_beside(Path::new("/caches/app.id/other")), None);
}

#[test]
fn a_relative_path_is_not_held() {
    assert_eq!(kept_beside(Path::new("app.id/com.apple.metal")), None);
    assert_eq!(kept_beside(Path::new("com.apple.metal")), None);
}

/// A path in `kinds`, the folder beside these tests that holds an empty
/// file and links to it and to the folder itself.
fn kinds(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/held_cache/kinds")
        .join(name)
}

#[test]
fn each_kind_is_read_without_following_links() {
    assert_eq!(kind(&kinds("missing")), Kind::Missing);
    assert_eq!(kind(&kinds("")), Kind::Folder);
    assert_eq!(kind(&kinds("empty")), Kind::EmptyFile);
    let with_data = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    assert_eq!(kind(&with_data), Kind::Other);
    assert_eq!(kind(&kinds("folder-link")), Kind::Other);
    assert_eq!(kind(&kinds("file-link")), Kind::Other);
}

#[test]
fn a_folder_kept_behind_the_stand_in_is_swapped_back() {
    assert_eq!(step(Kind::EmptyFile, Kind::Folder), Ok(Step::Swap));
}

#[test]
fn a_folder_kept_with_nothing_in_its_place_is_renamed_back() {
    assert_eq!(step(Kind::Missing, Kind::Folder), Ok(Step::Rename));
}

#[test]
fn a_folder_in_place_is_never_replaced() {
    assert_eq!(step(Kind::Folder, Kind::Folder), Err(Left::InPlace));
}

#[test]
fn a_file_with_data_in_place_is_never_replaced() {
    assert_eq!(step(Kind::Other, Kind::Folder), Err(Left::InPlace));
}

#[test]
fn nothing_is_done_without_a_kept_folder() {
    for place in [Kind::Missing, Kind::Folder, Kind::EmptyFile, Kind::Other] {
        for kept in [Kind::Missing, Kind::EmptyFile, Kind::Other] {
            assert_eq!(
                step(place, kept),
                Err(Left::NothingKept),
                "{place:?}, {kept:?}"
            );
        }
    }
}

#[test]
fn each_reason_reads_as_a_clause() {
    assert_eq!(
        Left::NotMetal.to_string(),
        "the path is not Metal's cache folder"
    );
    assert_eq!(
        Left::NothingKept.to_string(),
        "no folder was kept beside it"
    );
    assert_eq!(
        Left::InPlace.to_string(),
        "something other than the stand-in is in its place"
    );
}

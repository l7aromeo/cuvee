use std::cell::RefCell;

use super::*;

/// What two made-up libraries ask for.
const ASKS: &str = "certificate leaf = H\"0123456789ABCDEF0123456789ABCDEF01234567\"";
const ASKS_ANOTHER: &str = "certificate leaf = H\"76543210fedcba9876543210fedcba9876543210\"";

/// A library's bytes, holding `texts` among its code.
fn library(texts: &[&str]) -> Vec<u8> {
    let mut bytes = vec![0x90, 0x00, 0xff];
    for text in texts {
        bytes.extend(text.as_bytes());
        bytes.extend([0x00, 0xc3]);
    }
    bytes
}

fn folders() -> [PathBuf; 2] {
    ["/Applications", "/Users/someone/Applications"].map(PathBuf::from)
}

#[test]
fn a_released_cuvee_counts_in_either_folder_for_apps() {
    for folder in folders() {
        let there = folder.join("Cuvee.app");
        let signed = |app: &Path, requirement: &str| app == there && requirement == ASKS;
        assert!(
            is_there(&library(&[ASKS, ASKS]), &folders(), signed),
            "{}",
            folder.display()
        );
    }
}

#[test]
fn without_one_each_folder_is_looked_in_once() {
    let asked = RefCell::new(Vec::new());
    // One text for each processor, both the same.
    let there = is_there(&library(&[ASKS, ASKS]), &folders(), |app, requirement| {
        asked
            .borrow_mut()
            .push((app.to_path_buf(), requirement.to_owned()));
        false
    });
    assert!(!there);
    assert_eq!(
        asked.into_inner(),
        folders().map(|folder| (folder.join("Cuvee.app"), ASKS.to_owned()))
    );
}

#[test]
fn a_library_that_asks_for_none_works_anywhere() {
    let too_short = "certificate leaf = H\"0123456789ABCDEF\"";
    let no_digit = ASKS.replace("67\"", "6G\"");
    let no_end = ASKS.replace("67\"", "678");
    for texts in [&[][..], &[too_short], &[&no_digit], &[&no_end]] {
        let library = library(texts);
        assert!(is_there(&library, &folders(), |_, _| false), "{texts:?}");
    }
    let cut_off = &ASKS.as_bytes()[..ASKS.len() - 1];
    assert!(is_there(cut_off, &folders(), |_, _| false));
}

#[test]
fn a_library_that_asks_for_two_works_only_with_both() {
    let library = library(&[ASKS, ASKS_ANOTHER]);
    for (one, other) in [(ASKS, ASKS_ANOTHER), (ASKS_ANOTHER, ASKS)] {
        assert!(!is_there(&library, &folders(), |_, r| r == one), "{other}");
    }
    assert!(is_there(&library, &folders(), |_, _| true));
}

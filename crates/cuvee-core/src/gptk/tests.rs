//! GPTK versions as the downloads listing writes them.

use super::*;

fn v(text: &str) -> GptkVersion {
    GptkVersion::parse(text).unwrap()
}

#[test]
fn reads_a_beta_and_writes_it_back_the_same() {
    let beta = v("4.0 beta 3");
    assert_eq!(beta.prerelease(), Some(Prerelease::Beta));
    assert_eq!(beta.to_string(), "4.0 beta 3");
    assert_eq!(v("4.0").to_string(), "4.0");
    assert_eq!(v("4.0").prerelease(), None);
    assert_eq!(v("2.1 rc").to_string(), "2.1 rc");
}

#[test]
fn every_prerelease_kind_is_read_in_any_case() {
    assert_eq!(v("1 alpha 1").prerelease(), Some(Prerelease::Alpha));
    assert_eq!(v("1 Preview 1").prerelease(), Some(Prerelease::Preview));
    assert_eq!(v("1 BETA 1").prerelease(), Some(Prerelease::Beta));
    assert_eq!(v("1 rc 1").prerelease(), Some(Prerelease::Rc));
}

#[test]
fn a_prerelease_sorts_below_its_own_final_release() {
    assert!(v("4.0 beta 2") < v("4.0"));
    assert!(v("4.0 rc 1") < v("4.0"));
}

#[test]
fn a_newer_version_s_beta_outranks_an_older_final_release() {
    assert!(v("4.0 beta 1") > v("3.0"));
    assert!(v("3.1") > v("3.0"));
    assert!(v("3.0.1") > v("3.0"));
    assert!(v("10.0") > v("9.9"));
}

#[test]
fn prereleases_rank_alpha_and_preview_below_beta_below_rc() {
    assert!(v("4.0 alpha 9") < v("4.0 beta 1"));
    assert!(v("4.0 preview 9") < v("4.0 beta 1"));
    assert!(v("4.0 beta 9") < v("4.0 rc 1"));
    assert_eq!(
        v("4.0 alpha 2").cmp(&v("4.0 preview 2")),
        std::cmp::Ordering::Equal
    );
}

#[test]
fn prereleases_of_one_kind_go_by_their_number_a_missing_one_counting_as_zero() {
    assert!(v("4.0 beta 2") < v("4.0 beta 3"));
    assert!(v("4.0 beta") < v("4.0 beta 1"));
    assert_eq!(v("4.0 beta"), v("4.0 beta 0"));
}

#[test]
fn trailing_zero_numbers_compare_equal() {
    assert_eq!(v("4.0"), v("4.0.0"));
    assert_eq!(v("4"), v("4.0.0.0"));
}

#[test]
fn anything_not_written_as_the_listing_writes_versions_is_refused() {
    for text in [
        "",
        "beta 3",
        "4.0 beta 3 extra",
        "4.0  beta 3",
        "4.0 gamma 3",
        "4.0 beta three",
        "4..0",
        "4.0.",
        "v4.0",
        "+4",
        "4.0.0.0.0",
        "4.0 beta -1",
        "99999999999",
    ] {
        assert_eq!(GptkVersion::parse(text), None, "{text:?}");
    }
}

#[test]
fn versions_that_rank_differently_are_not_equal() {
    assert_ne!(v("4.0"), v("4.0.1"));
    assert_ne!(v("4.0 beta 1"), v("4.0"));
    assert_ne!(v("4.0 beta 1"), v("4.0 rc 1"));
}

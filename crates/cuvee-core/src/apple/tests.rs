//! The downloads listing, read from answers written by hand in the shape
//! `listDownloads.action` gives. Every name, date and path is made up.

use super::*;
use crate::gptk::{GptkVersion, Prerelease};

/// A GPTK entry's name for `version`.
fn name(version: &str) -> String {
    format!("{GPTK_NAME_PREFIX}{version}")
}

/// A made-up disk image path for `tag`.
fn path(tag: &str) -> String {
    format!("/Developer_Tools/Sample_{tag}/Sample_{tag}.dmg")
}

/// A downloads entry with one file.
fn entry(name: &str, date: &str, path: &str) -> String {
    format!(r#"{{"name":"{name}","dateModified":"{date}","files":[{{"remotePath":"{path}"}}]}}"#)
}

/// A successful answer listing `entries`.
fn answer(entries: &[String]) -> Vec<u8> {
    format!(r#"{{"resultCode":0,"downloads":[{}]}}"#, entries.join(",")).into_bytes()
}

fn releases(entries: &[String]) -> Result<Vec<GptkRelease>, ListingError> {
    gptk_releases(&answer(entries))
}

fn error(entries: &[String]) -> ListingError {
    releases(entries).unwrap_err()
}

fn one_release(entry: String) -> GptkRelease {
    let mut found = releases(&[entry]).unwrap();
    assert_eq!(found.len(), 1);
    found.remove(0)
}

fn paths(found: &[GptkRelease]) -> Vec<&str> {
    found.iter().map(|r| r.remote_path.as_str()).collect()
}

#[test]
fn reads_a_gptk_entry_with_its_version_date_and_file() {
    let release = one_release(entry(&name("4.0 beta 3"), "11/30/26 18:19", &path("a")));
    assert_eq!(release.name, name("4.0 beta 3"));
    assert_eq!(release.version, GptkVersion::parse("4.0 beta 3").unwrap());
    assert_eq!(release.version.prerelease(), Some(Prerelease::Beta));
    assert_eq!(
        release.date,
        ListingDate {
            year: 2026,
            month: 11,
            day: 30,
            hour: 18,
            minute: 19,
        }
    );
    assert_eq!(release.remote_path, path("a"));
}

#[test]
fn entries_that_are_not_gptk_are_passed_over_whatever_their_shape() {
    let found = releases(&[
        r#"{"name":"Sample Tools 1.0"}"#.into(),
        entry(&name("2.0"), "1/2/25 3:04", &path("a")),
        r#"{"name":"Sample Kit","dateModified":7,"files":"none"}"#.into(),
    ])
    .unwrap();
    assert_eq!(paths(&found), [path("a")]);
}

#[test]
fn newest_version_comes_first_then_latest_date_then_the_later_listed() {
    let found = releases(&[
        entry(&name("3.0"), "06/01/26 10:00", &path("old-final")),
        entry(&name("4.0 beta 1"), "01/01/26 10:00", &path("new-beta")),
        entry(
            &name("3.0"),
            "06/01/26 10:01",
            &path("old-final-later-date"),
        ),
        entry(&name("2.1"), "12/31/26 23:59", &path("older")),
        entry(
            &name("3.0.0"),
            "06/01/26 10:00",
            &path("old-final-later-listed"),
        ),
    ])
    .unwrap();
    assert_eq!(
        paths(&found),
        [
            path("new-beta"),
            path("old-final-later-date"),
            path("old-final-later-listed"),
            path("old-final"),
            path("older"),
        ]
    );
}

#[test]
fn dates_order_by_year_then_month_day_hour_and_minute() {
    let date = |text: &str| one_release(entry(&name("1.0"), text, &path("a"))).date;
    let ordered = [
        "12/31/25 23:59",
        "1/1/26 0:00",
        "1/1/26 0:01",
        "1/1/26 1:00",
        "1/2/26 0:00",
        "2/1/26 0:00",
    ]
    .map(date);
    assert!(
        ordered.windows(2).all(|pair| pair[0] < pair[1]),
        "{ordered:?}"
    );
    assert_eq!(date("01/02/03 04:05"), date("1/2/3 4:5"));
}

#[test]
fn an_entry_without_a_file_to_download_is_left_out() {
    let found = releases(&[
        format!(
            r#"{{"name":"{}","dateModified":"1/1/26 0:00"}}"#,
            name("4.0")
        ),
        format!(
            r#"{{"name":"{}","dateModified":"1/1/26 0:00","files":[]}}"#,
            name("4.1")
        ),
        format!(
            r#"{{"name":"{}","dateModified":"1/1/26 0:00","files":[{{}},{{"remotePath":" "}}]}}"#,
            name("4.2")
        ),
        entry(&name("3.0"), "1/1/26 0:00", &path("a")),
    ])
    .unwrap();
    assert_eq!(paths(&found), [path("a")]);
}

#[test]
fn the_first_file_with_a_path_is_the_one_downloaded() {
    let release = one_release(format!(
        r#"{{"name":"{}","dateModified":"1/1/26 0:00","files":[{{"remotePath":""}},{{"size":1}},{{"remotePath":"{}"}},{{"remotePath":"{}"}}]}}"#,
        name("4.0"),
        path("second"),
        path("third"),
    ));
    assert_eq!(release.remote_path, path("second"));
}

#[test]
fn gptk_entries_none_of_which_can_be_downloaded_mean_the_apple_id_is_not_entitled() {
    let err = error(&[
        format!(
            r#"{{"name":"{}","dateModified":"1/1/26 0:00"}}"#,
            name("4.0")
        ),
        r#"{"name":"Sample Tools 1.0"}"#.into(),
    ]);
    assert_eq!(err, ListingError::NotEntitled);
}

#[test]
fn a_listing_without_gptk_says_so() {
    assert_eq!(error(&[]), ListingError::NoGptk);
    assert_eq!(
        error(&[r#"{"name":"Sample Tools 1.0"}"#.into()]),
        ListingError::NoGptk
    );
    assert!(
        ListingError::NoGptk
            .to_string()
            .contains("Evaluation environment for Windows games")
    );
}

#[test]
fn an_answer_that_is_not_json_is_refused() {
    let err = gptk_releases(b"<html>Sign in</html>").unwrap_err();
    assert_eq!(err, ListingError::NotJson);
}

#[test]
fn json_that_is_not_an_object_is_refused() {
    assert_eq!(gptk_releases(b"[]").unwrap_err(), ListingError::NotAnObject);
}

#[test]
fn a_result_code_other_than_zero_is_refused_naming_the_code() {
    let err = gptk_releases(br#"{"resultCode":1100,"downloads":[]}"#).unwrap_err();
    assert_eq!(
        err,
        ListingError::ResultCode {
            code: 1100,
            result_string: None,
            user_string: None,
        }
    );
    assert_eq!(
        err.to_string(),
        "Apple's downloads listing answered with result code 1100 instead of 0."
    );
}

#[test]
fn a_failed_result_code_carries_apple_s_own_words_named_by_their_field() {
    let err = gptk_releases(
        br#"{"resultCode":1100,"resultString":"Made-up refusal.","userString":"Sign in, made up."}"#,
    )
    .unwrap_err();
    assert_eq!(
        err,
        ListingError::ResultCode {
            code: 1100,
            result_string: Some("Made-up refusal.".into()),
            user_string: Some("Sign in, made up.".into()),
        }
    );
    assert_eq!(
        err.to_string(),
        "Apple's downloads listing answered with result code 1100 instead of 0 \
         (resultString \"Made-up refusal.\", userString \"Sign in, made up.\")."
    );
    let only_user = gptk_releases(br#"{"resultCode":1100,"userString":"Made up."}"#).unwrap_err();
    assert!(
        only_user
            .to_string()
            .ends_with(" instead of 0 (userString \"Made up.\")."),
        "{only_user}"
    );
}

#[test]
fn apple_s_words_that_are_not_text_are_left_out() {
    let err =
        gptk_releases(br#"{"resultCode":1100,"resultString":7,"userString":null}"#).unwrap_err();
    assert_eq!(
        err,
        ListingError::ResultCode {
            code: 1100,
            result_string: None,
            user_string: None,
        }
    );
}

#[test]
fn apple_s_words_are_shown_on_one_line() {
    assert_eq!(
        error::shown("  Sign in\n\tagain.\u{7}Now "),
        "Sign in again. Now"
    );
}

#[test]
fn apple_s_words_with_an_at_sign_are_not_shown() {
    assert_eq!(
        error::shown("No session for someone@example.com, made up."),
        format!("No session for {} made up.", error::ADDRESS_STAND_IN)
    );
}

#[test]
fn apple_s_words_are_cut_at_the_limit() {
    let at_limit = "a".repeat(error::SHOWN_LIMIT);
    assert_eq!(error::shown(&at_limit), at_limit);
    let longer = format!("{at_limit}b");
    assert_eq!(error::shown(&longer), format!("{at_limit}…"));
    let wide = "é".repeat(error::SHOWN_LIMIT + 1);
    assert_eq!(error::shown(&wide).chars().count(), error::SHOWN_LIMIT + 1);
}

#[test]
fn a_missing_part_of_the_answer_is_refused_naming_it() {
    let missing = |body: &[u8]| match gptk_releases(body).unwrap_err() {
        ListingError::Missing { field, place } => (field, place),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        missing(br#"{"downloads":[]}"#),
        ("resultCode", "the answer".into())
    );
    assert_eq!(
        missing(br#"{"resultCode":0}"#),
        ("downloads", "the answer".into())
    );
    assert_eq!(
        missing(&answer(&[r#"{"name":"Sample"}"#.into(), r#"{}"#.into()])),
        ("name", "download 2".into())
    );
    let gptk = name("4.0");
    assert_eq!(
        missing(&answer(&[format!(r#"{{"name":"{gptk}"}}"#)])),
        ("dateModified", format!("\"{gptk}\""))
    );
}

#[test]
fn a_part_of_the_wrong_kind_is_refused_naming_it_and_what_was_expected() {
    let wrong = |body: &[u8]| match gptk_releases(body).unwrap_err() {
        ListingError::WrongType {
            field,
            place,
            expected,
        } => (field, place, expected),
        other => panic!("{other:?}"),
    };
    let gptk = name("4.0");
    let quoted = format!("\"{gptk}\"");
    let quoted = quoted.as_str();
    let cases = [
        (
            br#"{"resultCode":"0","downloads":[]}"#.to_vec(),
            ("resultCode", "the answer", "a whole number"),
        ),
        (
            br#"{"resultCode":0.5,"downloads":[]}"#.to_vec(),
            ("resultCode", "the answer", "a whole number"),
        ),
        (
            br#"{"resultCode":0,"downloads":{}}"#.to_vec(),
            ("downloads", "the answer", "a list"),
        ),
        (
            br#"{"resultCode":0,"downloads":["x"]}"#.to_vec(),
            ("downloads", "the answer", "a list of objects"),
        ),
        (
            answer(&[r#"{"name":4}"#.into()]),
            ("name", "download 1", "text"),
        ),
        (
            answer(&[format!(r#"{{"name":"{gptk}","dateModified":20260101}}"#)]),
            ("dateModified", quoted, "text"),
        ),
        (
            answer(&[format!(
                r#"{{"name":"{gptk}","dateModified":"1/1/26 0:00","files":{{}}}}"#
            )]),
            ("files", quoted, "a list"),
        ),
        (
            answer(&[format!(
                r#"{{"name":"{gptk}","dateModified":"1/1/26 0:00","files":["x"]}}"#
            )]),
            ("files", quoted, "a list of objects"),
        ),
        (
            answer(&[format!(
                r#"{{"name":"{gptk}","dateModified":"1/1/26 0:00","files":[{{"remotePath":1}}]}}"#
            )]),
            ("remotePath", quoted, "text"),
        ),
    ];
    for (body, expected) in cases {
        let (field, place, kind) = wrong(&body);
        assert_eq!(
            (field, place.as_str(), kind),
            expected,
            "{}",
            String::from_utf8_lossy(&body)
        );
    }
}

#[test]
fn a_gptk_name_not_written_as_before_is_refused_naming_it() {
    for odd in [
        name("4.0").to_uppercase(),
        format!("Sample {}", name("4.0")),
        name("4.0 gamma 1"),
        name(""),
        format!("{}4.0", GPTK_NAME_PREFIX.trim_end()),
    ] {
        let err = error(&[entry(&odd, "1/1/26 0:00", &path("a"))]);
        assert_eq!(err, ListingError::UnexpectedName(odd.clone()));
        assert!(err.to_string().contains(&odd), "{err}");
    }
}

#[test]
fn a_date_not_written_as_before_is_refused_naming_it() {
    for odd in [
        "",
        "1/1/26",
        "1/1/26 0:00 PM",
        "1/1/26  0:00",
        "2026-01-01 00:00",
        "1/1/2026 0:00",
        "001/1/26 0:00",
        "/1/26 0:00",
        "+1/1/26 0:00",
        "1/1/26/1 0:00",
        "1/1/26 0:00:00",
        "1/1/26 0",
        "0/1/26 0:00",
        "13/1/26 0:00",
        "1/0/26 0:00",
        "1/32/26 0:00",
        "1/1/26 24:00",
        "1/1/26 0:60",
    ] {
        let gptk = name("4.0");
        let err = error(&[entry(&gptk, odd, &path("a"))]);
        assert_eq!(
            err,
            ListingError::UnexpectedDate {
                name: gptk,
                date: odd.into()
            },
            "{odd:?}"
        );
    }
    let release = one_release(entry(&name("4.0"), "12/31/99 23:59", &path("a")));
    assert_eq!(
        release.date,
        ListingDate {
            year: 2099,
            month: 12,
            day: 31,
            hour: 23,
            minute: 59,
        }
    );
}

#[test]
fn a_file_that_is_not_a_plain_disk_image_path_is_refused_naming_it() {
    for odd in [
        "Developer_Tools/Sample/Sample.dmg",
        "/Developer_Tools/Sample/Sample.pkg",
        "/Developer_Tools/Sample/Sample.dmg.zip",
        "/Developer_Tools/Sample Kit/Sample.dmg",
        "/Developer_Tools/Sample/Sample.dmg\\t",
        "/Developer_Tools/Sample/\\u0007.dmg",
        "/Developer_Tools/Sample/\u{e9}.dmg",
        "/Developer_Tools/Sample/Sample.dmg?x=.dmg",
        "/Developer_Tools/Sample/Sample.dmg#.dmg",
        "/Developer_Tools/../Sample.dmg",
        "/../Sample.dmg",
    ] {
        let gptk = name("4.0");
        let err = error(&[entry(&gptk, "1/1/26 0:00", odd)]);
        let ListingError::UnexpectedPath { name, path } = &err else {
            panic!("{odd:?}: {err:?}");
        };
        assert_eq!(name, &gptk);
        assert!(
            !path.is_empty() && err.to_string().contains(path.as_str()),
            "{err}"
        );
    }
    for fine in [
        "/Developer_Tools/Sample/Sample.DMG",
        "/Developer_Tools/Sample..1/Sample...dmg",
        "/Developer_Tools/Sample-Kit_4.0~b3/AZaz09.dmg",
    ] {
        let release = one_release(entry(&name("4.0"), "1/1/26 0:00", fine));
        assert_eq!(release.remote_path, fine);
    }
}

#[test]
fn a_path_with_a_character_the_download_query_would_read_differently_is_refused() {
    // `"` and `\` are left out: they cannot stand bare in the JSON fixture.
    for c in "&=+%;?#!$'()*,:@[]{}|^`<>".chars() {
        let odd = format!("/Developer_Tools/Sample{c}x/Sample.dmg");
        let err = error(&[entry(&name("4.0"), "1/1/26 0:00", &odd)]);
        assert!(
            matches!(&err, ListingError::UnexpectedPath { path, .. } if path == &odd),
            "{c:?}: {err:?}"
        );
    }
}

#[test]
fn a_listing_that_is_not_json_names_apple_s_own_listing() {
    assert_eq!(
        AppleError::listing_not_json(200, Some("text/html;charset=UTF-8".into())).to_string(),
        "Apple asks to sign in again. The downloads listing at \
         developer.apple.com/services-account/QH65B2/downloadws/listDownloads.action answered \
         HTTP 200 with Content-Type \"text/html;charset=UTF-8\", not JSON."
    );
}

#[test]
fn a_listing_with_a_file_that_is_no_disk_image_names_both() {
    assert_eq!(
        AppleError::listing_with_file("GPTK 9".into(), "/a/gptk.zip".into()).to_string(),
        "Apple lists \"GPTK 9\" with the file \"/a/gptk.zip\", which is not a disk image path."
    );
}

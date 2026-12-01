//! Cookies with made-up names and values.

use super::date::cookie_date;
use super::*;

/// A made-up "now": 2026-12-01 00:00:00 UTC.
const NOW: i64 = 1_796_083_200;

impl AppleCookies {
    fn absorb_now(&mut self, set_cookie: &str) -> Result<(), ()> {
        self.absorb(set_cookie, NOW)
    }
}

/// A made-up value that must never show in a message.
const SECRET: &str = "made-up-secret-7f3a";

fn jar(pairs: &[(&str, &str)]) -> AppleCookies {
    AppleCookies::new(pairs.iter().copied()).unwrap()
}

#[test]
fn the_header_joins_cookies_in_order() {
    let cookies = jar(&[("myacinfo", "abc"), ("dslang", "GB-EN")]);
    assert_eq!(
        cookies.header().as_deref(),
        Some("myacinfo=abc; dslang=GB-EN")
    );
    assert_eq!(cookies.names().collect::<Vec<_>>(), ["myacinfo", "dslang"]);
}

#[test]
fn no_cookies_send_no_header() {
    assert_eq!(jar(&[]).header(), None);
}

#[test]
fn a_device_trust_cookie_is_sent_in_double_quotes_once() {
    let cookies = jar(&[("DES5a1b", "HSARMTKN"), ("xDESy", "\"q\""), ("des", "low")]);
    assert_eq!(
        cookies.header().as_deref(),
        Some("DES5a1b=\"HSARMTKN\"; xDESy=\"q\"; des=low")
    );
}

#[test]
fn a_cookie_that_cannot_be_sent_as_it_is_is_refused_by_name_only() {
    for (name, value) in [
        ("", "v"),
        ("my acinfo", "v"),
        ("my;acinfo", "v"),
        ("myacinfo", "a b"),
        ("myacinfo", "a;b"),
        ("myacinfo", "a,b"),
        ("myacinfo", "a\\b"),
        ("myacinfo", "a\"b"),
        ("myacinfo", "\"a"),
        ("myacinfo", "a\u{7f}"),
        ("myacinfo", "a\nb"),
        ("myacinfo", "é"),
    ] {
        let value = format!("{value}{SECRET}");
        let error = AppleCookies::new([(name, value.as_str())]).unwrap_err();
        let AppleError::InvalidCookie { name: named } = &error else {
            panic!("{name:?}: {error:?}");
        };
        assert_eq!(named, name);
        assert!(!format!("{error} {error:?}").contains(SECRET), "{error:?}");
    }
}

#[test]
fn bare_quoted_and_empty_values_are_sent() {
    let cookies = jar(&[
        ("a", ""),
        ("b", "\"\""),
        ("c", "!#$%&'()*+-./:<=>?@[]^_`{|}~"),
    ]);
    assert_eq!(cookies.names().count(), 3);
}

#[test]
fn a_name_handed_in_twice_is_refused() {
    let error = AppleCookies::new([("dslang", "GB-EN"), ("dslang", SECRET)]).unwrap_err();
    assert!(matches!(&error, AppleError::DuplicateCookie { name } if name == "dslang"));
    assert!(!format!("{error} {error:?}").contains(SECRET));
}

#[test]
fn debug_shows_names_never_values() {
    let cookies = jar(&[("myacinfo", SECRET)]);
    assert_eq!(format!("{cookies:?}"), "AppleCookies([\"myacinfo\"])");
}

#[test]
fn a_set_cookie_adds_a_new_name_at_the_end() {
    let mut cookies = jar(&[("myacinfo", "abc")]);
    cookies
        .absorb_now("ADCDownloadAuth=tok; Path=/; Domain=apple.com; Max-Age=108000; Secure")
        .unwrap();
    assert_eq!(
        cookies.header().as_deref(),
        Some("myacinfo=abc; ADCDownloadAuth=tok")
    );
}

#[test]
fn a_set_cookie_replaces_a_known_name() {
    let mut cookies = jar(&[("a", "1"), ("b", "2")]);
    cookies.absorb_now(" a = 3 ").unwrap();
    assert_eq!(cookies.header().as_deref(), Some("b=2; a=3"));
}

#[test]
fn a_set_cookie_with_max_age_at_zero_or_below_removes_it() {
    for attributes in ["Max-Age=0", "max-age=-1", " MAX-AGE = 0 "] {
        let mut cookies = jar(&[("a", "1"), ("b", "2")]);
        cookies.absorb_now(&format!("a=; {attributes}")).unwrap();
        assert_eq!(cookies.header().as_deref(), Some("b=2"), "{attributes}");
    }
    for attributes in ["Max-Age=1", "Max-Age=soon", "Path=0", "Max-Age"] {
        let mut cookies = jar(&[]);
        cookies.absorb_now(&format!("a=1; {attributes}")).unwrap();
        assert_eq!(cookies.header().as_deref(), Some("a=1"), "{attributes}");
    }
}

#[test]
fn a_set_cookie_that_is_not_a_cookie_is_refused_and_changes_nothing() {
    for header in ["", "novalue", "=v", "a b=1", "a=b c"] {
        let mut cookies = jar(&[("a", "1")]);
        assert_eq!(cookies.absorb_now(header), Err(()), "{header:?}");
        assert_eq!(cookies.header().as_deref(), Some("a=1"), "{header:?}");
    }
}

#[test]
fn an_expires_in_the_past_removes_the_cookie_and_one_now_or_later_keeps_it() {
    for (expires, kept) in [
        ("Thu, 01 Jan 1970 00:00:00 GMT", false),
        ("Mon, 30 Nov 2026 23:59:59 GMT", false),
        ("Tue, 01 Dec 2026 00:00:00 GMT", true),
        ("Tue, 01-Dec-26 00:00:01 GMT", true),
        ("not a date", true),
    ] {
        let mut cookies = jar(&[("a", "1"), ("b", "2")]);
        cookies
            .absorb_now(&format!("a=3; Path=/; Expires={expires}"))
            .unwrap();
        let expected = if kept { "b=2; a=3" } else { "b=2" };
        assert_eq!(cookies.header().as_deref(), Some(expected), "{expires}");
    }
}

#[test]
fn max_age_wins_over_expires_whichever_comes_first() {
    for header in [
        "a=1; Expires=Thu, 01 Jan 1970 00:00:00 GMT; Max-Age=60",
        "a=1; Max-Age=60; Expires=Thu, 01 Jan 1970 00:00:00 GMT",
    ] {
        let mut cookies = jar(&[]);
        cookies.absorb_now(header).unwrap();
        assert_eq!(cookies.header().as_deref(), Some("a=1"), "{header}");
    }
    let mut cookies = jar(&[("a", "1")]);
    cookies
        .absorb_now("a=2; Expires=Wed, 01 Dec 2066 00:00:00 GMT; Max-Age=0")
        .unwrap();
    assert_eq!(cookies.header(), None);
}

#[test]
fn the_last_readable_max_age_or_expires_counts() {
    let cases = [
        ("a=1; Max-Age=0; Max-Age=60", true),
        ("a=1; Max-Age=60; Max-Age=0", false),
        ("a=1; Max-Age=0; Max-Age=soon", false),
        (
            "a=1; Expires=Thu, 01 Jan 1970 00:00:00 GMT; Expires=Wed, 01 Dec 2066 00:00:00 GMT",
            true,
        ),
        (
            "a=1; Expires=Wed, 01 Dec 2066 00:00:00 GMT; Expires=Thu, 01 Jan 1970 00:00:00 GMT",
            false,
        ),
        (
            "a=1; Expires=Thu, 01 Jan 1970 00:00:00 GMT; Expires=never",
            false,
        ),
    ];
    for (header, kept) in cases {
        let mut cookies = jar(&[]);
        cookies.absorb_now(header).unwrap();
        assert_eq!(cookies.header().is_some(), kept, "{header}");
    }
}

#[test]
fn max_age_is_read_as_an_optional_minus_then_digits() {
    for (age, kept) in [
        ("0", false),
        ("000", false),
        ("-0", false),
        ("-5", false),
        ("-99999999999999999999999", false),
        ("1", true),
        ("010", true),
        ("99999999999999999999999", true),
        ("+0", true),
        ("-", true),
        ("", true),
        ("0x", true),
        ("--1", true),
    ] {
        let mut cookies = jar(&[]);
        cookies.absorb_now(&format!("a=1; Max-Age={age}")).unwrap();
        assert_eq!(cookies.header().is_some(), kept, "{age:?}");
    }
}

#[test]
fn cookie_dates_are_read_in_every_form_servers_send() {
    for (text, seconds) in [
        ("Thu, 01 Jan 1970 00:00:00 GMT", 0),
        ("Wed, 21 Oct 2015 07:28:00 GMT", 1_445_412_480),
        ("Thursday, 01-Jan-70 00:00:01 GMT", 1),
        ("Sat, 01-Jan-00 00:00:00 GMT", 946_684_800),
        ("Fri, 31-Dec-99 23:59:59 GMT", 946_684_799),
        ("01 Jan 69 00:00:00", 3_124_224_000),
        ("Tue, 29 Feb 2028 12:00:00 GMT", 1_835_438_400),
        ("29 Feb 2000 0:0:0", 951_782_400),
        ("Sun Nov  6 08:49:37 1994", 784_111_777),
        ("1:2:3 2 january 1990", 631_242_123),
        ("1:2:3x 2nd JAN, 1990GMT", 631_242_123),
        ("01 Jan 1601 00:00:00", -11_644_473_600),
        ("01 Jan 1970 00:00:00 99", 0),
        ("1970 01 Jan 00:00:00", 0),
    ] {
        assert_eq!(cookie_date(text), Some(seconds), "{text:?}");
    }
}

#[test]
fn a_text_that_is_not_a_cookie_date_is_ignored() {
    for text in [
        "",
        "never",
        "Thu, 01 Jan 1970 GMT",
        "Thu, Jan 1970 00:00:00 GMT",
        "Thu, 01 1970 00:00:00 GMT",
        "Thu, 01 Jan 00:00:00 GMT",
        "Thu, 01 Ja 1970 00:00:00 GMT",
        "Thu, 01 Jan 20260 00:00:00 GMT",
        "Thu, 01 Jan 1 00:00:00 GMT",
        "Thu, 01 Jan 100 00:00:00 GMT",
        "01 Jan 1600 00:00:00",
        "01 Jan 1970 24:00:00",
        "01 Jan 1970 00:60:00",
        "01 Jan 1970 00:00:60",
        "01 Jan 1970 123:00:00",
        "01 Jan 1970 00:000:00",
        "01 Jan 1970 0x:00:00",
        "01 Jan 1970 00:00:000",
        "01 Jan 1970 00:00",
        "00 Jan 1970 00:00:00",
        "32 Jan 1970 00:00:00",
        "31 Apr 2026 00:00:00",
        "31 Jun 2026 00:00:00",
        "31 Sep 2026 00:00:00",
        "31 Nov 2026 00:00:00",
        "29 Feb 2026 00:00:00",
        "29 Feb 2100 00:00:00",
        "29 Feb 1900 00:00:00",
        "30 Feb 2028 00:00:00",
    ] {
        assert_eq!(cookie_date(text), None, "{text:?}");
    }
    for valid in [
        "31 Mar 2026 00:00:00",
        "31 May 2026 00:00:00",
        "31 Jul 2026 00:00:00",
        "31 Aug 2026 00:00:00",
        "31 Oct 2026 00:00:00",
        "31 Dec 2026 00:00:00",
        "30 Apr 2026 00:00:00",
        "28 Feb 2026 00:00:00",
        "29 Feb 2400 00:00:00",
    ] {
        assert!(cookie_date(valid).is_some(), "{valid:?}");
    }
}

#[test]
fn every_month_name_is_read_in_order() {
    let names = [
        "jan", "FEB", "Mar", "april", "may", "june", "july", "Aug", "sept", "oct", "nov", "dec",
    ];
    let starts: Vec<i64> = names
        .iter()
        .map(|month| cookie_date(&format!("1 {month} 2026 0:0:0")).unwrap())
        .collect();
    assert!(
        starts.windows(2).all(|pair| pair[0] < pair[1]),
        "{starts:?}"
    );
    assert_eq!(starts[11], cookie_date("1 Dec 2026 0:0:0").unwrap());
    assert_eq!(starts[11], NOW);
}

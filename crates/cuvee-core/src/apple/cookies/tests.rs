//! Cookies with made-up names and values.

use super::*;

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
        .absorb("ADCDownloadAuth=tok; Path=/; Domain=apple.com; Max-Age=108000; Secure")
        .unwrap();
    assert_eq!(
        cookies.header().as_deref(),
        Some("myacinfo=abc; ADCDownloadAuth=tok")
    );
}

#[test]
fn a_set_cookie_replaces_a_known_name() {
    let mut cookies = jar(&[("a", "1"), ("b", "2")]);
    cookies.absorb(" a = 3 ").unwrap();
    assert_eq!(cookies.header().as_deref(), Some("b=2; a=3"));
}

#[test]
fn a_set_cookie_with_max_age_at_zero_or_below_removes_it() {
    for attributes in ["Max-Age=0", "max-age=-1", " MAX-AGE = 0 "] {
        let mut cookies = jar(&[("a", "1"), ("b", "2")]);
        cookies.absorb(&format!("a=; {attributes}")).unwrap();
        assert_eq!(cookies.header().as_deref(), Some("b=2"), "{attributes}");
    }
    for attributes in ["Max-Age=1", "Max-Age=soon", "Path=0", "Max-Age"] {
        let mut cookies = jar(&[]);
        cookies.absorb(&format!("a=1; {attributes}")).unwrap();
        assert_eq!(cookies.header().as_deref(), Some("a=1"), "{attributes}");
    }
}

#[test]
fn a_set_cookie_that_is_not_a_cookie_is_refused_and_changes_nothing() {
    for header in ["", "novalue", "=v", "a b=1", "a=b c"] {
        let mut cookies = jar(&[("a", "1")]);
        assert_eq!(cookies.absorb(header), Err(()), "{header:?}");
        assert_eq!(cookies.header().as_deref(), Some("a=1"), "{header:?}");
    }
}

//! The client against a plain-HTTP server on this Mac that answers as
//! Apple's endpoints do. Nothing here reaches Apple; every cookie, name and
//! path is made up.

use std::net::TcpListener;
use std::thread;

use super::*;
use crate::apple::AppleCookie;
use crate::apple::GPTK_NAME_PREFIX;
use crate::apple::cookies::session;
use crate::testing::server::read_request;
use crate::testing::{Seen, Server, answer, redirect};

/// A made-up cookie value that must never show in a message.
const SECRET: &str = "made-up-secret-7f3a";
/// How long a test client waits on one read before giving up.
const STALL: Duration = Duration::from_secs(2);
/// A made-up "now": 2026-12-01 00:00:00 UTC.
const NOW: i64 = 1_796_083_200;

fn made_up_now() -> i64 {
    NOW
}

/// A made-up file path in the listing's shape.
const REMOTE_PATH: &str = "/Developer_Tools/Sample_Kit/Sample_Kit.dmg";

impl Server {
    fn client(&self) -> AppleClient {
        AppleClient::local(self.port, STALL).with_clock(made_up_now)
    }
}

fn json(body: &str) -> Vec<u8> {
    answer(
        200,
        &[("Content-Type", "application/json")],
        body.as_bytes(),
    )
}

fn html() -> Vec<u8> {
    answer(
        200,
        &[("Content-Type", "text/html; charset=utf-8")],
        b"<html>Sign in</html>",
    )
}

/// A listing with one GPTK release at [`REMOTE_PATH`].
fn listing() -> String {
    format!(
        r#"{{"resultCode":0,"downloads":[{{"name":"{GPTK_NAME_PREFIX}4.0 beta 3","dateModified":"11/30/26 18:19","files":[{{"remotePath":"{REMOTE_PATH}"}}]}}]}}"#
    )
}

fn cookies() -> AppleCookies {
    AppleCookies::new(session([("myacinfo", SECRET), ("DES5a1b", SECRET)])).unwrap()
}

/// What the cookies above send.
fn cookie_header() -> String {
    format!("myacinfo={SECRET}; DES5a1b=\"{SECRET}\"")
}

/// `size` bytes ending in a UDIF trailer.
fn disk_image(size: usize) -> Vec<u8> {
    let mut image: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
    let trailer = size - UDIF_TRAILER as usize;
    image[trailer..trailer + UDIF_MAGIC.len()].copy_from_slice(UDIF_MAGIC);
    image
}

fn release() -> GptkRelease {
    gptk_releases(listing().as_bytes()).unwrap().remove(0)
}

fn keep_going(_: DownloadProgress) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

/// Apple's download flow: the endpoint sets `ADCDownloadAuth` and
/// redirects to the CDN, which serves `image` only when that cookie comes
/// back and sends anything else to `/unauthorized/`.
fn apple_download(image: Vec<u8>) -> Server {
    apple_download_as(image, &[("Content-Type", "application/octet-stream")])
}

/// As [`apple_download`], the CDN sending `body` with `headers`.
fn apple_download_as(body: Vec<u8>, headers: &'static [(&'static str, &'static str)]) -> Server {
    Server::start(move |seen, port| {
        if seen.target.starts_with(DOWNLOAD_PATH) {
            let path = &seen.target[DOWNLOAD_PATH.len()..];
            redirect(
                302,
                &format!("http://127.0.0.1:{port}/cdn{path}"),
                Some("ADCDownloadAuth=adc-made-up; Path=/; Max-Age=108000"),
            )
        } else if seen
            .cookie
            .as_deref()
            .is_some_and(|c| c.contains("ADCDownloadAuth=adc-made-up"))
        {
            answer(200, headers, &body)
        } else {
            redirect(302, "/unauthorized/", None)
        }
    })
}

/// `bytes` gzipped, as a server sends them with `Content-Encoding: gzip`.
fn gzipped(bytes: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

/// A 200 answer of `body` with `headers`, delimited by the connection
/// closing rather than by a Content-Length, as Apple sends its listing.
fn closing(headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
    let mut out = String::from("HTTP/1.1 200 X\r\nConnection: close\r\n");
    for (name, value) in headers {
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    out.push_str("\r\n");
    let mut out = out.into_bytes();
    out.extend_from_slice(body);
    out
}

fn files_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_gzipped_listing_without_a_length_is_decoded_and_read() {
    let body = gzipped(listing().as_bytes());
    let server = Server::start(move |_, _| {
        closing(
            &[
                ("Content-Type", "application/json"),
                ("Content-Encoding", "gzip"),
            ],
            &body,
        )
    });
    let releases = server.client().list_releases(&mut cookies()).unwrap();
    assert_eq!(releases, [release()]);
}

#[test]
fn the_listing_asks_for_gzip_and_every_request_of_a_download_for_identity() {
    let server = Server::start(|_, _| json(&listing()));
    server.client().list_releases(&mut cookies()).unwrap();
    assert_eq!(server.seen()[0].header("accept-encoding"), Some("gzip"));

    let server = apple_download(disk_image(CHUNK));
    let dir = tempfile::tempdir().unwrap();
    server
        .client()
        .download(
            &mut cookies(),
            &release(),
            &dir.path().join("gptk.dmg"),
            &mut keep_going,
        )
        .unwrap();
    let asked: Vec<_> = server
        .seen()
        .iter()
        .map(|seen| seen.header("accept-encoding").map(str::to_owned))
        .collect();
    assert_eq!(asked, [Some("identity".into()), Some("identity".into())]);
}

#[test]
fn the_listing_is_posted_with_the_cookies_and_read() {
    let server = Server::start(|_, _| json(&listing()));
    let releases = server.client().list_releases(&mut cookies()).unwrap();
    assert_eq!(releases, [release()]);
    let seen = server.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].method, "POST");
    assert_eq!(seen[0].target, LISTING_PATH);
    assert_eq!(seen[0].cookie, Some(cookie_header()));
}

#[test]
fn no_cookies_send_no_cookie_header() {
    let server = Server::start(|_, _| json(&listing()));
    server
        .client()
        .list_releases(&mut AppleCookies::default())
        .unwrap();
    assert_eq!(server.seen()[0].cookie, None);
}

#[test]
fn the_engine_lists_through_its_client() {
    let server = Server::start(|_, _| json(&listing()));
    let engine = crate::Engine::new(crate::Paths::under_home(Path::new("/nonexistent")))
        .with_apple(server.client());
    assert_eq!(
        engine.list_gptk_releases(&mut cookies()).unwrap(),
        [release()]
    );
}

/// Where the test server answers the listing, as a message names it.
fn listing_place() -> String {
    format!("127.0.0.1{LISTING_PATH}")
}

/// What Apple refused, and its sentence, which never carries a cookie's
/// value.
fn refusal(error: AppleError) -> (AppleRefusal, String) {
    let sentence = error.to_string();
    assert!(!sentence.contains(SECRET), "{sentence}");
    let AppleError::SignInNeeded(refusal) = error else {
        panic!("{error:?}");
    };
    (refusal, sentence)
}

#[test]
fn a_sign_in_page_asks_to_sign_in_again_naming_its_status_and_type() {
    let server = Server::start(|_, _| html());
    let error = server.client().list_releases(&mut cookies()).unwrap_err();
    assert_eq!(
        refusal(error),
        (
            AppleRefusal::NotJson {
                at: listing_place(),
                status: 200,
                content_type: Some("text/html; charset=utf-8".into()),
            },
            format!(
                "Apple asks to sign in again. The downloads listing at {} answered HTTP 200 \
                 with Content-Type \"text/html; charset=utf-8\", not JSON.",
                listing_place()
            )
        )
    );
}

#[test]
fn an_answer_with_no_type_that_is_not_json_says_it_had_none() {
    let server = Server::start(|_, _| answer(200, &[], b"<html>"));
    let error = server.client().list_releases(&mut cookies()).unwrap_err();
    assert_eq!(
        refusal(error),
        (
            AppleRefusal::NotJson {
                at: listing_place(),
                status: 200,
                content_type: None,
            },
            format!(
                "Apple asks to sign in again. The downloads listing at {} answered HTTP 200 \
                 with no Content-Type, not JSON.",
                listing_place()
            )
        )
    );
}

#[test]
fn a_failed_result_code_asks_to_sign_in_again_naming_the_code_and_apple_s_words() {
    let server =
        Server::start(|_, _| json(r#"{"resultCode":1200,"resultString":"Made-up refusal."}"#));
    let error = server.client().list_releases(&mut cookies()).unwrap_err();
    assert_eq!(
        refusal(error),
        (
            AppleRefusal::ResultCode {
                at: listing_place(),
                code: 1200,
                result_string: Some("Made-up refusal.".into()),
                user_string: None,
            },
            format!(
                "Apple asks to sign in again. The downloads listing at {} answered with \
                 result code 1200 (resultString \"Made-up refusal.\").",
                listing_place()
            )
        )
    );
}

#[test]
fn a_redirect_to_unauthorized_asks_to_sign_in_again_naming_both_places() {
    let server = Server::start(|_, _| redirect(302, "/unauthorized/?next=made-up-query", None));
    let error = server.client().list_releases(&mut cookies()).unwrap_err();
    let (refused, sentence) = refusal(error);
    assert_eq!(
        refused,
        AppleRefusal::Unauthorized {
            from: listing_place(),
            status: 302,
            to: "127.0.0.1/unauthorized/".into(),
        }
    );
    assert_eq!(
        sentence,
        format!(
            "Apple asks to sign in again. {} redirected (HTTP 302) to 127.0.0.1/unauthorized/.",
            listing_place()
        )
    );
    assert_eq!(server.seen().len(), 1);
}

#[test]
fn a_listing_without_files_or_without_gptk_says_which() {
    let not_entitled = format!(
        r#"{{"resultCode":0,"downloads":[{{"name":"{GPTK_NAME_PREFIX}4.0","dateModified":"1/1/26 0:00"}}]}}"#
    );
    let server = Server::start(move |_, _| json(&not_entitled));
    let error = server.client().list_releases(&mut cookies()).unwrap_err();
    assert!(matches!(error, AppleError::NotEntitled), "{error:?}");

    let server = Server::start(|_, _| json(r#"{"resultCode":0,"downloads":[]}"#));
    let error = server.client().list_releases(&mut cookies()).unwrap_err();
    assert!(matches!(error, AppleError::NoGptkListed), "{error:?}");
}

#[test]
fn a_listing_of_an_unexpected_shape_is_refused_with_the_listing_s_sentence() {
    let server = Server::start(|_, _| json(r#"{"resultCode":0}"#));
    let error = server.client().list_releases(&mut cookies()).unwrap_err();
    let AppleError::UnexpectedListing(inner) = &error else {
        panic!("{error:?}");
    };
    assert_eq!(error.to_string(), inner.to_string());
}

#[test]
fn a_listing_larger_than_the_limit_is_refused() {
    let server = Server::start(|_, _| json(&" ".repeat(LISTING_LIMIT as usize + 1)));
    let error = server.client().list_releases(&mut cookies()).unwrap_err();
    assert!(
        matches!(error, AppleError::ListingTooLarge { limit } if limit == LISTING_LIMIT),
        "{error:?}"
    );
    let server = Server::start(|_, _| {
        let mut body = listing();
        body.push_str(&" ".repeat(LISTING_LIMIT as usize - body.len()));
        json(&body)
    });
    assert_eq!(
        server.client().list_releases(&mut cookies()).unwrap(),
        [release()]
    );
}

#[test]
fn an_error_status_is_refused_naming_it_and_where() {
    let server = Server::start(|_, _| answer(503, &[], b"busy"));
    let error = server.client().list_releases(&mut cookies()).unwrap_err();
    assert!(
        matches!(&error, AppleError::UnexpectedStatus { status: 503, at } if at == &format!("127.0.0.1{LISTING_PATH}")),
        "{error:?}"
    );
}

#[test]
fn a_redirect_is_followed_as_a_get_carrying_the_cookies_it_set() {
    let server = Server::start(|seen, _| {
        if seen.target == LISTING_PATH {
            redirect(302, "/signin?next=x", Some("aasp=made-up; Path=/"))
        } else {
            html()
        }
    });
    let error = server.client().list_releases(&mut cookies()).unwrap_err();
    assert!(
        matches!(&error, AppleError::SignInNeeded(AppleRefusal::NotJson { at, .. }) if at == "127.0.0.1/signin"),
        "{error:?}"
    );
    let seen = server.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[1].method, "GET");
    assert_eq!(seen[1].target, "/signin?next=x");
    assert_eq!(
        seen[1].cookie,
        Some(format!("{}; aasp=made-up", cookie_header()))
    );
}

#[test]
fn a_307_or_308_redirect_keeps_the_post() {
    for status in [307, 308] {
        let server = Server::start(move |seen, port| {
            if seen.target == LISTING_PATH {
                redirect(status, &format!("http://127.0.0.1:{port}/moved"), None)
            } else {
                json(&listing())
            }
        });
        server.client().list_releases(&mut cookies()).unwrap();
        let seen = server.seen();
        assert_eq!(
            (seen[1].method.as_str(), seen[1].target.as_str()),
            ("POST", "/moved"),
            "{status}"
        );
    }
}

#[test]
fn a_redirect_off_the_trusted_addresses_is_refused_before_it_is_requested() {
    for location in [
        "http://localhost:{port}/x",
        "https://127.0.0.1:{port}/x",
        "http://127.0.0.1:1/x",
        "http://127.0.0.1.evil.example:{port}/x",
    ] {
        let server = Server::start(move |_, port| {
            redirect(302, &location.replace("{port}", &port.to_string()), None)
        });
        let error = server.client().list_releases(&mut cookies()).unwrap_err();
        assert!(
            matches!(error, AppleError::UntrustedRedirect { .. }),
            "{location}: {error:?}"
        );
        assert_eq!(server.seen().len(), 1, "{location}");
    }
}

#[test]
fn a_redirect_that_cannot_be_followed_is_refused() {
    for location in [
        None,
        Some("relative/path"),
        Some("//127.0.0.1/x"),
        Some("127.0.0.1:1"),
        Some("http://"),
    ] {
        let server = Server::start(move |_, _| match location {
            Some(location) => redirect(302, location, None),
            None => answer(302, &[], b""),
        });
        let error = server.client().list_releases(&mut cookies()).unwrap_err();
        assert!(
            matches!(&error, AppleError::UnreadableRedirect { at } if at == &format!("127.0.0.1{LISTING_PATH}")),
            "{location:?}: {error:?}"
        );
    }
}

#[test]
fn redirects_stop_after_the_limit() {
    let server = Server::start(|seen, _| redirect(302, &format!("{}x", seen.target), None));
    let error = server.client().list_releases(&mut cookies()).unwrap_err();
    assert!(
        matches!(
            &error,
            AppleError::TooManyRedirects {
                max: MAX_REDIRECTS,
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(server.seen().len(), MAX_REDIRECTS as usize + 1);
}

#[test]
fn a_set_cookie_that_cannot_be_read_is_refused() {
    let server = Server::start(|_, _| {
        answer(
            200,
            &[("Set-Cookie", &format!("broken {SECRET}"))],
            listing().as_bytes(),
        )
    });
    let error = server.client().list_releases(&mut cookies()).unwrap_err();
    assert!(
        matches!(error, AppleError::UnreadableCookie { .. }),
        "{error:?}"
    );
}

#[test]
fn a_server_that_cannot_be_reached_is_a_network_error() {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let error = AppleClient::local(port, STALL)
        .list_releases(&mut cookies())
        .unwrap_err();
    assert!(
        matches!(&error, AppleError::Network { at, .. } if at == &format!("127.0.0.1{LISTING_PATH}")),
        "{error:?}"
    );
}

#[test]
fn a_gzipped_disk_image_is_decoded_with_progress_that_counts_the_decoded_bytes() {
    let image = disk_image(3 * CHUNK + 700);
    let server = apple_download_as(
        gzipped(&image),
        &[
            ("Content-Type", "application/octet-stream"),
            ("Content-Encoding", "gzip"),
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("gptk.dmg");
    let mut reports = Vec::new();
    let outcome = server
        .client()
        .download(&mut cookies(), &release(), &to, &mut |p| {
            reports.push(p);
            ControlFlow::Continue(())
        })
        .unwrap();
    assert_eq!(outcome, Download::Complete);
    assert_eq!(fs::read(&to).unwrap(), image);
    // ureq drops the compressed Content-Length when it decodes, so no total
    // is reported that the decoded bytes would run past.
    assert!(reports.iter().all(|p| p.total.is_none()), "{reports:?}");
    assert_eq!(reports.last().map(|p| p.received), Some(image.len() as u64));
}

#[test]
fn the_disk_image_is_downloaded_through_the_endpoint_and_the_cdn() {
    let image = disk_image(3 * CHUNK + 700);
    let server = apple_download(image.clone());
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("Downloads").join("gptk.dmg");
    let mut reports = Vec::new();
    let outcome = server
        .client()
        .download(&mut cookies(), &release(), &to, &mut |p| {
            reports.push(p);
            ControlFlow::Continue(())
        })
        .unwrap();
    assert_eq!(outcome, Download::Complete);
    assert_eq!(fs::read(&to).unwrap(), image);
    assert_eq!(files_in(&dir.path().join("Downloads")), ["gptk.dmg"]);
    let total = Some(image.len() as u64);
    assert_eq!(
        reports.last(),
        Some(&DownloadProgress {
            received: image.len() as u64,
            total
        })
    );
    assert!(reports.len() >= 2, "{reports:?}");
    assert!(reports.windows(2).all(|w| w[0].received < w[1].received));

    let seen = server.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].target, format!("{DOWNLOAD_PATH}{REMOTE_PATH}"));
    assert_eq!(seen[0].cookie, Some(cookie_header()));
    assert_eq!(seen[1].target, format!("/cdn{REMOTE_PATH}"));
    assert_eq!(
        seen[1].cookie,
        Some(format!("{}; ADCDownloadAuth=adc-made-up", cookie_header()))
    );
}

#[test]
fn a_cdn_refusal_or_a_page_instead_of_the_image_asks_to_sign_in_again() {
    let server = Server::start(|seen, _| {
        if seen.target.starts_with(DOWNLOAD_PATH) {
            redirect(302, "/cdn/x.dmg", None)
        } else {
            redirect(302, "/unauthorized/", None)
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("gptk.dmg");
    let error = server
        .client()
        .download(&mut cookies(), &release(), &to, &mut keep_going)
        .unwrap_err();
    assert_eq!(
        refusal(error).0,
        AppleRefusal::Unauthorized {
            from: "127.0.0.1/cdn/x.dmg".into(),
            status: 302,
            to: "127.0.0.1/unauthorized/".into(),
        }
    );
    assert_eq!(server.seen().len(), 2);

    let server = Server::start(|_, _| html());
    let error = server
        .client()
        .download(&mut cookies(), &release(), &to, &mut keep_going)
        .unwrap_err();
    assert_eq!(
        refusal(error),
        (
            AppleRefusal::WebPage {
                at: "127.0.0.1/services-account/download".into(),
                status: 200,
                content_type: Some("text/html; charset=utf-8".into()),
            },
            "Apple asks to sign in again. The download at 127.0.0.1/services-account/download \
             answered HTTP 200 with Content-Type \"text/html; charset=utf-8\", not a disk image."
                .into()
        )
    );
    assert!(files_in(dir.path()).is_empty());
}

#[test]
fn a_file_that_is_not_a_disk_image_is_refused_and_removed() {
    let short = vec![b'k'; UDIF_TRAILER as usize - 1];
    let mut unmarked = disk_image(CHUNK);
    unmarked[CHUNK - UDIF_TRAILER as usize] = b'x';
    let mut late = vec![0; CHUNK];
    late[CHUNK - UDIF_TRAILER as usize + 1..][..4].copy_from_slice(UDIF_MAGIC);
    for body in [short, unmarked, late] {
        let server = apple_download(body);
        let dir = tempfile::tempdir().unwrap();
        let error = server
            .client()
            .download(
                &mut cookies(),
                &release(),
                &dir.path().join("gptk.dmg"),
                &mut keep_going,
            )
            .unwrap_err();
        assert!(
            matches!(&error, AppleError::NotADiskImage { at } if at == &format!("127.0.0.1/cdn{REMOTE_PATH}")),
            "{error:?}"
        );
        assert!(files_in(dir.path()).is_empty());
    }
}

#[test]
fn a_disk_image_of_exactly_the_trailer_is_accepted() {
    let server = apple_download(disk_image(UDIF_TRAILER as usize));
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("gptk.dmg");
    let outcome = server
        .client()
        .download(&mut cookies(), &release(), &to, &mut keep_going)
        .unwrap();
    assert_eq!(outcome, Download::Complete);
}

#[test]
fn a_cancelled_download_leaves_nothing_behind() {
    let server = apple_download(disk_image(4 * CHUNK));
    let dir = tempfile::tempdir().unwrap();
    let mut calls = 0;
    let outcome = server
        .client()
        .download(
            &mut cookies(),
            &release(),
            &dir.path().join("gptk.dmg"),
            &mut |_| {
                calls += 1;
                ControlFlow::Break(())
            },
        )
        .unwrap();
    assert_eq!(outcome, Download::Cancelled);
    assert_eq!(calls, 1);
    assert!(files_in(dir.path()).is_empty());
}

#[test]
fn a_download_cut_short_is_a_network_error_and_leaves_nothing_behind() {
    let server = Server::start(|_, _| {
        let mut out =
            b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 4096\r\n\r\n".to_vec();
        out.extend_from_slice(&[7; 600]);
        out
    });
    let dir = tempfile::tempdir().unwrap();
    let error = server
        .client()
        .download(
            &mut cookies(),
            &release(),
            &dir.path().join("gptk.dmg"),
            &mut keep_going,
        )
        .unwrap_err();
    assert!(matches!(error, AppleError::Network { .. }), "{error:?}");
    assert!(files_in(dir.path()).is_empty());
}

#[test]
fn a_destination_that_cannot_be_written_is_an_io_error() {
    let server = apple_download(disk_image(UDIF_TRAILER as usize));
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("file");
    fs::write(&file, b"").unwrap();
    let error = server
        .client()
        .download(
            &mut cookies(),
            &release(),
            &file.join("gptk.dmg"),
            &mut keep_going,
        )
        .unwrap_err();
    assert!(
        matches!(&error, AppleError::Io { path, .. } if path == &file),
        "{error:?}"
    );
}

#[test]
fn a_release_whose_path_is_not_a_disk_image_path_is_refused_before_any_request() {
    let server = apple_download(disk_image(UDIF_TRAILER as usize));
    let dir = tempfile::tempdir().unwrap();
    for path in ["/Sample/../x.dmg", "/Sample/é.dmg", "/Sample/a\"b.dmg"] {
        let mut odd = release();
        odd.remote_path = path.into();
        let error = server
            .client()
            .download(
                &mut cookies(),
                &odd,
                &dir.path().join("gptk.dmg"),
                &mut keep_going,
            )
            .unwrap_err();
        assert!(
            matches!(&error, AppleError::UnexpectedListing(ListingError::UnexpectedPath { path: p, .. }) if p == path),
            "{path}: {error:?}"
        );
    }
    assert!(server.seen().is_empty());
}

#[test]
fn the_client_talks_to_developer_apple_com_over_https() {
    let client = AppleClient::new();
    assert_eq!(client.origin, "https://developer.apple.com");
    assert_eq!(client.trust, AppleClient::default().trust);
    let trust = client.trust;
    for allowed in [
        "https://developer.apple.com/x",
        "https://download.developer.apple.com/x",
        "https://apple.com/x",
        "https://developer.apple.com:443/x",
    ] {
        assert!(trust.allows(&allowed.parse().unwrap()), "{allowed}");
    }
    for refused in [
        "http://developer.apple.com/x",
        "https://developer.apple.com:8443/x",
        "https://evilapple.com/x",
        "https://apple.com.evil.example/x",
        "https://developer.apple.co/x",
        "/x",
    ] {
        assert!(!trust.allows(&refused.parse().unwrap()), "{refused}");
    }
}

#[test]
fn no_message_ever_carries_a_cookie_value() {
    let mut errors = Vec::new();
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("gptk.dmg");
    let echo_cookie = |status: u16| {
        move |seen: &Seen, _: u16| {
            let cookie = seen.cookie.clone().unwrap_or_default();
            answer(status, &[("X-Echo", &cookie)], cookie.as_bytes())
        }
    };
    for status in [200, 401, 500] {
        let server = Server::start(echo_cookie(status));
        errors.push(server.client().list_releases(&mut cookies()).unwrap_err());
        errors.push(
            server
                .client()
                .download(&mut cookies(), &release(), &to, &mut keep_going)
                .unwrap_err(),
        );
    }
    let server =
        Server::start(|_, _| redirect(302, &format!("http://localhost/x?c={SECRET}"), None));
    errors.push(server.client().list_releases(&mut cookies()).unwrap_err());
    let server =
        Server::start(|_, _| answer(200, &[("Set-Cookie", &format!("broken {SECRET}"))], b""));
    errors.push(server.client().list_releases(&mut cookies()).unwrap_err());
    let server = Server::start(|seen, _| {
        redirect(302, &format!("/r?c={SECRET}{}", seen.target.len()), None)
    });
    errors.push(server.client().list_releases(&mut cookies()).unwrap_err());
    errors.push(AppleCookies::new(session([("bad name", SECRET)])).unwrap_err());

    assert!(errors.len() >= 10);
    for error in errors {
        let shown = format!("{error} | {error:?}");
        assert!(!shown.contains(SECRET), "{shown}");
    }
}

#[test]
fn a_download_that_stalls_fails_after_the_stall_timeout_and_leaves_nothing_behind() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            read_request(&stream);
            let mut head =
                b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 4096\r\n\r\n".to_vec();
            head.extend_from_slice(&[7; 600]);
            let _ = stream.write_all(&head);
            // Holds the connection open with the body unfinished.
            thread::sleep(STALL * 5);
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let started = std::time::Instant::now();
    let error = AppleClient::local(port, STALL)
        .download(
            &mut cookies(),
            &release(),
            &dir.path().join("gptk.dmg"),
            &mut keep_going,
        )
        .unwrap_err();
    assert!(matches!(error, AppleError::Network { .. }), "{error:?}");
    assert!(started.elapsed() < STALL * 4, "{:?}", started.elapsed());
    assert!(files_in(dir.path()).is_empty());
}

#[test]
fn a_cookie_apple_expires_on_a_hop_is_not_sent_on_the_next() {
    let server = Server::start(|seen, _| {
        if seen.target == LISTING_PATH {
            answer(
                302,
                &[
                    ("Location", "/next"),
                    (
                        "Set-Cookie",
                        "myacinfo=; Path=/; Expires=Wed, 01 Jan 2020 00:00:00 GMT",
                    ),
                    (
                        "Set-Cookie",
                        "kept=1; Path=/; Expires=Thu, 01 Jan 2099 00:00:00 GMT",
                    ),
                ],
                b"",
            )
        } else {
            json(&listing())
        }
    });
    server.client().list_releases(&mut cookies()).unwrap();
    assert_eq!(
        server.seen()[1].cookie,
        Some(format!("DES5a1b=\"{SECRET}\"; kept=1"))
    );
}

fn renewal() -> (&'static str, &'static str) {
    ("Set-Cookie", "myacinfo=renewed; Path=/; Max-Age=3600")
}

/// The made-up `myacinfo` after [`renewal`], for the host that set it.
fn renewed() -> AppleCookie {
    AppleCookie {
        name: "myacinfo".into(),
        value: "renewed".into(),
        domain: "127.0.0.1".into(),
        path: "/".into(),
        expires: Some(NOW + 3600),
    }
}

#[test]
fn cookies_come_back_renewed_added_and_deleted_as_apple_left_them() {
    let server = Server::start(|_, _| {
        answer(
            200,
            &[
                ("Content-Type", "application/json"),
                renewal(),
                ("Set-Cookie", "DES5a1b=; Path=/; Max-Age=0"),
                (
                    "Set-Cookie",
                    "dslang=GB-EN; Path=/; Expires=Wed, 01 Dec 2027 00:00:00 GMT",
                ),
            ],
            listing().as_bytes(),
        )
    });
    let untouched = AppleCookie {
        name: "untouched".into(),
        value: SECRET.into(),
        domain: "apple.com".into(),
        path: "/account".into(),
        expires: Some(NOW + 100),
    };
    let mut handed: Vec<AppleCookie> = cookies().iter().cloned().collect();
    handed.push(untouched.clone());
    let mut jar = AppleCookies::new(handed).unwrap();
    server.client().list_releases(&mut jar).unwrap();
    let dslang = AppleCookie {
        name: "dslang".into(),
        value: "GB-EN".into(),
        domain: "127.0.0.1".into(),
        path: "/".into(),
        expires: Some(1_827_619_200),
    };
    assert_eq!(
        jar.iter().cloned().collect::<Vec<_>>(),
        [untouched, renewed(), dslang]
    );
}

#[test]
fn a_failed_call_still_hands_back_what_apple_set_before_it_failed() {
    let listings: [fn(&Seen, u16) -> Vec<u8>; 3] = [
        |seen, _| {
            if seen.target == LISTING_PATH {
                answer(302, &[("Location", "/next"), renewal()], b"")
            } else {
                answer(500, &[], b"")
            }
        },
        |_, _| answer(302, &[("Location", "/unauthorized/"), renewal()], b""),
        |_, _| answer(200, &[("Content-Type", "text/html"), renewal()], b"<html>"),
    ];
    for route in listings {
        let server = Server::start(route);
        let mut jar = cookies();
        server.client().list_releases(&mut jar).unwrap_err();
        assert_eq!(jar.iter().last(), Some(&renewed()), "{:?}", server.seen());
    }
    let server =
        Server::start(|_, _| answer(200, &[("Content-Type", "text/html"), renewal()], b"<html>"));
    let dir = tempfile::tempdir().unwrap();
    let mut jar = cookies();
    let error = server
        .client()
        .download(
            &mut jar,
            &release(),
            &dir.path().join("x.dmg"),
            &mut keep_going,
        )
        .unwrap_err();
    assert!(
        matches!(
            error,
            AppleError::SignInNeeded(AppleRefusal::WebPage { .. })
        ),
        "{error:?}"
    );
    assert_eq!(jar.iter().last(), Some(&renewed()));
}

#[test]
fn a_cookie_past_its_expiry_is_not_sent_and_one_expiring_now_is() {
    let server = Server::start(|_, _| json(&listing()));
    let at = |name: &str, expires| AppleCookie {
        name: name.into(),
        value: "v".into(),
        domain: "apple.com".into(),
        path: "/".into(),
        expires: Some(expires),
    };
    let mut jar = AppleCookies::new([at("old", NOW - 1), at("now", NOW)]).unwrap();
    server.client().list_releases(&mut jar).unwrap();
    assert_eq!(server.seen()[0].cookie.as_deref(), Some("now=v"));
}

#[test]
fn a_cookie_set_without_a_domain_or_path_comes_back_for_the_host_and_every_path() {
    let server = Server::start(|_, _| {
        answer(
            200,
            &[
                ("Content-Type", "application/json"),
                ("Set-Cookie", "acn01=made-up"),
            ],
            listing().as_bytes(),
        )
    });
    let mut jar = AppleCookies::default();
    server.client().list_releases(&mut jar).unwrap();
    let set = AppleCookie {
        name: "acn01".into(),
        value: "made-up".into(),
        domain: "127.0.0.1".into(),
        path: "/".into(),
        expires: None,
    };
    assert_eq!(jar.iter().cloned().collect::<Vec<_>>(), [set]);
}

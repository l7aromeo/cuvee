//! A release download against two servers on this Mac, one standing in
//! for github.com and one for GitHub's asset host. Nothing reaches GitHub.

use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::*;
use crate::github::ReleaseAsset;
use crate::testing::{Server, answer, redirect};

const TAG: &str = "v0.80";
const PAGE: &str = "/3Shain/dxmt/releases/download/v0.80/dxmt-v0.80-builtin.tar.gz";
/// The asset host's address carries a signed token in its query.
const SIGNED: &str = "/assets/300?sig=madeup-secret";

/// A made-up archive, more than two read chunks long.
fn archive() -> Vec<u8> {
    (0..150_000u32).map(|i| (i % 251) as u8).collect()
}

fn release(body: &[u8]) -> DxmtRelease {
    DxmtRelease {
        tag: TAG.into(),
        published: "2026-04-23T10:52:06Z".into(),
        prerelease: false,
        asset: ReleaseAsset {
            id: 300,
            name: "dxmt-v0.80-builtin.tar.gz".into(),
            size: body.len() as u64,
            sha256: Some(digest::sha256_hex(body)),
        },
    }
}

/// github.com, redirecting the release page to the asset host, which
/// serves `served`.
struct GitHub {
    web: Server,
    assets: Server,
}

fn github(served: Vec<u8>) -> GitHub {
    let assets = Server::start(move |seen, _| {
        if seen.target == SIGNED {
            answer(
                200,
                &[("Content-Type", "application/octet-stream")],
                &served,
            )
        } else {
            answer(404, &[], b"")
        }
    });
    let asset_port = assets.port;
    let web = Server::start(move |seen, _| {
        if seen.target == PAGE {
            redirect(302, &format!("http://127.0.0.1:{asset_port}{SIGNED}"), None)
        } else {
            answer(404, &[], b"")
        }
    });
    GitHub { web, assets }
}

fn client(server: &Server) -> GithubClient {
    GithubClient::local(server.port, Duration::from_secs(2))
}

struct Place {
    _dir: tempfile::TempDir,
    to: PathBuf,
}

impl Place {
    fn new() -> Place {
        let dir = tempfile::tempdir().unwrap();
        let to = dir
            .path()
            .join("Downloads")
            .join("dxmt-v0.80-builtin.tar.gz");
        Place { _dir: dir, to }
    }

    fn part(&self) -> PathBuf {
        let mut path = self.to.as_os_str().to_owned();
        path.push(".part");
        path.into()
    }

    /// Nothing at the destination and no `.part` beside it.
    fn assert_empty(&self) {
        assert!(!self.to.exists());
        assert!(!self.part().exists());
    }
}

fn keep_going(_: DownloadProgress) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

#[test]
fn the_archive_arrives_through_github_s_redirect_and_is_checked() {
    let body = archive();
    let gh = github(body.clone());
    let place = Place::new();
    let mut seen = Vec::new();
    let done = client(&gh.web)
        .download_release(&release(&body), &place.to, &mut |now| {
            seen.push(now);
            ControlFlow::Continue(())
        })
        .unwrap();
    assert_eq!(done, Download::Complete);
    assert_eq!(std::fs::read(&place.to).unwrap(), body);
    assert!(!place.part().exists());
    assert_eq!(
        seen.last(),
        Some(&DownloadProgress {
            received: body.len() as u64,
            total: Some(body.len() as u64),
        })
    );
    assert!(seen.len() > 1, "{seen:?}");
    assert_eq!(gh.web.seen().len(), 1);
    let asked = &gh.assets.seen()[0];
    assert_eq!(asked.target, SIGNED);
    assert_eq!(asked.header("authorization"), None);
}

#[test]
fn an_archive_whose_checksum_differs_is_not_kept() {
    let body = archive();
    let mut altered = body.clone();
    altered[70_000] ^= 1;
    let gh = github(altered);
    let place = Place::new();
    let error = client(&gh.web)
        .download_release(&release(&body), &place.to, &mut keep_going)
        .unwrap_err();
    assert_eq!(
        error,
        GithubError::Damaged {
            name: "dxmt-v0.80-builtin.tar.gz".into(),
            why: "its checksum is not the one GitHub lists".into(),
        }
    );
    place.assert_empty();
}

#[test]
fn an_archive_shorter_or_longer_than_listed_is_not_kept() {
    let body = archive();
    for (served, why) in [
        (
            body[..100_000].to_vec(),
            "it ended after 100000 of the 150000 bytes GitHub lists",
        ),
        (
            [body.as_slice(), b"x"].concat(),
            "it is larger than the 150000 bytes GitHub lists",
        ),
    ] {
        let gh = github(served);
        let place = Place::new();
        let error = client(&gh.web)
            .download_release(&release(&body), &place.to, &mut keep_going)
            .unwrap_err();
        assert_eq!(
            error,
            GithubError::Damaged {
                name: "dxmt-v0.80-builtin.tar.gz".into(),
                why: why.into(),
            }
        );
        place.assert_empty();
    }
}

#[test]
fn a_cancel_leaves_nothing_behind() {
    let body = archive();
    let gh = github(body.clone());
    let place = Place::new();
    let done = client(&gh.web)
        .download_release(&release(&body), &place.to, &mut |_| ControlFlow::Break(()))
        .unwrap();
    assert_eq!(done, Download::Cancelled);
    place.assert_empty();
}

#[test]
fn an_archive_without_a_checksum_is_not_asked_for() {
    let body = archive();
    let gh = github(body.clone());
    let mut unchecked = release(&body);
    unchecked.asset.sha256 = None;
    let place = Place::new();
    let error = client(&gh.web)
        .download_release(&unchecked, &place.to, &mut keep_going)
        .unwrap_err();
    assert_eq!(
        error,
        GithubError::NoChecksum {
            name: "dxmt-v0.80-builtin.tar.gz".into()
        }
    );
    assert!(gh.web.seen().is_empty());
    place.assert_empty();
}

#[test]
fn only_a_release_cuvee_lists_goes_into_the_address() {
    let body = archive();
    let gh = github(body.clone());
    let place = Place::new();
    let mut tags = Vec::new();
    for tag in ["../../evil", "v0.80?x=1", "", ".hidden"] {
        let mut odd = release(&body);
        odd.tag = tag.into();
        odd.asset.name = format!("dxmt-{tag}-builtin.tar.gz");
        tags.push(odd);
    }
    let mut renamed = release(&body);
    renamed.asset.name = "other.tar.gz".into();
    tags.push(renamed);
    for odd in tags {
        let error = client(&gh.web)
            .download_release(&odd, &place.to, &mut keep_going)
            .unwrap_err();
        assert_eq!(error, GithubError::UnknownRelease { tag: odd.tag });
    }
    assert!(gh.web.seen().is_empty());
    place.assert_empty();
}

#[test]
fn a_redirect_to_another_host_is_not_followed() {
    let body = archive();
    let page =
        Server::start(|_, port| redirect(302, &format!("http://localhost:{port}{SIGNED}"), None));
    let place = Place::new();
    let error = client(&page)
        .download_release(&release(&body), &place.to, &mut keep_going)
        .unwrap_err();
    assert_eq!(
        error,
        GithubError::UntrustedRedirect {
            at: "localhost/assets/300".into()
        }
    );
    assert!(!error.to_string().contains("madeup-secret"));
    assert_eq!(page.seen().len(), 1);
    place.assert_empty();
}

#[test]
fn a_redirect_without_a_full_address_is_refused() {
    let body = archive();
    // A path alone, and a host without a scheme.
    for location in [SIGNED.to_owned(), "127.0.0.1:8080".to_owned()] {
        let page = Server::start(move |_, _| redirect(302, &location, None));
        let place = Place::new();
        let error = client(&page)
            .download_release(&release(&body), &place.to, &mut keep_going)
            .unwrap_err();
        assert!(
            matches!(&error, GithubError::UnexpectedAnswer { at, .. } if at == &format!("127.0.0.1{PAGE}")),
            "{error:?}"
        );
    }
}

#[test]
fn redirects_stop_after_the_limit() {
    let body = archive();
    let page = Server::start(|seen, port| {
        redirect(
            302,
            &format!("http://127.0.0.1:{port}{}", seen.target),
            None,
        )
    });
    let place = Place::new();
    let error = client(&page)
        .download_release(&release(&body), &place.to, &mut keep_going)
        .unwrap_err();
    assert_eq!(
        error,
        GithubError::TooManyRedirects {
            max: MAX_REDIRECTS,
            at: format!("127.0.0.1{PAGE}"),
        }
    );
    assert_eq!(page.seen().len(), MAX_REDIRECTS as usize + 1);
}

#[test]
fn github_s_refusals_are_named() {
    let body = archive();
    let place = Place::new();
    let missing = Server::start(|_, _| answer(404, &[], b"Not Found"));
    assert_eq!(
        client(&missing)
            .download_release(&release(&body), &place.to, &mut keep_going)
            .unwrap_err(),
        GithubError::UnexpectedStatus {
            status: 404,
            at: format!("127.0.0.1{PAGE}"),
        }
    );
    let limited = Server::start(|_, _| {
        answer(
            403,
            &[
                ("x-ratelimit-remaining", "0"),
                ("x-ratelimit-reset", "1796000000"),
            ],
            b"",
        )
    });
    assert_eq!(
        client(&limited)
            .download_release(&release(&body), &place.to, &mut keep_going)
            .unwrap_err(),
        GithubError::RateLimited {
            reset: Some(1_796_000_000)
        }
    );
    place.assert_empty();
}

#[test]
fn a_destination_that_cannot_be_written_is_named() {
    let body = archive();
    let gh = github(body.clone());
    let dir = tempfile::tempdir().unwrap();
    let blocker = dir.path().join("Downloads");
    std::fs::write(&blocker, b"a file where a folder goes").unwrap();
    let to = blocker.join("dxmt-v0.80-builtin.tar.gz");
    let error = client(&gh.web)
        .download_release(&release(&body), &to, &mut keep_going)
        .unwrap_err();
    assert!(
        matches!(&error, GithubError::Io { path, .. } if path == &blocker.display().to_string()),
        "{error:?}"
    );
}

#[test]
fn a_real_client_downloads_only_from_github_over_https() {
    let hosts = &GithubClient::new().release_hosts;
    let allowed = |address: &str| hosts.allow(&address.parse().unwrap());
    assert!(allowed(
        "https://github.com/3Shain/dxmt/releases/download/v0.80/a"
    ));
    assert!(allowed(
        "https://release-assets.githubusercontent.com/x?sig=1"
    ));
    assert!(allowed("https://github.com:443/a"));
    for refused in [
        "http://github.com/a",
        "https://github.com:8443/a",
        "https://evil.github.com/a",
        "https://github.com.example.com/a",
        "https://objects.githubusercontent.com/a",
        "https://api.github.com/a",
    ] {
        assert!(!allowed(refused), "{refused}");
    }
}

#[test]
fn the_progress_seen_is_in_order() {
    let body = archive();
    let gh = github(body.clone());
    let place = Place::new();
    let received = Arc::new(Mutex::new(Vec::new()));
    let noted = Arc::clone(&received);
    client(&gh.web)
        .download_release(&release(&body), &place.to, &mut |now| {
            noted.lock().unwrap().push(now.received);
            ControlFlow::Continue(())
        })
        .unwrap();
    let received = received.lock().unwrap();
    assert!(
        received.windows(2).all(|pair| pair[0] < pair[1]),
        "{received:?}"
    );
}

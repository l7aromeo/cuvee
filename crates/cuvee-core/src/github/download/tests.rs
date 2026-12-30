//! A release download against two servers on this Mac, one standing in
//! for github.com and one for GitHub's asset host. Nothing reaches GitHub.

use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::*;
use crate::github::{DxmtCommitBuild, ReleaseAsset, RunArtifact};
use crate::testing::tempdir;
use crate::testing::{Server, answer, redirect};

const TAG: &str = "v0.80";
const PAGE: &str = "/3Shain/dxmt/releases/download/v0.80/dxmt-v0.80-builtin.tar.gz";
/// The same release's archive under the name DXMT's CI gives it.
const CI_PAGE: &str = "/3Shain/dxmt/releases/download/v0.80/dxmt-v0.80.tar.gz";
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
        commit: None,
        built: "2026-04-23T10:52:06Z".into(),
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
        if seen.target == PAGE || seen.target == CI_PAGE {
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
        let dir = tempdir();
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
fn an_archive_under_either_of_dxmt_s_names_is_fetched_from_its_own_page() {
    let body = archive();
    let gh = github(body.clone());
    for name in ["dxmt-v0.80.tar.gz", "dxmt-v0.80-builtin.tar.gz"] {
        let place = Place::new();
        let mut named = release(&body);
        named.asset.name = name.into();
        let done = client(&gh.web)
            .download_release(&named, &place.to, &mut keep_going)
            .unwrap();
        assert_eq!(done, Download::Complete);
        assert_eq!(std::fs::read(&place.to).unwrap(), body);
    }
    let asked: Vec<String> = gh.web.seen().into_iter().map(|seen| seen.target).collect();
    assert_eq!(asked, [CI_PAGE, PAGE]);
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
            why: "its checksum is not the one listed".into(),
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
            "it ended after 100000 of the 150000 bytes listed",
        ),
        (
            [body.as_slice(), b"x"].concat(),
            "it is larger than the 150000 bytes listed",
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
    let dir = tempdir();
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

const MIRROR_PAGE: &str = "/l7aromeo/dxmt-builds/releases/download/run-41/";
const X86_64_ZIP: &str = "clang-release-x86_64-windows-cross.zip";
const X86_ZIP: &str = "clang-release-x86-windows-cross.zip";
const ARM_ZIP: &str = "clang-release-arm64ec-windows-cross.zip";

fn listed(body: &[u8]) -> RunArtifact {
    RunArtifact {
        size: body.len() as u64,
        sha256: digest::sha256_hex(body),
        expired: false,
        expires: "2027-02-28T06:58:10Z".into(),
    }
}

fn commit_build(big: &[u8], small: &[u8]) -> DxmtCommitBuild {
    DxmtCommitBuild {
        sha: "f0f9000034f5c67d20798784df0cf53d9db6976d".into(),
        title: "t".into(),
        date: "d".into(),
        run_id: 41,
        x86_64: listed(big),
        x86: listed(small),
        arm64: None,
    }
}

/// The mirror's github.com page redirecting to its asset host.
fn mirror(big: Vec<u8>, small: Vec<u8>) -> GitHub {
    mirror_with_arm(big, small, Vec::new())
}

/// The mirror serving a run's Arm archive too.
fn mirror_with_arm(big: Vec<u8>, small: Vec<u8>, arm: Vec<u8>) -> GitHub {
    let assets = Server::start(move |seen, _| match seen.target.as_str() {
        "/assets/x86_64?sig=madeup-secret" => answer(200, &[], &big),
        "/assets/x86?sig=madeup-secret" => answer(200, &[], &small),
        "/assets/arm64?sig=madeup-secret" => answer(200, &[], &arm),
        _ => answer(404, &[], b""),
    });
    let asset_port = assets.port;
    let web = Server::start(move |seen, _| {
        let half = match seen.target.strip_prefix(MIRROR_PAGE) {
            Some(X86_64_ZIP) => "x86_64",
            Some(X86_ZIP) => "x86",
            Some(ARM_ZIP) => "arm64",
            _ => return answer(404, &[], b""),
        };
        redirect(
            302,
            &format!("http://127.0.0.1:{asset_port}/assets/{half}?sig=madeup-secret"),
            None,
        )
    });
    GitHub { web, assets }
}

struct Halves {
    _dir: tempfile::TempDir,
    big: PathBuf,
    small: PathBuf,
    arm: PathBuf,
}

impl Halves {
    fn new() -> Halves {
        let dir = tempdir();
        let big = dir.path().join("dxmt").join("run-41-x86_64.zip");
        let small = dir.path().join("dxmt").join("run-41-x86.zip");
        let arm = dir.path().join("dxmt").join("run-41-arm64.zip");
        Halves {
            _dir: dir,
            big,
            small,
            arm,
        }
    }

    fn assert_empty(&self) {
        for path in [&self.big, &self.small, &self.arm] {
            assert!(!path.exists(), "{}", path.display());
            let mut part = path.as_os_str().to_owned();
            part.push(".part");
            assert!(!PathBuf::from(part).exists());
        }
    }
}

#[test]
fn a_commit_build_arrives_from_the_mirror_as_one_download() {
    let (big, small) = (archive(), b"a smaller made-up zip".to_vec());
    let gh = mirror(big.clone(), small.clone());
    let halves = Halves::new();
    let mut seen = Vec::new();
    let done = client(&gh.web)
        .download_commit_build(
            &commit_build(&big, &small),
            &halves.big,
            &halves.small,
            None,
            &mut |now| {
                seen.push(now);
                ControlFlow::Continue(())
            },
        )
        .unwrap();
    assert_eq!(done, Download::Complete);
    assert_eq!(std::fs::read(&halves.big).unwrap(), big);
    assert_eq!(std::fs::read(&halves.small).unwrap(), small);
    let total = (big.len() + small.len()) as u64;
    assert_eq!(
        seen.last(),
        Some(&DownloadProgress {
            received: total,
            total: Some(total),
        })
    );
    assert!(seen.iter().all(|now| now.total == Some(total)));
    assert!(
        seen.windows(2)
            .all(|pair| pair[0].received < pair[1].received)
    );
    let asked: Vec<String> = gh.web.seen().into_iter().map(|s| s.target).collect();
    assert_eq!(
        asked,
        [
            format!("{MIRROR_PAGE}{X86_64_ZIP}"),
            format!("{MIRROR_PAGE}{X86_ZIP}")
        ]
    );
}

#[test]
fn a_commit_build_whose_second_half_fails_keeps_neither() {
    let (big, small) = (archive(), b"a smaller made-up zip".to_vec());
    let gh = mirror(big.clone(), b"not the listed zip".to_vec());
    let halves = Halves::new();
    let error = client(&gh.web)
        .download_commit_build(
            &commit_build(&big, &small),
            &halves.big,
            &halves.small,
            None,
            &mut keep_going,
        )
        .unwrap_err();
    assert!(
        matches!(&error, GithubError::Damaged { name, .. } if name == X86_ZIP),
        "{error:?}"
    );
    halves.assert_empty();
}

#[test]
fn a_cancel_in_either_half_keeps_neither() {
    let (big, small) = (archive(), b"a smaller made-up zip".to_vec());
    for stop_after in [big.len() as u64 / 2, big.len() as u64 + 1] {
        let gh = mirror(big.clone(), small.clone());
        let halves = Halves::new();
        let done = client(&gh.web)
            .download_commit_build(
                &commit_build(&big, &small),
                &halves.big,
                &halves.small,
                None,
                &mut |now| {
                    if now.received >= stop_after {
                        ControlFlow::Break(())
                    } else {
                        ControlFlow::Continue(())
                    }
                },
            )
            .unwrap();
        assert_eq!(done, Download::Cancelled, "{stop_after}");
        halves.assert_empty();
    }
}

#[test]
fn a_commit_build_without_dxmt_s_checksums_is_not_asked_for() {
    let (big, small) = (archive(), b"small".to_vec());
    let gh = mirror(big.clone(), small.clone());
    let halves = Halves::new();
    for (odd, name) in [(0, X86_64_ZIP), (1, X86_ZIP)] {
        let mut build = commit_build(&big, &small);
        let artifact = if odd == 0 {
            &mut build.x86_64
        } else {
            &mut build.x86
        };
        artifact.sha256 = "not a checksum".into();
        assert_eq!(
            client(&gh.web)
                .download_commit_build(&build, &halves.big, &halves.small, None, &mut keep_going)
                .unwrap_err(),
            GithubError::NoChecksum { name: name.into() }
        );
    }
    assert!(gh.web.seen().is_empty());
    halves.assert_empty();
}

#[test]
fn a_mirror_redirect_to_another_host_is_not_followed() {
    let (big, small) = (archive(), b"small".to_vec());
    let page = Server::start(|_, port| {
        redirect(
            302,
            &format!("http://localhost:{port}/assets/x86_64?sig=madeup-secret"),
            None,
        )
    });
    let halves = Halves::new();
    let error = client(&page)
        .download_commit_build(
            &commit_build(&big, &small),
            &halves.big,
            &halves.small,
            None,
            &mut keep_going,
        )
        .unwrap_err();
    assert_eq!(
        error,
        GithubError::UntrustedRedirect {
            at: "localhost/assets/x86_64".into()
        }
    );
    assert_eq!(page.seen().len(), 1);
    halves.assert_empty();
}

/// A build with its Arm archive, listed as `arm`.
fn with_arm(big: &[u8], small: &[u8], arm: &[u8]) -> DxmtCommitBuild {
    let mut build = commit_build(big, small);
    build.arm64 = Some(listed(arm));
    build
}

#[test]
fn a_commit_build_with_its_arm_archive_arrives_as_one_download() {
    let (big, small, arm) = (
        archive(),
        b"a smaller made-up zip".to_vec(),
        b"a made-up arm zip".to_vec(),
    );
    let gh = mirror_with_arm(big.clone(), small.clone(), arm.clone());
    let halves = Halves::new();
    let mut seen = Vec::new();
    let done = client(&gh.web)
        .download_commit_build(
            &with_arm(&big, &small, &arm),
            &halves.big,
            &halves.small,
            Some(&halves.arm),
            &mut |now| {
                seen.push(now);
                ControlFlow::Continue(())
            },
        )
        .unwrap();
    assert_eq!(done, Download::Complete);
    assert_eq!(std::fs::read(&halves.arm).unwrap(), arm);
    let total = (big.len() + small.len() + arm.len()) as u64;
    assert_eq!(
        seen.last(),
        Some(&DownloadProgress {
            received: total,
            total: Some(total),
        })
    );
    assert!(seen.iter().all(|now| now.total == Some(total)));
    assert!(
        seen.windows(2)
            .all(|pair| pair[0].received < pair[1].received)
    );
    let asked: Vec<String> = gh.web.seen().into_iter().map(|s| s.target).collect();
    assert_eq!(
        asked,
        [
            format!("{MIRROR_PAGE}{X86_64_ZIP}"),
            format!("{MIRROR_PAGE}{X86_ZIP}"),
            format!("{MIRROR_PAGE}{ARM_ZIP}"),
        ]
    );
}

#[test]
fn an_arm_archive_with_nowhere_to_go_is_not_asked_for() {
    let (big, small, arm) = (archive(), b"small".to_vec(), b"arm".to_vec());
    let gh = mirror_with_arm(big.clone(), small.clone(), arm.clone());
    let halves = Halves::new();
    let done = client(&gh.web)
        .download_commit_build(
            &with_arm(&big, &small, &arm),
            &halves.big,
            &halves.small,
            None,
            &mut keep_going,
        )
        .unwrap();
    assert_eq!(done, Download::Complete);
    assert_eq!(gh.web.seen().len(), 2);
    assert!(!halves.arm.exists());
}

#[test]
fn a_commit_build_whose_arm_archive_fails_keeps_none() {
    let (big, small, arm) = (archive(), b"small".to_vec(), b"arm".to_vec());
    let gh = mirror_with_arm(
        big.clone(),
        small.clone(),
        b"not the listed arm zip".to_vec(),
    );
    let halves = Halves::new();
    let error = client(&gh.web)
        .download_commit_build(
            &with_arm(&big, &small, &arm),
            &halves.big,
            &halves.small,
            Some(&halves.arm),
            &mut keep_going,
        )
        .unwrap_err();
    assert!(
        matches!(&error, GithubError::Damaged { name, .. } if name == ARM_ZIP),
        "{error:?}"
    );
    halves.assert_empty();
}

#[test]
fn a_cancel_in_the_arm_archive_keeps_none() {
    let (big, small, arm) = (archive(), b"small".to_vec(), b"a made-up arm zip".to_vec());
    let gh = mirror_with_arm(big.clone(), small.clone(), arm.clone());
    let halves = Halves::new();
    let stop_after = (big.len() + small.len() + 1) as u64;
    let done = client(&gh.web)
        .download_commit_build(
            &with_arm(&big, &small, &arm),
            &halves.big,
            &halves.small,
            Some(&halves.arm),
            &mut |now| {
                if now.received >= stop_after {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            },
        )
        .unwrap();
    assert_eq!(done, Download::Cancelled);
    halves.assert_empty();
}

#[test]
fn an_arm_archive_without_dxmt_s_checksum_is_not_asked_for() {
    let (big, small, arm) = (archive(), b"small".to_vec(), b"arm".to_vec());
    let gh = mirror_with_arm(big.clone(), small.clone(), arm.clone());
    let halves = Halves::new();
    let mut build = with_arm(&big, &small, &arm);
    if let Some(arm64) = build.arm64.as_mut() {
        arm64.sha256 = "not a checksum".into();
    }
    assert_eq!(
        client(&gh.web)
            .download_commit_build(
                &build,
                &halves.big,
                &halves.small,
                Some(&halves.arm),
                &mut keep_going
            )
            .unwrap_err(),
        GithubError::NoChecksum {
            name: ARM_ZIP.into()
        }
    );
    assert!(gh.web.seen().is_empty());
    halves.assert_empty();
}

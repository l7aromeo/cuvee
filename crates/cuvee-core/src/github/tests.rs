//! GitHub's answers made up in its shape, served by a server on this Mac.
//! Nothing reaches GitHub.

use std::time::Duration;

use serde_json::{Value, json};

use super::listing::{self, ARTIFACT_X86, ARTIFACT_X86_64, Run};
use super::*;
use crate::testing::{Seen, Server, answer};

/// A made-up SHA-256 and commit ids, in GitHub's lower-case hex.
const DIGEST: &str = "8f260e36b5739e68f3bad613381441385c4dc7b85b78ba8de653d5a6a264529d";
const NEWEST: &str = "f0f9000034f5c67d20798784df0cf53d9db6976d";
const OLDER: &str = "faa73e40000000000000000000000000000000aa";
const OLDEST: &str = "25ea28f0000000000000000000000000000000bb";
const FOURTH: &str = "0df86100000000000000000000000000000000cc";
const JSON: (&str, &str) = ("Content-Type", "application/json");

fn asset(tag: &str, digest: Value) -> Value {
    json!({
        "id": 300,
        "name": format!("dxmt-{tag}-builtin.tar.gz"),
        "state": "uploaded",
        "size": 18_681_669,
        "digest": digest,
        "browser_download_url": format!("https://github.com/3Shain/dxmt/releases/download/{tag}/dxmt-{tag}-builtin.tar.gz"),
    })
}

fn release(tag: &str, assets: Vec<Value>) -> Value {
    json!({
        "tag_name": tag,
        "draft": false,
        "prerelease": false,
        "published_at": "2026-04-23T10:52:06Z",
        "assets": assets,
    })
}

fn run(id: u64, sha: &str, message: &str) -> Value {
    json!({
        "id": id,
        "head_sha": sha,
        "head_branch": "main",
        "event": "push",
        "status": "completed",
        "conclusion": "success",
        "run_started_at": "2026-11-30T06:58:10Z",
        "head_commit": { "id": sha, "message": message },
    })
}

fn artifact(id: u64, name: &str, expired: bool, digest: Value) -> Value {
    json!({
        "id": id,
        "name": name,
        "size_in_bytes": 16_177_227,
        "digest": digest,
        "expired": expired,
        "expires_at": "2027-02-28T06:58:10Z",
    })
}

fn sha256(hex: &str) -> Value {
    json!(format!("sha256:{hex}"))
}

fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).unwrap()
}

/// A server answering as GitHub does for DXMT: two releases, four
/// successful runs and the artifacts of three.
fn github() -> Server {
    Server::start(|seen, _| {
        let path = seen.target.split('?').next().unwrap_or_default();
        let body = match path {
            "/repos/3Shain/dxmt/releases" => json!([
                release("v0.81", vec![asset("v0.81", sha256(DIGEST))]),
                release("v0.80", vec![asset("v0.80", Value::Null)]),
            ]),
            "/repos/3Shain/dxmt/actions/workflows/ci.yml/runs" => json!({
                "total_count": 4,
                "workflow_runs": [
                    run(41, NEWEST, "fix(airconv): correct the name\n\nBody."),
                    run(42, OLDER, "fix(d3d11): report tier 3"),
                    run(43, OLDEST, "feat(d3d11): GetDXGIUsage"),
                    run(44, FOURTH, "fix: fourth"),
                ],
            }),
            "/repos/3Shain/dxmt/actions/runs/41/artifacts" => json!({ "artifacts": [
                artifact(1, "gcc-release-x86_64-windows-cross", false, Value::Null),
                artifact(2, ARTIFACT_X86_64, false, sha256(DIGEST)),
                artifact(3, ARTIFACT_X86, false, Value::Null),
            ]}),
            "/repos/3Shain/dxmt/actions/runs/42/artifacts" => json!({ "artifacts": [
                artifact(4, ARTIFACT_X86_64, true, Value::Null),
            ]}),
            "/repos/3Shain/dxmt/actions/runs/43/artifacts" => json!({ "artifacts": [] }),
            _ => return answer(404, &[JSON], b"{}"),
        };
        answer(200, &[JSON], &bytes(&body))
    })
}

fn client(server: &Server) -> GithubClient {
    GithubClient::local(server.port, Duration::from_secs(2))
}

#[test]
fn releases_and_the_last_three_commit_builds_are_listed() {
    let server = github();
    let builds = client(&server).list_dxmt_builds().unwrap();
    assert_eq!(
        builds.releases,
        [
            DxmtRelease {
                tag: "v0.81".into(),
                published: "2026-04-23T10:52:06Z".into(),
                prerelease: false,
                asset: ReleaseAsset {
                    id: 300,
                    name: "dxmt-v0.81-builtin.tar.gz".into(),
                    size: 18_681_669,
                    sha256: Some(DIGEST.into()),
                },
            },
            DxmtRelease {
                tag: "v0.80".into(),
                published: "2026-04-23T10:52:06Z".into(),
                prerelease: false,
                asset: ReleaseAsset {
                    id: 300,
                    name: "dxmt-v0.80-builtin.tar.gz".into(),
                    size: 18_681_669,
                    sha256: None,
                },
            },
        ]
    );
    let artifact = |id, expired, sha256: Option<&str>| RunArtifact {
        id,
        size: 16_177_227,
        sha256: sha256.map(str::to_owned),
        expired,
        expires: "2027-02-28T06:58:10Z".into(),
    };
    let commit = |sha: &str, title: &str, run_id, x86_64, x86| DxmtCommitBuild {
        sha: sha.into(),
        title: title.into(),
        date: "2026-11-30T06:58:10Z".into(),
        run_id,
        x86_64,
        x86,
    };
    assert_eq!(
        builds.commits,
        [
            commit(
                NEWEST,
                "fix(airconv): correct the name",
                41,
                Some(artifact(2, false, Some(DIGEST))),
                Some(artifact(3, false, None)),
            ),
            commit(
                OLDER,
                "fix(d3d11): report tier 3",
                42,
                Some(artifact(4, true, None)),
                None,
            ),
            commit(OLDEST, "feat(d3d11): GetDXGIUsage", 43, None, None),
        ]
    );
}

#[test]
fn every_call_asks_github_s_api_in_its_documented_form_and_signs_nothing_in() {
    let server = github();
    client(&server).list_dxmt_builds().unwrap();
    let seen: Vec<Seen> = server.seen();
    let targets: Vec<&str> = seen.iter().map(|s| s.target.as_str()).collect();
    assert_eq!(
        targets,
        [
            "/repos/3Shain/dxmt/releases?per_page=30",
            "/repos/3Shain/dxmt/actions/workflows/ci.yml/runs?branch=main&event=push&status=success&per_page=10",
            "/repos/3Shain/dxmt/actions/runs/41/artifacts?per_page=100",
            "/repos/3Shain/dxmt/actions/runs/42/artifacts?per_page=100",
            "/repos/3Shain/dxmt/actions/runs/43/artifacts?per_page=100",
        ]
    );
    for request in &seen {
        assert_eq!(request.method, "GET");
        assert_eq!(
            request.header("accept"),
            Some("application/vnd.github+json")
        );
        assert_eq!(request.header("x-github-api-version"), Some("2022-11-28"));
        assert!(
            request
                .header("user-agent")
                .is_some_and(|agent| agent.starts_with("Cuvee/"))
        );
        assert_eq!(request.header("authorization"), None);
        assert_eq!(request.cookie, None);
    }
}

#[test]
fn drafts_and_releases_without_a_finished_archive_are_left_out() {
    let mut draft = release("v0.90", vec![asset("v0.90", Value::Null)]);
    draft["draft"] = json!(true);
    draft["published_at"] = Value::Null;
    let mut uploading = asset("v0.85", Value::Null);
    uploading["state"] = json!("starter");
    let other_file = json!({ "id": 1, "name": "notes.txt", "state": "uploaded", "size": 1 });
    let mut pre = release("v0.81-rc.0", vec![asset("v0.81-rc.0", Value::Null)]);
    pre["prerelease"] = json!(true);
    let answer = json!([
        draft,
        release("v0.85", vec![uploading]),
        release("v0.84", vec![other_file]),
        release("v0.83", vec![]),
        pre,
    ]);
    let found = listing::releases(&bytes(&answer)).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].tag.as_str(), found[0].prerelease),
        ("v0.81-rc.0", true)
    );
}

#[test]
fn a_release_answer_cuvee_does_not_know_is_refused() {
    let with = |change: &dyn Fn(&mut Value)| {
        let mut entry = release("v0.80", vec![asset("v0.80", Value::Null)]);
        change(&mut entry);
        listing::releases(&bytes(&json!([entry]))).unwrap_err()
    };
    assert_eq!(
        listing::releases(b"<html>").unwrap_err(),
        "the answer is not JSON"
    );
    assert_eq!(
        listing::releases(b"{}").unwrap_err(),
        "the list of releases is not a list"
    );
    assert_eq!(
        listing::releases(b"[1]").unwrap_err(),
        "a release is not an object"
    );
    for tag in ["", "../v0.80", ".hidden", "v0.80/x", "v 1"] {
        let tag = tag.to_owned();
        assert_eq!(
            with(&|r| r["tag_name"] = json!(tag)),
            format!("a release's tag, {tag:?}, is not one Cuvee reads")
        );
    }
    assert_eq!(
        with(&|r| r["draft"] = json!("no")),
        "\"draft\" is missing or not true or false"
    );
    assert_eq!(
        with(&|r| r["assets"] = json!(null)),
        "release v0.80 has no list of files"
    );
    assert_eq!(
        with(&|r| r["assets"][0]["size"] = json!(-1)),
        "\"size\" is missing or not a whole number"
    );
    assert_eq!(
        with(&|r| r["assets"][0]["state"] = json!(1)),
        "\"state\" is missing or not text"
    );
    for digest in [
        "sha256:ABC",
        "md5:00",
        &format!("sha256:{}", DIGEST.to_uppercase()),
    ] {
        let digest = digest.to_owned();
        assert_eq!(
            with(&|r| r["assets"][0]["digest"] = json!(digest)),
            format!("a digest, {digest:?}, is not a SHA-256")
        );
    }
    assert_eq!(
        with(&|r| r["assets"][0]["digest"] = json!(1)),
        "a digest is not text"
    );
    assert_eq!(
        with(&|r| r["assets"][0] = json!(1)),
        "a release file is not an object"
    );
}

#[test]
fn only_successful_pushes_to_main_count_and_no_more_than_asked() {
    let mut pull = run(1, NEWEST, "a pull request");
    pull["event"] = json!("pull_request");
    let mut branch = run(2, NEWEST, "a branch");
    branch["head_branch"] = json!("feature");
    let mut failed = run(3, NEWEST, "failed");
    failed["conclusion"] = json!("failure");
    let answer = json!({ "workflow_runs": [
        pull,
        branch,
        failed,
        run(4, OLDER, "first\nsecond"),
        run(5, OLDEST, ""),
        run(6, FOURTH, "not wanted"),
    ]});
    let runs = listing::runs(&bytes(&answer), 2).unwrap();
    let date = "2026-11-30T06:58:10Z".to_owned();
    assert_eq!(
        runs,
        [
            Run {
                id: 4,
                sha: OLDER.into(),
                title: "first".into(),
                date: date.clone()
            },
            Run {
                id: 5,
                sha: OLDEST.into(),
                title: String::new(),
                date
            },
        ]
    );
}

#[test]
fn a_run_answer_cuvee_does_not_know_is_refused() {
    let with = |change: &dyn Fn(&mut Value)| {
        let mut entry = run(1, NEWEST, "m");
        change(&mut entry);
        listing::runs(&bytes(&json!({ "workflow_runs": [entry] })), 3).unwrap_err()
    };
    assert_eq!(
        listing::runs(b"[]", 3).unwrap_err(),
        "the answer holds no list of runs"
    );
    assert_eq!(
        listing::runs(b"{\"workflow_runs\":[1]}", 3).unwrap_err(),
        "a run is not an object"
    );
    for sha in ["f0f9000", &NEWEST.to_uppercase(), &format!("{NEWEST}0")] {
        let sha = sha.to_owned();
        assert_eq!(
            with(&|r| r["head_sha"] = json!(sha)),
            format!("a run's commit, {sha:?}, is not a commit id")
        );
    }
    assert_eq!(
        with(&|r| r["head_commit"] = Value::Null),
        format!("the run of {NEWEST} names no commit")
    );
    assert_eq!(
        with(&|r| r["run_started_at"] = Value::Null),
        "\"run_started_at\" is missing or not text"
    );
    assert_eq!(
        with(&|r| r["id"] = json!("41")),
        "\"id\" is missing or not a whole number"
    );
}

#[test]
fn an_artifact_answer_cuvee_does_not_know_is_refused() {
    assert_eq!(
        listing::artifacts(b"[]").unwrap_err(),
        "the answer holds no list of artifacts"
    );
    assert_eq!(
        listing::artifacts(b"{\"artifacts\":[1]}").unwrap_err(),
        "an artifact is not an object"
    );
    let mut wrong = artifact(1, ARTIFACT_X86, false, Value::Null);
    wrong["expired"] = json!("no");
    assert_eq!(
        listing::artifacts(&bytes(&json!({ "artifacts": [wrong] }))).unwrap_err(),
        "\"expired\" is missing or not true or false"
    );
    // Only the two clang builds are read.
    let mut other = artifact(1, "clang-release-arm64-macos", false, Value::Null);
    other["expired"] = json!("no");
    assert_eq!(
        listing::artifacts(&bytes(&json!({ "artifacts": [other] }))).unwrap(),
        (None, None)
    );
}

#[test]
fn github_s_limit_is_reported_with_when_it_lifts() {
    let limited = |status: u16, remaining: &'static str| {
        Server::start(move |_, _| {
            answer(
                status,
                &[
                    JSON,
                    ("x-ratelimit-remaining", remaining),
                    ("x-ratelimit-reset", "1796000000"),
                ],
                b"{}",
            )
        })
    };
    assert_eq!(
        client(&limited(403, "0")).list_dxmt_builds().unwrap_err(),
        GithubError::RateLimited {
            reset: Some(1_796_000_000)
        }
    );
    assert_eq!(
        client(&limited(429, "12")).list_dxmt_builds().unwrap_err(),
        GithubError::RateLimited {
            reset: Some(1_796_000_000)
        }
    );
    let error = client(&limited(403, "12")).list_dxmt_builds().unwrap_err();
    assert_eq!(
        error,
        GithubError::UnexpectedStatus {
            status: 403,
            at: "127.0.0.1/repos/3Shain/dxmt/releases".into()
        }
    );
    assert_eq!(
        error.to_string(),
        "GitHub answered HTTP 403 at 127.0.0.1/repos/3Shain/dxmt/releases."
    );
    let unknown = Server::start(|_, _| answer(429, &[JSON], b"{}"));
    assert_eq!(
        client(&unknown).list_dxmt_builds().unwrap_err(),
        GithubError::RateLimited { reset: None }
    );
}

#[test]
fn a_redirect_is_not_followed() {
    let server =
        Server::start(|_, _| answer(302, &[("Location", "https://example.invalid/")], b""));
    assert_eq!(
        client(&server).list_dxmt_builds().unwrap_err(),
        GithubError::UnexpectedStatus {
            status: 302,
            at: "127.0.0.1/repos/3Shain/dxmt/releases".into()
        }
    );
    assert_eq!(server.seen().len(), 1);
}

#[test]
fn a_failure_after_the_releases_ends_the_listing_naming_where() {
    let server = Server::start(|seen, _| {
        if seen.target.starts_with("/repos/3Shain/dxmt/releases") {
            answer(200, &[JSON], b"[]")
        } else {
            answer(200, &[JSON], b"not json")
        }
    });
    let error = client(&server).list_dxmt_builds().unwrap_err();
    assert_eq!(
        error.to_string(),
        "GitHub's answer at 127.0.0.1/repos/3Shain/dxmt/actions/workflows/ci.yml/runs is not one Cuvee reads: the answer is not JSON."
    );
    let artifacts_fail = Server::start(|seen, _| {
        let body = if seen.target.contains("/runs?") {
            bytes(&json!({ "workflow_runs": [run(41, NEWEST, "m")] }))
        } else if seen.target.contains("/artifacts") {
            return answer(500, &[JSON], b"{}");
        } else {
            b"[]".to_vec()
        };
        answer(200, &[JSON], &body)
    });
    assert_eq!(
        client(&artifacts_fail).list_dxmt_builds().unwrap_err(),
        GithubError::UnexpectedStatus {
            status: 500,
            at: "127.0.0.1/repos/3Shain/dxmt/actions/runs/41/artifacts".into()
        }
    );
}

#[test]
fn an_answer_too_large_is_refused() {
    let server = Server::start(|_, _| answer(200, &[JSON], &vec![b' '; 4_194_305]));
    assert_eq!(
        client(&server).list_dxmt_builds().unwrap_err(),
        GithubError::TooLarge {
            at: "127.0.0.1/repos/3Shain/dxmt/releases".into(),
            limit: 4_194_304
        }
    );
}

#[test]
fn github_out_of_reach_is_a_network_error_naming_where() {
    // A port nothing listens on: bind one, then let it go.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let error = GithubClient::local(port, Duration::from_secs(2))
        .list_dxmt_builds()
        .unwrap_err();
    assert!(
        matches!(&error, GithubError::Network { at, .. } if at == "127.0.0.1/repos/3Shain/dxmt/releases"),
        "{error:?}"
    );
}

#[test]
fn the_engine_lists_through_its_client() {
    let server = github();
    let engine = crate::Engine::new(crate::Paths::under_home(std::path::Path::new("/h")))
        .with_github(client(&server));
    let builds = engine.list_dxmt_builds().unwrap();
    assert_eq!((builds.releases.len(), builds.commits.len()), (2, 3));
}

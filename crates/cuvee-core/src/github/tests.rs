//! GitHub's answers made up in its shape, served by a server on this Mac.
//! Nothing reaches GitHub.

use std::time::Duration;

use serde_json::{Value, json};

use super::listing::{
    self, ARTIFACT_ARM64, ARTIFACT_X86, ARTIFACT_X86_64, Artifact, MirrorAsset, MirrorRun, Run,
    RunArtifacts, UPLOADED,
};
use super::*;
use crate::testing::{Seen, Server, answer};

/// A made-up SHA-256 and commit ids, in GitHub's lower-case hex.
const DIGEST: &str = "8f260e36b5739e68f3bad613381441385c4dc7b85b78ba8de653d5a6a264529d";
const NEWEST: &str = "f0f9000034f5c67d20798784df0cf53d9db6976d";
const OLDER: &str = "faa73e40000000000000000000000000000000aa";
const OLDEST: &str = "25ea28f0000000000000000000000000000000bb";
const FOURTH: &str = "0df86100000000000000000000000000000000cc";
/// Made-up digests of the 32-bit build and of a file that is not DXMT's.
const DIGEST_32: &str = "1111111111111111111111111111111111111111111111111111111111111111";
/// A made-up digest of the Arm build.
const DIGEST_ARM: &str = "3333333333333333333333333333333333333333333333333333333333333333";
const FOREIGN: &str = "2222222222222222222222222222222222222222222222222222222222222222";
const MIRROR: &str = "/repos/l7aromeo/dxmt-builds/releases";
const X86_64_ZIP: &str = "clang-release-x86_64-windows-cross.zip";
const X86_ZIP: &str = "clang-release-x86-windows-cross.zip";
const ARM_ZIP: &str = "clang-release-arm64ec-windows-cross.zip";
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

/// `tag`'s archive under the name DXMT's CI gives it.
fn ci_asset(tag: &str, digest: Value) -> Value {
    let mut file = asset(tag, digest);
    file["name"] = json!(format!("dxmt-{tag}.tar.gz"));
    file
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

/// A made-up commit id for run `id`.
fn commit(id: u64) -> String {
    format!("{id:040x}")
}

/// One file of a mirror release.
fn copy(name: &str, digest: &str) -> Value {
    json!({
        "id": 500,
        "name": name,
        "state": "uploaded",
        "size": 16_177_000,
        "digest": format!("sha256:{digest}"),
    })
}

/// A mirror release for run `id`, titled as the mirror titles them.
fn mirrored(id: u64, assets: Vec<Value>) -> Value {
    json!({
        "tag_name": format!("run-{id}"),
        "name": format!("dxmt-{}", &commit(id)[..7]),
        "draft": false,
        "prerelease": false,
        "published_at": "2026-11-30T07:30:00Z",
        "assets": assets,
    })
}

/// Both artifacts of a run as DXMT's CI lists them.
fn both(expired: bool) -> Value {
    json!({ "artifacts": [
        artifact(1, "gcc-release-x86_64-windows-cross", false, Value::Null),
        artifact(2, ARTIFACT_X86_64, expired, sha256(DIGEST)),
        artifact(3, ARTIFACT_X86, expired, sha256(DIGEST_32)),
    ]})
}

/// The three artifacts of a run that built the Arm side too.
fn all_three() -> Value {
    let mut listed = both(false);
    listed["artifacts"].as_array_mut().unwrap().push(artifact(
        4,
        ARTIFACT_ARM64,
        false,
        sha256(DIGEST_ARM),
    ));
    listed
}

fn sha256(hex: &str) -> Value {
    json!(format!("sha256:{hex}"))
}

fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).unwrap()
}

/// A tag as GitHub lists it, naming the commit `sha`.
fn tag(name: &str, sha: &str) -> Value {
    json!({ "name": name, "commit": { "sha": sha } })
}

/// A server answering as GitHub does for DXMT and the mirror: two
/// releases, v0.81 made from the commit run 42 built and v0.80 from one
/// before the runs listed; seven successful runs, of which the mirror holds
/// 41 with its Arm build, 45 and 47 whole from runs without one, 46 without
/// the Arm build its run has, 42 without its 32-bit file and 43 with a
/// 64-bit file that is not DXMT's; and a mirrored run 99 that DXMT does not
/// list.
fn github() -> Server {
    github_with_tags(|| answer(200, &[JSON], &bytes(&tags())))
}

/// DXMT's tags as [`github`] lists them.
fn tags() -> Value {
    json!([
        tag("v0.82", &commit(41)),
        tag("v0.81", &commit(42)),
        tag("v0.81-rc.0", &commit(47)),
        tag("v0.80", OLDEST),
    ])
}

/// [`github`], answering for DXMT's tags with `tags`.
fn github_with_tags(tags: impl Fn() -> Vec<u8> + Send + Sync + 'static) -> Server {
    Server::start(move |seen, _| {
        let path = seen.target.split('?').next().unwrap_or_default();
        let whole = |id| mirrored(id, vec![copy(X86_64_ZIP, DIGEST), copy(X86_ZIP, DIGEST_32)]);
        let body = match path {
            "/repos/3Shain/dxmt/releases" => json!([
                release(
                    "v0.82",
                    vec![named("v0.82", "dxmt-v0.82-arm64.tar.gz", UPLOADED)]
                ),
                release("v0.81", vec![ci_asset("v0.81", sha256(DIGEST))]),
                release("v0.80", vec![asset("v0.80", Value::Null)]),
            ]),
            "/repos/3Shain/dxmt/tags" => return tags(),
            "/repos/3Shain/dxmt/actions/workflows/ci.yml/runs" => json!({
                "total_count": 7,
                "workflow_runs": [
                    run(41, &commit(41), "fix(airconv): correct the name\n\nBody."),
                    run(42, &commit(42), "fix(d3d11): report tier 3"),
                    run(43, &commit(43), "feat(d3d11): GetDXGIUsage"),
                    run(44, &commit(44), "not mirrored yet"),
                    run(45, &commit(45), "an older build"),
                    run(46, &commit(46), "third offered"),
                    run(47, &commit(47), "past the three"),
                ],
            }),
            MIRROR => json!([
                mirrored(99, vec![copy(X86_64_ZIP, DIGEST), copy(X86_ZIP, DIGEST_32)]),
                whole(47),
                whole(46),
                whole(45),
                mirrored(
                    43,
                    vec![copy(X86_64_ZIP, FOREIGN), copy(X86_ZIP, DIGEST_32)]
                ),
                mirrored(42, vec![copy(X86_64_ZIP, DIGEST)]),
                mirrored(
                    41,
                    vec![
                        copy(X86_64_ZIP, DIGEST),
                        copy(X86_ZIP, DIGEST_32),
                        copy(ARM_ZIP, DIGEST_ARM)
                    ]
                ),
            ]),
            "/repos/3Shain/dxmt/actions/runs/45/artifacts" => both(true),
            "/repos/3Shain/dxmt/actions/runs/41/artifacts"
            | "/repos/3Shain/dxmt/actions/runs/46/artifacts" => all_three(),
            "/repos/3Shain/dxmt/actions/runs/42/artifacts"
            | "/repos/3Shain/dxmt/actions/runs/43/artifacts"
            | "/repos/3Shain/dxmt/actions/runs/47/artifacts"
            | "/repos/3Shain/dxmt/actions/runs/99/artifacts" => both(false),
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
                commit: Some(commit(42)),
                built: "2026-11-30T06:58:10Z".into(),
                prerelease: false,
                asset: ReleaseAsset {
                    id: 300,
                    name: "dxmt-v0.81.tar.gz".into(),
                    size: 18_681_669,
                    sha256: Some(DIGEST.into()),
                },
            },
            DxmtRelease {
                tag: "v0.80".into(),
                published: "2026-04-23T10:52:06Z".into(),
                commit: Some(OLDEST.into()),
                built: "2026-04-23T10:52:06Z".into(),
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
    let artifact = |sha256: &str, expired| RunArtifact {
        size: 16_177_000,
        sha256: sha256.into(),
        expired,
        expires: "2027-02-28T06:58:10Z".into(),
    };
    let build = |id: u64, title: &str, expired, arm64| DxmtCommitBuild {
        sha: commit(id),
        title: title.into(),
        date: "2026-11-30T06:58:10Z".into(),
        run_id: id,
        x86_64: artifact(DIGEST, expired),
        x86: artifact(DIGEST_32, expired),
        arm64,
    };
    assert_eq!(
        builds.commits,
        [
            build(
                41,
                "fix(airconv): correct the name",
                false,
                Some(artifact(DIGEST_ARM, false))
            ),
            build(45, "an older build", true, None),
            build(46, "third offered", false, None),
        ]
    );
    assert_eq!(
        builds.intel_only,
        [
            IntelOnlyBuild {
                sha: commit(45),
                run_id: 45,
                why: "DXMT's run has no clang-release-arm64ec-windows-cross".into(),
            },
            IntelOnlyBuild {
                sha: commit(46),
                run_id: 46,
                why: "the mirror lacks clang-release-arm64ec-windows-cross.zip".into(),
            },
        ]
    );
    assert_eq!(
        builds.withheld,
        [
            WithheldBuild {
                sha: commit(42),
                run_id: 42,
                why: "the mirror lacks clang-release-x86-windows-cross.zip".into(),
            },
            WithheldBuild {
                sha: commit(43),
                run_id: 43,
                why: "the mirror's clang-release-x86_64-windows-cross.zip is not DXMT's".into(),
            },
        ]
    );
    assert_eq!(
        builds.withheld_releases,
        [WithheldRelease {
            tag: "v0.82".into(),
            why: "it has no dxmt-v0.82.tar.gz or dxmt-v0.82-builtin.tar.gz".into(),
        }]
    );
}

#[test]
fn only_a_commit_build_is_known_to_carry_d3d12_before_it_is_prepared() {
    let artifact = RunArtifact {
        size: 1,
        sha256: DIGEST.into(),
        expired: false,
        expires: "2027-02-28T06:58:10Z".into(),
    };
    let commit = DxmtBuild::Commit(DxmtCommitBuild {
        sha: commit(41),
        title: "a commit".into(),
        date: "2026-11-30T06:58:10Z".into(),
        run_id: 41,
        x86_64: artifact.clone(),
        x86: artifact,
        arm64: None,
    });
    let release = DxmtBuild::Release(DxmtRelease {
        tag: "v0.80".into(),
        published: "2026-11-30T06:58:10Z".into(),
        commit: None,
        built: "2026-11-30T06:58:10Z".into(),
        prerelease: false,
        asset: ReleaseAsset {
            id: 1,
            name: listing::archive_name("v0.80"),
            size: 1,
            sha256: None,
        },
    });
    assert_eq!(commit.carries_d3d12(), Some(true));
    assert_eq!(release.carries_d3d12(), None);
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
            "/repos/l7aromeo/dxmt-builds/releases?per_page=30",
            "/repos/3Shain/dxmt/tags?per_page=100",
            "/repos/3Shain/dxmt/actions/runs/41/artifacts?per_page=100",
            "/repos/3Shain/dxmt/actions/runs/42/artifacts?per_page=100",
            "/repos/3Shain/dxmt/actions/runs/43/artifacts?per_page=100",
            "/repos/3Shain/dxmt/actions/runs/45/artifacts?per_page=100",
            "/repos/3Shain/dxmt/actions/runs/46/artifacts?per_page=100",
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

/// `tag`'s archive named `name`, uploaded or in `state`.
fn named(tag: &str, name: &str, state: &str) -> Value {
    let mut file = asset(tag, Value::Null);
    file["name"] = json!(name);
    file["state"] = json!(state);
    file
}

/// Pairs of a release's tag and one thing said of it.
type Pairs = Vec<(String, String)>;

/// What [`listing::releases`] makes of `answer`: each listed release's tag
/// and archive name, and each withheld one's tag and why.
fn read(answer: &Value) -> (Pairs, Pairs) {
    let (found, withheld) = listing::releases(&bytes(answer)).unwrap();
    (
        found.into_iter().map(|r| (r.tag, r.asset.name)).collect(),
        withheld.into_iter().map(|w| (w.tag, w.why)).collect(),
    )
}

fn pairs(list: &[(&str, &str)]) -> Pairs {
    list.iter()
        .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
        .collect()
}

#[test]
fn a_release_s_archive_is_read_under_either_of_dxmt_s_names() {
    let answer = json!([
        release("v0.81", vec![named("v0.81", "dxmt-v0.81.tar.gz", UPLOADED)]),
        release(
            "v0.80",
            vec![named("v0.80", "dxmt-v0.80-builtin.tar.gz", UPLOADED)]
        ),
    ]);
    assert_eq!(
        read(&answer),
        (
            pairs(&[
                ("v0.81", "dxmt-v0.81.tar.gz"),
                ("v0.80", "dxmt-v0.80-builtin.tar.gz")
            ]),
            Vec::new()
        )
    );
}

/// Why a release with no file of either name is withheld.
fn no_archive(tag: &str) -> String {
    format!("it has no dxmt-{tag}.tar.gz or dxmt-{tag}-builtin.tar.gz")
}

/// DXMT's own list holds v0.30 and v0.10 with no files at all; below a
/// release Cuvee offers they hide nothing, so they are not named.
#[test]
fn an_old_release_without_an_archive_below_an_offered_one_is_not_named() {
    let answer = json!([
        release("v0.81", vec![named("v0.81", "dxmt-v0.81.tar.gz", UPLOADED)]),
        release("v0.30", vec![]),
        release("v0.10", vec![]),
    ]);
    assert_eq!(
        read(&answer),
        (pairs(&[("v0.81", "dxmt-v0.81.tar.gz")]), Vec::new())
    );
}

#[test]
fn the_newest_release_without_an_archive_above_an_offered_one_is_named() {
    let answer = json!([
        release(
            "v0.82",
            vec![named("v0.82", "dxmt-v0.82-arm64.tar.gz", UPLOADED)]
        ),
        release("v0.81", vec![named("v0.81", "dxmt-v0.81.tar.gz", UPLOADED)]),
        release("v0.30", vec![]),
    ]);
    assert_eq!(
        read(&answer),
        (
            pairs(&[("v0.81", "dxmt-v0.81.tar.gz")]),
            vec![("v0.82".to_owned(), no_archive("v0.82"))]
        )
    );
}

#[test]
fn with_no_release_offered_every_release_is_named() {
    let answer = json!([
        release(
            "v0.82",
            vec![named("v0.82", "dxmt-v0.82.tar.gz", "starter")]
        ),
        release("v0.30", vec![]),
        release("v0.10", vec![]),
    ]);
    assert_eq!(
        read(&answer),
        (
            Vec::new(),
            vec![
                (
                    "v0.82".to_owned(),
                    "its archive, dxmt-v0.82.tar.gz, is still uploading".to_owned()
                ),
                ("v0.30".to_owned(), no_archive("v0.30")),
                ("v0.10".to_owned(), no_archive("v0.10")),
            ]
        )
    );
}

#[test]
fn a_release_with_both_names_takes_the_ci_s_unless_only_the_other_is_uploaded() {
    let both = |ci: &str, builtin: &str| {
        json!([release(
            "v0.82",
            vec![
                named("v0.82", "dxmt-v0.82-builtin.tar.gz", builtin),
                named("v0.82", "dxmt-v0.82.tar.gz", ci),
            ]
        )])
    };
    let taken = |name: &str| (pairs(&[("v0.82", name)]), Vec::new());
    assert_eq!(read(&both(UPLOADED, UPLOADED)), taken("dxmt-v0.82.tar.gz"));
    assert_eq!(
        read(&both("starter", UPLOADED)),
        taken("dxmt-v0.82-builtin.tar.gz")
    );
    assert_eq!(read(&both(UPLOADED, "starter")), taken("dxmt-v0.82.tar.gz"));
    assert_eq!(
        read(&both("starter", "starter")),
        (
            Vec::new(),
            pairs(&[(
                "v0.82",
                "its archive, dxmt-v0.82.tar.gz, is still uploading"
            )])
        )
    );
}

#[test]
fn a_draft_is_left_out_and_a_release_without_a_finished_archive_is_withheld_with_why() {
    let mut draft = release("v0.90", vec![]);
    draft["draft"] = json!(true);
    draft["published_at"] = Value::Null;
    let mut uploading = asset("v0.85", Value::Null);
    uploading["state"] = json!("starter");
    let other_file = json!({ "id": 1, "name": "notes.txt", "state": "uploaded", "size": 1 });
    let mut pre = release("v0.81-rc.0", vec![asset("v0.81-rc.0", Value::Null)]);
    pre["prerelease"] = json!(true);
    let answer = json!([
        draft,
        release(
            "v0.86",
            vec![named("v0.86", "dxmt-v0.86-arm64.tar.gz", UPLOADED)]
        ),
        release("v0.85", vec![uploading]),
        release("v0.84", vec![other_file]),
        release("v0.83", vec![named("v0.83", "dxmt-v0.82.tar.gz", UPLOADED)]),
        release("v0.82", vec![]),
        pre,
    ]);
    let (found, withheld) = listing::releases(&bytes(&answer)).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].tag.as_str(), found[0].prerelease),
        ("v0.81-rc.0", true)
    );
    let none = |tag: &str| WithheldRelease {
        tag: tag.into(),
        why: format!("it has no dxmt-{tag}.tar.gz or dxmt-{tag}-builtin.tar.gz"),
    };
    assert_eq!(
        withheld,
        [
            none("v0.86"),
            WithheldRelease {
                tag: "v0.85".into(),
                why: "its archive, dxmt-v0.85-builtin.tar.gz, is still uploading".into(),
            },
            none("v0.84"),
            none("v0.83"),
            none("v0.82"),
        ]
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
    // Only the three clang builds are read.
    let mut other = artifact(1, "clang-release-arm64-macos", false, Value::Null);
    other["expired"] = json!("no");
    assert_eq!(
        listing::artifacts(&bytes(&json!({ "artifacts": [other] }))).unwrap(),
        RunArtifacts::default()
    );
}

#[test]
fn a_tag_answer_cuvee_does_not_know_is_refused() {
    let refused = |answer: &Value| listing::tags(&bytes(answer)).unwrap_err();
    assert_eq!(listing::tags(b"no").unwrap_err(), "the answer is not JSON");
    assert_eq!(refused(&json!({})), "the list of tags is not a list");
    assert_eq!(refused(&json!([1])), "a tag is not an object");
    assert_eq!(
        refused(&json!([{ "commit": { "sha": NEWEST } }])),
        "\"name\" is missing or not text"
    );
    assert_eq!(
        refused(&json!([{ "name": "v0.81" }])),
        "tag v0.81 names no commit"
    );
    assert_eq!(
        refused(&json!([{ "name": "v0.81", "commit": {} }])),
        "\"sha\" is missing or not text"
    );
    assert_eq!(
        refused(&json!([tag("v0.81", "main")])),
        "tag v0.81's commit, \"main\", is not a commit id"
    );
}

/// The words that need a release's commit are few, and a DXMT that cannot
/// be installed for want of them would be worse.
#[test]
fn without_github_s_tags_the_listing_is_whole_and_no_release_names_its_commit() {
    let whole = client(&github()).list_dxmt_builds().unwrap();
    let unread: [fn() -> Vec<u8>; 2] = [
        || answer(500, &[JSON], b"{}"),
        || answer(200, &[JSON], b"not json"),
    ];
    for tags in unread {
        let builds = client(&github_with_tags(tags)).list_dxmt_builds().unwrap();
        let stands: Vec<_> = builds
            .releases
            .iter()
            .map(|r| (r.tag.as_str(), r.commit.as_deref(), r.built.as_str()))
            .collect();
        assert_eq!(
            stands,
            [
                ("v0.81", None, "2026-04-23T10:52:06Z"),
                ("v0.80", None, "2026-04-23T10:52:06Z"),
            ]
        );
        assert_eq!(builds.commits, whole.commits);
        assert_eq!(builds.withheld_releases, whole.withheld_releases);
    }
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
        } else if seen.target.starts_with(MIRROR) {
            bytes(&json!([mirrored(41, vec![])]))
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

#[test]
fn a_mirror_failure_ends_the_listing_naming_where() {
    let server = Server::start(|seen, _| {
        if seen.target.starts_with(MIRROR) {
            answer(404, &[JSON], b"{}")
        } else if seen.target.contains("/runs?") {
            answer(200, &[JSON], &bytes(&json!({ "workflow_runs": [] })))
        } else {
            answer(200, &[JSON], b"[]")
        }
    });
    assert_eq!(
        client(&server).list_dxmt_builds().unwrap_err(),
        GithubError::UnexpectedStatus {
            status: 404,
            at: format!("127.0.0.1{MIRROR}"),
        }
    );
}

#[test]
fn the_mirror_s_runs_are_read_by_their_tag() {
    let mut draft = mirrored(50, vec![copy(X86_64_ZIP, DIGEST)]);
    draft["draft"] = json!(true);
    let mut uploading = copy(X86_ZIP, DIGEST_32);
    uploading["state"] = json!("starter");
    let named = |tag: &str| {
        let mut release = mirrored(0, vec![copy(X86_64_ZIP, DIGEST)]);
        release["tag_name"] = json!(tag);
        release
    };
    let answer = json!([
        draft,
        named("v0.80"),
        named("run-"),
        named("run-+5"),
        named("run-12a"),
        named("run-99999999999999999999999"),
        mirrored(
            51,
            vec![
                copy(X86_64_ZIP, DIGEST),
                uploading,
                copy("notes.txt", FOREIGN),
                copy(ARM_ZIP, DIGEST),
            ]
        ),
        mirrored(52, vec![]),
    ]);
    let runs = listing::mirror(&bytes(&answer)).unwrap();
    let whole = MirrorAsset {
        size: 16_177_000,
        sha256: Some(DIGEST.into()),
    };
    assert_eq!(
        runs.into_iter().collect::<Vec<_>>(),
        [
            (
                51,
                MirrorRun {
                    x86_64: Some(whole.clone()),
                    x86: None,
                    arm64: Some(whole),
                }
            ),
            (52, MirrorRun::default()),
        ]
    );
}

#[test]
fn a_mirror_answer_cuvee_does_not_know_is_refused() {
    let with = |change: &dyn Fn(&mut Value)| {
        let mut entry = mirrored(41, vec![copy(X86_64_ZIP, DIGEST)]);
        change(&mut entry);
        listing::mirror(&bytes(&json!([entry]))).unwrap_err()
    };
    assert_eq!(
        listing::mirror(b"<html>").unwrap_err(),
        "the answer is not JSON"
    );
    assert_eq!(
        listing::mirror(b"{}").unwrap_err(),
        "the list of releases is not a list"
    );
    assert_eq!(
        listing::mirror(b"[1]").unwrap_err(),
        "a release is not an object"
    );
    assert_eq!(
        with(&|r| r["draft"] = json!(null)),
        "\"draft\" is missing or not true or false"
    );
    assert_eq!(
        with(&|r| r["tag_name"] = json!(41)),
        "\"tag_name\" is missing or not text"
    );
    assert_eq!(
        with(&|r| r["assets"] = json!({})),
        "the mirror's run 41 has no list of files"
    );
    assert_eq!(
        with(&|r| r["assets"][0] = json!("file")),
        "a release file is not an object"
    );
    assert_eq!(
        with(&|r| r["assets"][0]["name"] = json!(null)),
        "\"name\" is missing or not text"
    );
    assert_eq!(
        with(&|r| r["assets"][0]["state"] = json!(null)),
        "\"state\" is missing or not text"
    );
    assert_eq!(
        with(&|r| r["assets"][0]["size"] = json!("big")),
        "\"size\" is missing or not a whole number"
    );
    assert_eq!(
        with(&|r| r["assets"][0]["digest"] = json!("md5:00")),
        "a digest, \"md5:00\", is not a SHA-256"
    );
}

#[test]
fn each_way_a_mirrored_build_can_fail_withholds_it_with_why() {
    let run = || Run {
        id: 41,
        sha: NEWEST.into(),
        title: "t".into(),
        date: "d".into(),
    };
    let dxmt = |sha256: Option<&str>| Artifact {
        sha256: sha256.map(str::to_owned),
        expired: false,
        expires: "e".into(),
    };
    let ours = |sha256: Option<&str>| MirrorAsset {
        size: 7,
        sha256: sha256.map(str::to_owned),
    };
    let whole = MirrorRun {
        x86_64: Some(ours(Some(DIGEST))),
        x86: Some(ours(Some(DIGEST_32))),
        arm64: None,
    };
    let theirs = |x86_64, x86| RunArtifacts {
        x86_64,
        x86,
        arm64: None,
    };
    let why = |theirs: RunArtifacts, copy: &MirrorRun| {
        listing::commit_build(run(), theirs, copy).unwrap_err().why
    };
    let good = || theirs(Some(dxmt(Some(DIGEST))), Some(dxmt(Some(DIGEST_32))));
    assert!(listing::commit_build(run(), good(), &whole).is_ok());
    assert_eq!(
        why(theirs(None, Some(dxmt(Some(DIGEST_32)))), &whole),
        "DXMT's run has no clang-release-x86_64-windows-cross"
    );
    assert_eq!(
        why(theirs(Some(dxmt(Some(DIGEST))), Some(dxmt(None))), &whole),
        "DXMT's CI lists no checksum for clang-release-x86-windows-cross"
    );
    let mut lacking = whole.clone();
    lacking.x86_64 = None;
    assert_eq!(
        why(good(), &lacking),
        "the mirror lacks clang-release-x86_64-windows-cross.zip"
    );
    for digest in [None, Some(FOREIGN), Some(DIGEST)] {
        let mut odd = whole.clone();
        odd.x86 = Some(ours(digest));
        assert_eq!(
            why(good(), &odd),
            "the mirror's clang-release-x86-windows-cross.zip is not DXMT's",
            "{digest:?}"
        );
    }
    let withheld = listing::commit_build(run(), theirs(None, None), &whole).unwrap_err();
    assert_eq!((withheld.sha.as_str(), withheld.run_id), (NEWEST, 41));
}

#[test]
fn an_arm_build_that_cannot_be_checked_leaves_the_build_for_intel_only_and_says_why() {
    let run = || Run {
        id: 41,
        sha: NEWEST.into(),
        title: "t".into(),
        date: "d".into(),
    };
    let dxmt = |sha256: Option<&str>| Artifact {
        sha256: sha256.map(str::to_owned),
        expired: false,
        expires: "e".into(),
    };
    let ours = |sha256: &str| MirrorAsset {
        size: 7,
        sha256: Some(sha256.to_owned()),
    };
    let theirs = |arm64| RunArtifacts {
        x86_64: Some(dxmt(Some(DIGEST))),
        x86: Some(dxmt(Some(DIGEST_32))),
        arm64,
    };
    let copy = |arm64| MirrorRun {
        x86_64: Some(ours(DIGEST)),
        x86: Some(ours(DIGEST_32)),
        arm64,
    };
    let intel_only = |theirs, copy: &MirrorRun| {
        let (build, why) = listing::commit_build(run(), theirs, copy).unwrap();
        assert_eq!(build.arm64, None);
        let why = why.unwrap();
        assert_eq!((why.sha.as_str(), why.run_id), (NEWEST, 41));
        why.why
    };
    assert_eq!(
        intel_only(theirs(None), &copy(Some(ours(DIGEST_ARM)))),
        "DXMT's run has no clang-release-arm64ec-windows-cross"
    );
    assert_eq!(
        intel_only(theirs(Some(dxmt(None))), &copy(Some(ours(DIGEST_ARM)))),
        "DXMT's CI lists no checksum for clang-release-arm64ec-windows-cross"
    );
    assert_eq!(
        intel_only(theirs(Some(dxmt(Some(DIGEST_ARM)))), &copy(None)),
        "the mirror lacks clang-release-arm64ec-windows-cross.zip"
    );
    let (build, why) = listing::commit_build(
        run(),
        theirs(Some(dxmt(Some(DIGEST_ARM)))),
        &copy(Some(ours(DIGEST_ARM))),
    )
    .unwrap();
    assert_eq!(why, None);
    assert_eq!(
        build.arm64.map(|arm64| (arm64.size, arm64.sha256)),
        Some((7, DIGEST_ARM.to_owned()))
    );
}

#[test]
fn an_arm_copy_that_is_not_dxmt_s_withholds_the_whole_build() {
    let run = Run {
        id: 41,
        sha: NEWEST.into(),
        title: "t".into(),
        date: "d".into(),
    };
    let dxmt = |sha256: &str| Artifact {
        sha256: Some(sha256.to_owned()),
        expired: false,
        expires: "e".into(),
    };
    let ours = |sha256: &str| MirrorAsset {
        size: 7,
        sha256: Some(sha256.to_owned()),
    };
    let theirs = RunArtifacts {
        x86_64: Some(dxmt(DIGEST)),
        x86: Some(dxmt(DIGEST_32)),
        arm64: Some(dxmt(DIGEST_ARM)),
    };
    let copy = MirrorRun {
        x86_64: Some(ours(DIGEST)),
        x86: Some(ours(DIGEST_32)),
        arm64: Some(ours(FOREIGN)),
    };
    let withheld = listing::commit_build(run, theirs, &copy).unwrap_err();
    assert_eq!(
        (withheld.run_id, withheld.why.as_str()),
        (
            41,
            "the mirror's clang-release-arm64ec-windows-cross.zip is not DXMT's"
        )
    );
}

//! GitHub's answers about DXMT, made from the builds they list: the
//! inverse of `listing`'s readers, in the shapes GitHub sends, for sample
//! disks to hold. `tests::answers_read_back_as_the_builds_they_list`
//! keeps the two in step.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::disk::{answer_file, download_file};
use super::download::download_path;
use super::http::{DXMT, MIRROR, artifacts_path, releases_path, runs_path, tags_path};
pub(crate) use super::listing::{
    ARTIFACT_ARM64, ARTIFACT_X86, ARTIFACT_X86_64, builtin_archive_name,
};
use super::listing::{
    BRANCH, DIGEST_PREFIX, DxmtCommitBuild, DxmtRelease, EVENT, SUCCESS, UPLOADED,
    mirror_asset_name, mirror_tag,
};

/// A run's status once it is over, which GitHub sends beside its
/// conclusion.
const COMPLETED: &str = "completed";
/// Characters of a commit id the mirror names its releases with.
const SHORT_SHA: usize = 7;

/// Each answer GitHub gives for DXMT's listing when it lists `releases`
/// and `commits`, newest first: the API's path and the answer's JSON.
pub(crate) fn answers(
    releases: &[DxmtRelease],
    commits: &[DxmtCommitBuild],
) -> Vec<(String, Vec<u8>)> {
    let tags = Value::Array(releases.iter().filter_map(tag).collect());
    let releases = Value::Array(releases.iter().map(release).collect());
    let runs = json!({
        "total_count": commits.len(),
        "workflow_runs": commits.iter().map(run).collect::<Vec<_>>(),
    });
    let mirror = Value::Array(commits.iter().map(mirrored).collect());
    let mut answers = vec![
        (releases_path(DXMT), releases),
        (runs_path(), runs),
        (releases_path(MIRROR), mirror),
        (tags_path(), tags),
    ];
    answers.extend(
        commits
            .iter()
            .map(|build| (artifacts_path(build.run_id), artifacts(build))),
    );
    answers
        .into_iter()
        .map(|(path, answer)| (path, answer.to_string().into_bytes()))
        .collect()
}

/// Where a sample disk at `root` keeps the API's answer for `path`, as
/// [`answers`] names it.
pub(crate) fn answer_at(root: &Path, path: &str) -> PathBuf {
    answer_file(root, path).unwrap_or_else(|| panic!("{path} is no answer GitHub's API sends"))
}

/// Where a sample disk at `root` keeps `release`'s archive.
pub(crate) fn release_archive_at(root: &Path, release: &DxmtRelease) -> PathBuf {
    let path = download_path(DXMT, &release.tag, &release.asset.name);
    download_file(root, &path).unwrap_or_else(|| panic!("{path} is no file GitHub serves"))
}

/// Where a sample disk at `root` keeps the mirror's copy of `build`'s CI
/// artifact `artifact`, [`ARTIFACT_X86_64`], [`ARTIFACT_X86`] or
/// [`ARTIFACT_ARM64`].
pub(crate) fn commit_archive_at(root: &Path, build: &DxmtCommitBuild, artifact: &str) -> PathBuf {
    let path = download_path(
        MIRROR,
        &mirror_tag(build.run_id),
        &mirror_asset_name(artifact),
    );
    download_file(root, &path).unwrap_or_else(|| panic!("{path} is no file GitHub serves"))
}

fn digest(sha256: Option<&str>) -> Value {
    sha256.map_or(Value::Null, |hex| json!(format!("{DIGEST_PREFIX}{hex}")))
}

fn release(release: &DxmtRelease) -> Value {
    let asset = &release.asset;
    json!({
        "tag_name": release.tag,
        "draft": false,
        "prerelease": release.prerelease,
        "published_at": release.published,
        "assets": [{
            "id": asset.id,
            "name": asset.name,
            "state": UPLOADED,
            "size": asset.size,
            "digest": digest(asset.sha256.as_deref()),
            "browser_download_url": format!(
                "https://github.com{}",
                download_path(DXMT, &release.tag, &asset.name)
            ),
        }],
    })
}

/// `release`'s tag, when the release says which commit it was made from.
fn tag(release: &DxmtRelease) -> Option<Value> {
    let commit = release.commit.as_deref()?;
    Some(json!({ "name": release.tag, "commit": { "sha": commit } }))
}

fn run(build: &DxmtCommitBuild) -> Value {
    json!({
        "id": build.run_id,
        "head_sha": build.sha,
        "head_branch": BRANCH,
        "event": EVENT,
        "status": COMPLETED,
        "conclusion": SUCCESS,
        "run_started_at": build.date,
        "head_commit": { "id": build.sha, "message": build.title },
    })
}

/// `build`'s artifacts by name: the Arm one only when it has it.
fn built(build: &DxmtCommitBuild) -> Vec<(&'static str, &super::RunArtifact)> {
    let mut built = vec![(ARTIFACT_X86_64, &build.x86_64), (ARTIFACT_X86, &build.x86)];
    built.extend(build.arm64.as_ref().map(|arm64| (ARTIFACT_ARM64, arm64)));
    built
}

fn artifacts(build: &DxmtCommitBuild) -> Value {
    let artifact = |name: &str, built: &super::RunArtifact| {
        json!({
            "name": name,
            "size_in_bytes": built.size,
            "digest": digest(Some(&built.sha256)),
            "expired": built.expired,
            "expires_at": built.expires,
        })
    };
    let listed: Vec<Value> = built(build)
        .into_iter()
        .map(|(name, built)| artifact(name, built))
        .collect();
    json!({ "artifacts": listed })
}

fn mirrored(build: &DxmtCommitBuild) -> Value {
    let copy = |artifact: &str, built: &super::RunArtifact| {
        json!({
            "name": mirror_asset_name(artifact),
            "state": UPLOADED,
            "size": built.size,
            "digest": digest(Some(&built.sha256)),
        })
    };
    json!({
        "tag_name": mirror_tag(build.run_id),
        "name": format!("dxmt-{}", &build.sha[..SHORT_SHA.min(build.sha.len())]),
        "draft": false,
        "prerelease": false,
        "published_at": build.date,
        "assets": built(build)
            .into_iter()
            .map(|(name, built)| copy(name, built))
            .collect::<Vec<_>>(),
    })
}

//! Each test confines its own process, which nextest runs alone.

use std::path::{Path, PathBuf};

use super::*;
use crate::digest;
use crate::github::testing::{answer_at, answers, release_archive_at};
use crate::github::{
    DxmtBuilds, DxmtCommitBuild, DxmtRelease, GithubClient, IntelOnlyBuild, ReleaseAsset,
    RunArtifact,
};
use crate::net::Download;
use crate::testing::sample_tempdir;

/// A folder this process is confined to, as a sample engine's disk is.
fn confined() -> (tempfile::TempDir, PathBuf) {
    let dir = sample_tempdir();
    let root = dir.path().canonicalize().unwrap();
    crate::fsx::confine_to(&root).unwrap();
    (dir, root)
}

fn put(file: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, bytes).unwrap();
}

const ARCHIVE: &[u8] = b"a made-up DXMT archive";

fn release(tag: &str, sha256: Option<String>) -> DxmtRelease {
    DxmtRelease {
        tag: tag.into(),
        published: "2026-04-23T10:52:06Z".into(),
        commit: None,
        built: "2026-04-23T10:52:06Z".into(),
        prerelease: false,
        asset: ReleaseAsset {
            id: 300,
            name: format!("dxmt-{tag}-builtin.tar.gz"),
            size: ARCHIVE.len() as u64,
            sha256,
        },
    }
}

fn commit(run_id: u64, sha: &str) -> DxmtCommitBuild {
    let artifact = |fill: &str| RunArtifact {
        size: 16_177_000,
        sha256: fill.repeat(64),
        expired: false,
        expires: "2027-02-28T06:58:10Z".into(),
    };
    DxmtCommitBuild {
        sha: sha.into(),
        title: "fix(d3d11): report tier 3".into(),
        date: "2026-11-30T06:58:10Z".into(),
        run_id,
        x86_64: artifact("a"),
        x86: artifact("b"),
        arm64: None,
    }
}

fn write_answers(root: &Path, releases: &[DxmtRelease], commits: &[DxmtCommitBuild]) {
    for (path, answer) in answers(releases, commits) {
        put(&answer_at(root, &path), &answer);
    }
}

#[test]
fn answers_read_back_as_the_builds_they_list() {
    let (_dir, root) = confined();
    // v0.81 is made from the commit of a listed build, v0.80 from one
    // before them, and v0.79 does not say.
    let mut current = release("v0.81", Some("c".repeat(64)));
    current.asset.name = "dxmt-v0.81.tar.gz".into();
    current.commit = Some("2".repeat(40));
    current.built = commit(42, "").date;
    let mut older = release("v0.80", None);
    older.commit = Some("9".repeat(40));
    let releases = vec![current, older, release("v0.79", None)];
    let mut with_arm = commit(43, &"1".repeat(40));
    with_arm.arm64 = Some(with_arm.x86.clone());
    let commits = vec![
        with_arm,
        commit(42, &"2".repeat(40)),
        commit(41, &"3".repeat(40)),
    ];
    write_answers(&root, &releases, &commits);
    let intel_only = |run_id, sha: &str| IntelOnlyBuild {
        sha: sha.repeat(40),
        run_id,
        why: "DXMT's run has no clang-release-arm64ec-windows-cross".into(),
    };
    let listed = GithubClient::on_sample_disk(&root)
        .unwrap()
        .list_dxmt_builds()
        .unwrap();
    assert_eq!(
        listed,
        DxmtBuilds {
            releases,
            commits,
            withheld: Vec::new(),
            intel_only: vec![intel_only(42, "2"), intel_only(41, "3")],
            withheld_releases: Vec::new(),
        }
    );
}

#[test]
fn a_build_whose_answer_is_missing_is_not_listed() {
    let (_dir, root) = confined();
    let listed = vec![commit(43, &"1".repeat(40))];
    let gone = commit(42, &"2".repeat(40));
    write_answers(&root, &[release("v0.80", None)], &listed);
    let builds = GithubClient::on_sample_disk(&root)
        .unwrap()
        .list_dxmt_builds()
        .unwrap();
    assert_eq!(builds.commits, listed);
    assert!(!builds.commits.contains(&gone));
}

#[test]
fn a_disk_with_no_answers_reads_as_github_out_of_reach() {
    let (_dir, root) = confined();
    let error = GithubClient::on_sample_disk(&root)
        .unwrap()
        .list_dxmt_builds()
        .unwrap_err();
    assert_eq!(
        error,
        GithubError::Network {
            at: "api.github.com/repos/3Shain/dxmt/releases".into(),
            why: MISSING.into(),
        }
    );
}

#[test]
fn github_is_read_from_a_disk_only_while_confined_to_it() {
    let dir = sample_tempdir();
    let error = Answers::of_sample_disk(dir.path()).unwrap_err();
    assert!(matches!(error, Error::NotSampleDisk { .. }), "{error}");
}

#[test]
fn github_is_not_read_from_another_disk_than_the_one_confined_to() {
    let (_dir, _root) = confined();
    let other = sample_tempdir();
    let error = Answers::of_sample_disk(other.path()).unwrap_err();
    assert!(matches!(error, Error::NotSampleDisk { .. }), "{error}");
}

#[test]
fn an_address_whose_parts_lead_out_names_no_file() {
    let dir = Path::new("/answers");
    for path in [
        "/repos/../x",
        "/repos/./x",
        "/repos//x",
        "/repos/a\\b",
        "/..",
        "",
    ] {
        assert_eq!(place(dir, API_HOST, path, ""), None, "{path:?}");
    }
    assert_eq!(
        place(dir, API_HOST, "/repos/a/releases?per_page=30", ".json"),
        Some(PathBuf::from(
            "/answers/api.github.com/repos/a/releases.json"
        ))
    );
}

#[test]
fn an_answer_behind_a_link_out_of_the_disk_is_refused() {
    let (_dir, root) = confined();
    let outside = sample_tempdir();
    put(&outside.path().join("releases.json"), b"[]");
    let repository = answer_at(&root, "/repos/3Shain/dxmt/releases")
        .parent()
        .unwrap()
        .to_path_buf();
    std::fs::create_dir_all(repository.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(outside.path(), &repository).unwrap();
    let answers = Answers::of_sample_disk(&root).unwrap();
    let error = answers
        .answer("/repos/3Shain/dxmt/releases", u64::MAX)
        .unwrap_err();
    assert!(
        matches!(&error, GithubError::UnexpectedAnswer { why, .. } if why.contains("leads out")),
        "{error}"
    );
}

#[test]
fn an_answer_larger_than_the_limit_is_refused_unread() {
    let (_dir, root) = confined();
    put(&answer_at(&root, "/repos/3Shain/dxmt/releases"), b"[  ]");
    let answers = Answers::of_sample_disk(&root).unwrap();
    assert_eq!(
        answers.answer("/repos/3Shain/dxmt/releases", 3),
        Err(GithubError::TooLarge {
            at: "api.github.com/repos/3Shain/dxmt/releases".into(),
            limit: 3,
        })
    );
    assert_eq!(
        answers.answer("/repos/3Shain/dxmt/releases", 4),
        Ok(b"[  ]".to_vec())
    );
}

#[test]
fn a_download_from_the_disk_is_checked_against_its_listing() {
    let (_dir, root) = confined();
    let listed = release("v0.80", Some(digest::sha256_hex(ARCHIVE)));
    put(&release_archive_at(&root, &listed), ARCHIVE);
    let client = GithubClient::on_sample_disk(&root).unwrap();
    let to = root.join("downloads/archive.tar.gz");
    let done = client
        .download_release(&listed, &to, &mut |_| std::ops::ControlFlow::Continue(()))
        .unwrap();
    assert_eq!(done, Download::Complete);
    assert_eq!(std::fs::read(&to).unwrap(), ARCHIVE);
}

#[test]
fn a_download_from_the_disk_that_is_not_the_listed_build_is_refused() {
    let (_dir, root) = confined();
    let listed = release("v0.80", Some("d".repeat(64)));
    put(&release_archive_at(&root, &listed), ARCHIVE);
    let client = GithubClient::on_sample_disk(&root).unwrap();
    let to = root.join("downloads/archive.tar.gz");
    let error = client
        .download_release(&listed, &to, &mut |_| std::ops::ControlFlow::Continue(()))
        .unwrap_err();
    assert!(
        matches!(&error, GithubError::Damaged { why, .. } if why.contains("checksum")),
        "{error}"
    );
    assert!(!to.exists());
}

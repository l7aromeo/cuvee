//! Preparing a made-up DXMT release, served by a server on this Mac in
//! github.com's place, signed with a throwaway chain and a stand-in
//! signer. Nothing reaches GitHub.

use std::cell::RefCell;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use super::*;
use crate::authenticode::{self, SignatureState};
use crate::dxmt::payload::testing::{write_32, write_64, write_arm64, write_release};
use crate::github::{
    DxmtCommitBuild, DxmtRelease, GithubClient, GithubError, ReleaseAsset, RunArtifact,
};
use crate::jobs::TargetOutcome;
use crate::patch::testing::FakeSigner;
use crate::paths::Paths;
use crate::signing::testing::{KEY_READ, Sequence, identity, kept};
use crate::testing::{Immutable, tempdir};
use crate::testing::{Server, answer};
use crate::{digest, dxmt};

const TAG: &str = "v0.80";
const ARCHIVE: &str = "dxmt-v0.80-builtin.tar.gz";
const PAGE: &str = "/3Shain/dxmt/releases/download/v0.80/dxmt-v0.80-builtin.tar.gz";

/// A release archive as DXMT packs one, made from a made-up tree.
fn archive(tree: impl FnOnce(&Path)) -> Vec<u8> {
    let dir = tempdir();
    let root = dir.path().join("root");
    fs::create_dir(&root).unwrap();
    tree(&root);
    let archive = dir.path().join(ARCHIVE);
    let status = Command::new("/usr/bin/tar")
        .arg("-c")
        .arg("-z")
        .arg("-f")
        .arg(&archive)
        .arg("-C")
        .arg(&root)
        .arg(TAG)
        .status()
        .unwrap();
    assert!(status.success());
    fs::read(archive).unwrap()
}

fn release(archive: &[u8]) -> DxmtRelease {
    DxmtRelease {
        tag: TAG.into(),
        published: "2026-04-23T10:52:06Z".into(),
        commit: None,
        built: "2026-04-23T10:52:06Z".into(),
        prerelease: false,
        asset: ReleaseAsset {
            id: 300,
            name: ARCHIVE.into(),
            size: archive.len() as u64,
            sha256: Some(digest::sha256_hex(archive)),
        },
    }
}

/// A job's steps and log lines; cancels once a step starting with
/// `cancel_at` begins.
struct Recorder {
    steps: RefCell<Vec<String>>,
    lines: RefCell<Vec<String>>,
    progress: RefCell<Vec<(u64, Option<u64>)>>,
    cancel_at: Option<&'static str>,
    cancel: CancelToken,
}

impl Recorder {
    fn new(cancel_at: Option<&'static str>) -> Recorder {
        Recorder {
            steps: RefCell::default(),
            lines: RefCell::default(),
            progress: RefCell::default(),
            cancel_at,
            cancel: CancelToken::new(),
        }
    }
}

impl JobSink for Recorder {
    fn step(&self, text: &str) {
        if self.cancel_at.is_some_and(|at| text.starts_with(at)) {
            self.cancel.cancel();
        }
        self.steps.borrow_mut().push(text.to_owned());
    }

    fn log(&self, line: &str) {
        self.lines.borrow_mut().push(line.to_owned());
    }

    fn target_finished(&self, _: &Path, _: &TargetOutcome) {}

    fn progress(&self, done: u64, total: Option<u64>) {
        self.progress.borrow_mut().push((done, total));
    }
}

struct Setup {
    tmp: tempfile::TempDir,
    paths: Paths,
    server: Server,
    archive: Vec<u8>,
}

impl Setup {
    fn new(served: Vec<u8>) -> Setup {
        let tmp = tempdir();
        let paths = Paths::under_home(&tmp.path().join("home"));
        let body = served.clone();
        let server = Server::start(move |seen, _| {
            if seen.target == PAGE {
                answer(200, &[("Content-Type", "application/gzip")], &body)
            } else {
                answer(404, &[], b"")
            }
        });
        Setup {
            tmp,
            paths,
            server,
            archive: served,
        }
    }

    fn release() -> Setup {
        Setup::new(archive(write_release))
    }

    fn engine_with(&self, signer: FakeSigner) -> Engine {
        let store = kept(&self.paths.signing(), identity());
        Engine::new(self.paths.clone())
            .with_github(GithubClient::local(
                self.server.port,
                Duration::from_secs(2),
            ))
            .with_signer(Box::new(signer))
            .with_key_store(Box::new(store))
    }

    fn engine(&self) -> Engine {
        self.engine_with(FakeSigner::default())
    }

    fn work(&self) -> PathBuf {
        self.paths.downloads().join(WORK_DIR)
    }

    /// True when no build is kept for reuse.
    fn nothing_kept(&self) -> bool {
        !crate::downloads::kept_dir(&self.paths).exists()
    }

    /// The kept builds, sorted.
    fn kept(&self) -> Vec<String> {
        let mut names: Vec<String> =
            fs::read_dir(crate::downloads::kept_dir(&self.paths).join("DXMT"))
                .map(|entries| {
                    entries
                        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                        .collect()
                })
                .unwrap_or_default();
        names.sort();
        names
    }

    /// What is left in the work folder, sorted.
    fn left(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.work())
            .map(|entries| {
                entries
                    .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }
}

#[test]
fn a_release_is_downloaded_checked_gathered_and_signed() {
    let setup = Setup::release();
    let sink = Recorder::new(None);
    let payload = setup
        .engine()
        .prepare_dxmt(
            &DxmtBuild::Release(release(&setup.archive)),
            &sink,
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(payload.root(), setup.work().join(TAG));
    assert_eq!(payload.build(), TAG);
    assert!(!payload.has_d3d12());
    for dll in payload.dlls() {
        let state =
            authenticode::pe_signature(&fs::read(&dll).unwrap(), identity().root()).unwrap();
        assert_eq!(state, SignatureState::Ours, "{}", dll.display());
    }
    assert_eq!(setup.left(), vec![TAG.to_owned()]);
    assert_eq!(
        *sink.steps.borrow(),
        [
            signing::KEYCHAIN_STEP,
            "Downloading DXMT v0.80",
            "Checking DXMT v0.80",
            "Signing DXMT v0.80"
        ]
    );
    let size = setup.archive.len() as u64;
    assert_eq!(sink.progress.borrow().last(), Some(&(size, Some(size))));
    assert!(sink.lines.borrow().is_empty());
}

#[test]
fn the_run_says_it_waits_on_the_keychain_while_the_key_is_read() {
    let setup = Setup::release();
    let sequence = Sequence::default();
    let store = sequence.store(Box::new(kept(&setup.paths.signing(), identity())));
    let engine = Engine::new(setup.paths.clone())
        .with_github(GithubClient::local(
            setup.server.port,
            Duration::from_secs(2),
        ))
        .with_signer(Box::new(FakeSigner::default()))
        .with_key_store(Box::new(store));
    engine
        .prepare_dxmt(
            &DxmtBuild::Release(release(&setup.archive)),
            &sequence,
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(
        sequence.events()[..3],
        [signing::KEYCHAIN_STEP, KEY_READ, "Downloading DXMT v0.80"]
    );
}

#[test]
fn what_an_earlier_run_left_is_cleared_first() {
    let setup = Setup::release();
    let work = setup.work();
    for dir in [TAG, "v0.80.unpacked"] {
        fs::create_dir_all(work.join(dir).join("old")).unwrap();
        fs::write(work.join(dir).join("old/stale.dll"), b"stale").unwrap();
    }
    fs::write(work.join(ARCHIVE), b"a partial archive").unwrap();
    let payload = setup
        .engine()
        .prepare_dxmt(
            &DxmtBuild::Release(release(&setup.archive)),
            &Recorder::new(None),
            &CancelToken::new(),
        )
        .unwrap();
    assert!(!payload.root().join("old").exists());
    assert_eq!(setup.left(), vec![TAG.to_owned()]);
}

#[test]
fn without_a_key_store_nothing_is_downloaded() {
    let setup = Setup::release();
    let engine = Engine::new(setup.paths.clone()).with_github(GithubClient::local(
        setup.server.port,
        Duration::from_secs(2),
    ));
    let error = engine
        .prepare_dxmt(
            &DxmtBuild::Release(release(&setup.archive)),
            &Recorder::new(None),
            &CancelToken::new(),
        )
        .unwrap_err();
    assert!(
        matches!(error, Error::Signing(SigningError::KeyStore(_))),
        "{error:?}"
    );
    assert!(setup.server.seen().is_empty());
    assert!(setup.left().is_empty());
    assert!(setup.nothing_kept());
}

#[test]
fn a_cancel_leaves_nothing_of_the_build() {
    for at in ["Downloading", "Checking"] {
        let setup = Setup::release();
        let sink = Recorder::new(Some(at));
        let error = setup
            .engine()
            .prepare_dxmt(
                &DxmtBuild::Release(release(&setup.archive)),
                &sink,
                &sink.cancel,
            )
            .unwrap_err();
        assert!(matches!(error, Error::Cancelled), "{at}: {error:?}");
        assert!(setup.left().is_empty(), "{at}: {:?}", setup.left());
        assert!(!sink.steps.borrow().iter().any(|s| s.starts_with("Signing")));
    }
}

#[test]
fn a_cancel_on_the_last_chunk_still_stops() {
    let setup = Setup::release();
    let sink = Recorder::new(None);
    let cancel = CancelToken::new();
    let size = setup.archive.len() as u64;
    let late = LateCancel {
        inner: &sink,
        cancel: &cancel,
        at: size,
    };
    let error = setup
        .engine()
        .prepare_dxmt(&DxmtBuild::Release(release(&setup.archive)), &late, &cancel)
        .unwrap_err();
    assert!(matches!(error, Error::Cancelled), "{error:?}");
    assert!(setup.left().is_empty());
    assert!(setup.nothing_kept());
    assert_eq!(
        *sink.steps.borrow(),
        [signing::KEYCHAIN_STEP, "Downloading DXMT v0.80"]
    );
}

/// Cancels once the progress reaches `at` bytes: the download's last
/// chunk.
struct LateCancel<'a> {
    inner: &'a Recorder,
    cancel: &'a CancelToken,
    at: u64,
}

impl JobSink for LateCancel<'_> {
    fn step(&self, text: &str) {
        self.inner.step(text);
    }

    fn log(&self, line: &str) {
        self.inner.log(line);
    }

    fn target_finished(&self, _: &Path, _: &TargetOutcome) {}

    fn progress(&self, done: u64, _: Option<u64>) {
        if done == self.at {
            self.cancel.cancel();
        }
    }
}

#[test]
fn a_damaged_download_leaves_nothing() {
    let setup = Setup::release();
    let mut listed = release(&setup.archive);
    listed.asset.sha256 = Some(digest::sha256_hex(b"another archive"));
    let error = setup
        .engine()
        .prepare_dxmt(
            &DxmtBuild::Release(listed),
            &Recorder::new(None),
            &CancelToken::new(),
        )
        .unwrap_err();
    assert!(
        matches!(
            &error,
            Error::Dxmt(DxmtError::Download(GithubError::Damaged { .. }))
        ),
        "{error:?}"
    );
    assert!(setup.left().is_empty());
    assert!(setup.nothing_kept());
}

#[test]
fn an_archive_that_is_not_a_dxmt_build_leaves_nothing() {
    let setup = Setup::new(archive(|root| {
        write_release(root);
        fs::remove_file(root.join("v0.80/x86_64-windows/nvngx.dll")).unwrap();
    }));
    let error = setup
        .engine()
        .prepare_dxmt(
            &DxmtBuild::Release(release(&setup.archive)),
            &Recorder::new(None),
            &CancelToken::new(),
        )
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        dxmt::DxmtError::Missing {
            file: "x86_64-windows/nvngx.dll".into()
        }
        .to_string()
    );
    assert!(setup.left().is_empty());
    assert!(setup.nothing_kept());
}

#[test]
fn a_build_that_cannot_be_signed_leaves_nothing() {
    let setup = Setup::release();
    let failing = FakeSigner {
        fail: true,
        ..FakeSigner::default()
    };
    let error = setup
        .engine_with(failing)
        .prepare_dxmt(
            &DxmtBuild::Release(release(&setup.archive)),
            &Recorder::new(None),
            &CancelToken::new(),
        )
        .unwrap_err();
    assert!(
        matches!(&error, Error::Dxmt(DxmtError::Signing { .. })),
        "{error:?}"
    );
    assert!(setup.left().is_empty());
    assert!(setup.nothing_kept());
}

#[test]
fn a_leftover_that_cannot_be_removed_stops_before_downloading() {
    use std::os::unix::fs::PermissionsExt;
    let setup = Setup::release();
    let stuck = setup.work().join(TAG).join("inner");
    fs::create_dir_all(&stuck).unwrap();
    fs::write(stuck.join("file"), b"x").unwrap();
    fs::set_permissions(&stuck, fs::Permissions::from_mode(0o500)).unwrap();
    let error = setup
        .engine()
        .prepare_dxmt(
            &DxmtBuild::Release(release(&setup.archive)),
            &Recorder::new(None),
            &CancelToken::new(),
        )
        .unwrap_err();
    fs::set_permissions(&stuck, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(
        matches!(&error, Error::Dxmt(DxmtError::Io { path, .. }) if *path == setup.work().join(TAG).display().to_string()),
        "{error:?}"
    );
    assert!(setup.server.seen().is_empty());
}

#[test]
fn a_work_folder_that_cannot_be_looked_into_stops_before_downloading() {
    let setup = Setup::release();
    fs::create_dir_all(setup.paths.downloads()).unwrap();
    fs::write(setup.work(), b"a file where Cuvee's folder goes").unwrap();
    let error = setup
        .engine()
        .prepare_dxmt(
            &DxmtBuild::Release(release(&setup.archive)),
            &Recorder::new(None),
            &CancelToken::new(),
        )
        .unwrap_err();
    assert!(
        matches!(&error, Error::Dxmt(DxmtError::Io { path, .. }) if *path == setup.work().join(ARCHIVE).display().to_string()),
        "{error:?}"
    );
    assert!(setup.server.seen().is_empty());
}

const COMMIT: &str = "f0f9000034f5c67d20798784df0cf53d9db6976d";
const MIRROR_RUN: &str = "/l7aromeo/dxmt-builds/releases/download/run-41/";

/// A CI artifact as GitHub serves it: a zip of meson's install folder.
fn artifact_zip(tree: impl FnOnce(&Path)) -> Vec<u8> {
    let dir = tempdir();
    let root = dir.path().join("install");
    fs::create_dir(&root).unwrap();
    tree(&root);
    let zip = dir.path().join("artifact.zip");
    let status = Command::new("/usr/bin/ditto")
        .arg("-c")
        .arg("-k")
        .arg(&root)
        .arg(&zip)
        .status()
        .unwrap();
    assert!(status.success());
    fs::read(zip).unwrap()
}

fn listed(zip: &[u8]) -> RunArtifact {
    RunArtifact {
        size: zip.len() as u64,
        sha256: digest::sha256_hex(zip),
        expired: false,
        expires: "2027-02-28T06:58:10Z".into(),
    }
}

/// The mirror serving run 41's zips: the two x86 ones, and the Arm one
/// when it has it.
struct Mirror {
    server: Server,
    x86_64: Vec<u8>,
    x86: Vec<u8>,
    arm64: Option<Vec<u8>>,
}

impl Mirror {
    fn new(x86_64: Vec<u8>, x86: Vec<u8>) -> Mirror {
        Mirror::serving(x86_64, x86, None)
    }

    fn serving(x86_64: Vec<u8>, x86: Vec<u8>, arm64: Option<Vec<u8>>) -> Mirror {
        let (big, small, arm) = (x86_64.clone(), x86.clone(), arm64.clone());
        let server = Server::start(move |seen, _| match seen.target.strip_prefix(MIRROR_RUN) {
            Some("clang-release-x86_64-windows-cross.zip") => {
                answer(200, &[("Content-Type", "application/zip")], &big)
            }
            Some("clang-release-x86-windows-cross.zip") => {
                answer(200, &[("Content-Type", "application/zip")], &small)
            }
            Some("clang-release-arm64ec-windows-cross.zip") => match &arm {
                Some(arm) => answer(200, &[("Content-Type", "application/zip")], arm),
                None => answer(404, &[], b""),
            },
            _ => answer(404, &[], b""),
        });
        Mirror {
            server,
            x86_64,
            x86,
            arm64,
        }
    }

    /// Both x86 halves and the Arm one, as DXMT's arm64ec artifact holds
    /// it.
    fn with_arm() -> Mirror {
        Mirror::serving(
            artifact_zip(|root| write_64(root, true)),
            artifact_zip(write_32),
            Some(artifact_zip(write_arm64)),
        )
    }

    fn whole() -> Mirror {
        Mirror::new(
            artifact_zip(|root| write_64(root, true)),
            artifact_zip(write_32),
        )
    }

    fn build(&self) -> DxmtCommitBuild {
        DxmtCommitBuild {
            sha: COMMIT.into(),
            title: "fix(airconv): correct the name".into(),
            date: "2026-11-30T06:58:10Z".into(),
            run_id: 41,
            x86_64: listed(&self.x86_64),
            x86: listed(&self.x86),
            arm64: self.arm64.as_deref().map(listed),
        }
    }

    fn setup(&self) -> Setup {
        let tmp = tempdir();
        let paths = Paths::under_home(&tmp.path().join("home"));
        Setup {
            tmp,
            paths,
            server: Server::start(|_, _| answer(404, &[], b"")),
            archive: Vec::new(),
        }
    }

    fn engine(&self, setup: &Setup) -> Engine {
        let store = kept(&setup.paths.signing(), identity());
        Engine::new(setup.paths.clone())
            .with_github(GithubClient::local(
                self.server.port,
                Duration::from_secs(2),
            ))
            .with_signer(Box::new(FakeSigner::default()))
            .with_key_store(Box::new(store))
    }
}

#[test]
fn a_commit_build_comes_from_the_mirror_in_two_halves_with_d3d12() {
    let mirror = Mirror::whole();
    let setup = mirror.setup();
    let sink = Recorder::new(None);
    let payload = mirror
        .engine(&setup)
        .prepare_dxmt(
            &DxmtBuild::Commit(mirror.build()),
            &sink,
            &CancelToken::new(),
        )
        .unwrap();
    assert!(payload.has_d3d12());
    assert_eq!(payload.root(), setup.work().join("run-41"));
    // A commit build is named by its short id.
    assert_eq!(payload.build(), &mirror.build().sha[..7]);
    for dll in payload.dlls() {
        let state =
            authenticode::pe_signature(&fs::read(&dll).unwrap(), identity().root()).unwrap();
        assert_eq!(state, SignatureState::Ours, "{}", dll.display());
    }
    assert_eq!(setup.left(), vec!["run-41".to_owned()]);
    assert_eq!(
        *sink.steps.borrow(),
        [
            signing::KEYCHAIN_STEP,
            "Downloading DXMT f0f9000",
            "Checking DXMT f0f9000",
            "Signing DXMT f0f9000"
        ]
    );
    let total = (mirror.x86_64.len() + mirror.x86.len()) as u64;
    assert_eq!(sink.progress.borrow().last(), Some(&(total, Some(total))));
}

#[test]
fn a_commit_build_whose_second_half_is_not_dxmt_s_leaves_nothing() {
    let mirror = Mirror::whole();
    let setup = mirror.setup();
    let mut build = mirror.build();
    build.x86.sha256 = digest::sha256_hex(b"another zip");
    let error = mirror
        .engine(&setup)
        .prepare_dxmt(
            &DxmtBuild::Commit(build),
            &Recorder::new(None),
            &CancelToken::new(),
        )
        .unwrap_err();
    assert!(
        matches!(&error, Error::Dxmt(DxmtError::Download(GithubError::Damaged { name, .. })) if name == "clang-release-x86-windows-cross.zip"),
        "{error:?}"
    );
    assert!(setup.left().is_empty(), "{:?}", setup.left());
}

#[test]
fn a_commit_build_missing_its_32_bit_half_is_refused() {
    let mirror = Mirror::new(
        artifact_zip(|root| write_64(root, true)),
        artifact_zip(|root| fs::write(root.join("README"), b"no DLLs").unwrap()),
    );
    let setup = mirror.setup();
    let error = mirror
        .engine(&setup)
        .prepare_dxmt(
            &DxmtBuild::Commit(mirror.build()),
            &Recorder::new(None),
            &CancelToken::new(),
        )
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        DxmtError::Missing {
            file: "i386-windows/".into()
        }
        .to_string()
    );
    assert!(setup.left().is_empty());
    assert!(setup.nothing_kept());
}

mod install;

// MARK: Builds kept for reuse

/// The served release's kept folder name.
fn kept_release(archive: &[u8]) -> String {
    format!("{TAG}-{}", &digest::sha256_hex(archive)[..12])
}

/// The times `page` was asked for.
fn asked(server: &Server, page: &str) -> usize {
    server
        .seen()
        .iter()
        .filter(|seen| seen.target == page)
        .count()
}

#[test]
fn a_second_prepare_reuses_the_kept_archive_and_says_so() {
    let setup = Setup::release();
    let engine = setup.engine();
    let build = DxmtBuild::Release(release(&setup.archive));
    engine
        .prepare_dxmt(&build, &Recorder::new(None), &CancelToken::new())
        .unwrap();
    assert_eq!(setup.kept(), [kept_release(&setup.archive)]);

    let sink = Recorder::new(None);
    let payload = engine
        .prepare_dxmt(&build, &sink, &CancelToken::new())
        .unwrap();
    assert_eq!(asked(&setup.server, PAGE), 1);
    assert_eq!(
        *sink.steps.borrow(),
        [
            signing::KEYCHAIN_STEP,
            "Checking DXMT v0.80",
            "Signing DXMT v0.80"
        ]
    );
    assert_eq!(
        *sink.lines.borrow(),
        ["Reusing DXMT v0.80 kept in Downloads"]
    );
    for dll in payload.dlls() {
        let state =
            authenticode::pe_signature(&fs::read(&dll).unwrap(), identity().root()).unwrap();
        assert_eq!(state, SignatureState::Ours, "{}", dll.display());
    }
    assert_eq!(setup.left(), vec![TAG.to_owned()]);
    let kept = crate::downloads::kept_dir(&setup.paths)
        .join("DXMT")
        .join(kept_release(&setup.archive))
        .join(ARCHIVE);
    assert_eq!(fs::read(kept).unwrap(), setup.archive);
}

#[test]
fn an_old_build_that_cannot_be_removed_past_the_last_two_says_so() {
    let setup = Setup::release();
    let shelf = crate::downloads::kept_dir(&setup.paths).join("DXMT");
    // Two builds kept before, the older one stuck.
    let now = std::time::SystemTime::now();
    for (name, age) in [("v0.70-old", 2), ("v0.72-older", 1)] {
        let entry = shelf.join(name);
        fs::create_dir_all(&entry).unwrap();
        fs::write(entry.join(ARCHIVE), b"archive").unwrap();
        let record = entry.join("record");
        fs::write(&record, "").unwrap();
        fs::File::options()
            .write(true)
            .open(&record)
            .unwrap()
            .set_modified(now - Duration::from_secs(60 * age))
            .unwrap();
    }
    let stuck = shelf.join("v0.70-old");
    let _locked = Immutable::set(&stuck.join(ARCHIVE));

    let sink = Recorder::new(None);
    setup
        .engine()
        .prepare_dxmt(
            &DxmtBuild::Release(release(&setup.archive)),
            &sink,
            &CancelToken::new(),
        )
        .unwrap();
    assert!(stuck.exists());
    let lines = sink.lines.borrow();
    let left = lines
        .iter()
        .find(|line| line.starts_with("DXMT v0.70-old kept in Downloads "))
        .unwrap_or_else(|| panic!("{lines:?}"));
    assert!(
        left.contains("is past the last 2 kept, and it could not be removed: "),
        "{left}"
    );
    assert!(
        left.ends_with(&format!(" Remove {} by hand.", stuck.display())),
        "{left}"
    );
}

#[test]
fn a_build_is_kept_once_a_prepare_keeps_its_archive() {
    let setup = Setup::release();
    let engine = setup.engine();
    let build = DxmtBuild::Release(release(&setup.archive));
    assert!(!engine.is_dxmt_kept(&build));
    engine
        .prepare_dxmt(&build, &Recorder::new(None), &CancelToken::new())
        .unwrap();
    assert!(engine.is_dxmt_kept(&build));
    // Listed with another checksum, it is not the build kept.
    let mut listed = release(&setup.archive);
    listed.asset.sha256 = Some(digest::sha256_hex(b"another archive"));
    assert!(!engine.is_dxmt_kept(&DxmtBuild::Release(listed)));
    // Listed at another size, the kept archive is not the one wanted.
    let mut resized = release(&setup.archive);
    resized.asset.size += 1;
    assert!(!engine.is_dxmt_kept(&DxmtBuild::Release(resized)));
    // Listed without a checksum, it is never downloaded, so never kept.
    let mut unchecked = release(&setup.archive);
    unchecked.asset.sha256 = None;
    assert!(!engine.is_dxmt_kept(&DxmtBuild::Release(unchecked)));
    assert_eq!(setup.kept(), [kept_release(&setup.archive)]);
}

#[test]
fn a_commit_build_is_kept_only_with_both_archives() {
    let mirror = Mirror::whole();
    let setup = mirror.setup();
    let engine = mirror.engine(&setup);
    let build = DxmtBuild::Commit(mirror.build());
    engine
        .prepare_dxmt(&build, &Recorder::new(None), &CancelToken::new())
        .unwrap();
    assert!(engine.is_dxmt_kept(&build));
    let name = format!("f0f9000-{}", &digest::sha256_hex(&mirror.x86_64)[..12]);
    let entry = crate::downloads::kept_dir(&setup.paths)
        .join("DXMT")
        .join(&name);
    fs::remove_file(entry.join("run-41-x86.zip")).unwrap();
    assert!(!engine.is_dxmt_kept(&build));
}

#[test]
fn a_kept_archive_changed_since_is_refused_and_downloaded_again() {
    let setup = Setup::release();
    let engine = setup.engine();
    let build = DxmtBuild::Release(release(&setup.archive));
    engine
        .prepare_dxmt(&build, &Recorder::new(None), &CancelToken::new())
        .unwrap();
    let kept = crate::downloads::kept_dir(&setup.paths)
        .join("DXMT")
        .join(kept_release(&setup.archive))
        .join(ARCHIVE);
    let mut changed = setup.archive.clone();
    changed[0] ^= 0xff;
    fs::write(&kept, changed).unwrap();

    let sink = Recorder::new(None);
    engine
        .prepare_dxmt(&build, &sink, &CancelToken::new())
        .unwrap();
    assert_eq!(asked(&setup.server, PAGE), 2);
    assert_eq!(
        *sink.lines.borrow(),
        [format!(
            "DXMT v0.80 kept in Downloads was not reused: {ARCHIVE}'s checksum is not the one expected. It is downloaded again."
        )]
    );
    assert_eq!(fs::read(&kept).unwrap(), setup.archive);
}

#[test]
fn a_build_listed_with_another_checksum_is_not_the_kept_one() {
    let setup = Setup::release();
    let engine = setup.engine();
    engine
        .prepare_dxmt(
            &DxmtBuild::Release(release(&setup.archive)),
            &Recorder::new(None),
            &CancelToken::new(),
        )
        .unwrap();
    // DXMT replaced the archive: the kept one is not it.
    let mut listed = release(&setup.archive);
    listed.asset.sha256 = Some(digest::sha256_hex(b"another archive"));
    let error = engine
        .prepare_dxmt(
            &DxmtBuild::Release(listed),
            &Recorder::new(None),
            &CancelToken::new(),
        )
        .unwrap_err();
    assert!(
        matches!(
            &error,
            Error::Dxmt(DxmtError::Download(GithubError::Damaged { .. }))
        ),
        "{error:?}"
    );
    assert_eq!(asked(&setup.server, PAGE), 2);
    assert_eq!(setup.kept(), [kept_release(&setup.archive)]);
}

#[test]
fn a_commit_build_is_kept_whole_and_reused() {
    let mirror = Mirror::whole();
    let setup = mirror.setup();
    let engine = mirror.engine(&setup);
    let build = DxmtBuild::Commit(mirror.build());
    engine
        .prepare_dxmt(&build, &Recorder::new(None), &CancelToken::new())
        .unwrap();
    let name = format!("f0f9000-{}", &digest::sha256_hex(&mirror.x86_64)[..12]);
    assert_eq!(setup.kept(), std::slice::from_ref(&name));
    let entry = crate::downloads::kept_dir(&setup.paths)
        .join("DXMT")
        .join(&name);
    assert_eq!(
        fs::read(entry.join("run-41-x86_64.zip")).unwrap(),
        mirror.x86_64
    );
    assert_eq!(fs::read(entry.join("run-41-x86.zip")).unwrap(), mirror.x86);

    let sink = Recorder::new(None);
    let payload = engine
        .prepare_dxmt(&build, &sink, &CancelToken::new())
        .unwrap();
    assert!(payload.has_d3d12());
    assert_eq!(mirror.server.seen().len(), 2);
    assert_eq!(
        *sink.lines.borrow(),
        ["Reusing DXMT f0f9000 kept in Downloads"]
    );
}

#[test]
fn a_commit_build_with_its_arm_half_comes_in_three_archives() {
    let mirror = Mirror::with_arm();
    let setup = mirror.setup();
    let sink = Recorder::new(None);
    let engine = mirror.engine(&setup);
    let build = DxmtBuild::Commit(mirror.build());
    let payload = engine
        .prepare_dxmt(&build, &sink, &CancelToken::new())
        .unwrap();
    assert!(payload.has_arm64());
    assert!(payload.has_d3d12_for(Arch::Intel));
    assert!(!payload.has_d3d12_for(Arch::Arm));
    let arm64 = mirror.arm64.as_ref().map_or(0, Vec::len);
    let total = (mirror.x86_64.len() + mirror.x86.len() + arm64) as u64;
    assert_eq!(sink.progress.borrow().last(), Some(&(total, Some(total))));
    assert_eq!(mirror.server.seen().len(), 3);
    // Kept under a name of its own, with the Arm archive beside the others.
    let name = format!(
        "f0f9000-{}-arm64",
        &digest::sha256_hex(&mirror.x86_64)[..12]
    );
    assert_eq!(setup.kept(), std::slice::from_ref(&name));
    let entry = crate::downloads::kept_dir(&setup.paths)
        .join("DXMT")
        .join(&name);
    assert_eq!(
        fs::read(entry.join("run-41-arm64.zip")).ok(),
        mirror.arm64.clone()
    );
    assert!(engine.is_dxmt_kept(&build));
    let again = Recorder::new(None);
    let payload = engine
        .prepare_dxmt(&build, &again, &CancelToken::new())
        .unwrap();
    assert!(payload.has_arm64());
    assert_eq!(mirror.server.seen().len(), 3);
}

#[test]
fn a_commit_build_kept_before_its_arm_half_is_downloaded_again_whole() {
    let mirror = Mirror::with_arm();
    let setup = mirror.setup();
    let engine = mirror.engine(&setup);
    let mut without = mirror.build();
    without.arm64 = None;
    let without = DxmtBuild::Commit(without);
    let payload = engine
        .prepare_dxmt(&without, &Recorder::new(None), &CancelToken::new())
        .unwrap();
    assert!(!payload.has_arm64());
    assert_eq!(mirror.server.seen().len(), 2);

    let with = DxmtBuild::Commit(mirror.build());
    assert!(engine.is_dxmt_kept(&without));
    assert!(!engine.is_dxmt_kept(&with));
    let sink = Recorder::new(None);
    let payload = engine
        .prepare_dxmt(&with, &sink, &CancelToken::new())
        .unwrap();
    assert!(payload.has_arm64());
    assert_eq!(mirror.server.seen().len(), 5);
    assert!(sink.lines.borrow().is_empty(), "{:?}", sink.lines.borrow());
}

#[test]
fn a_commit_build_whose_arm_half_is_not_dxmt_s_leaves_nothing() {
    let mirror = Mirror::with_arm();
    let setup = mirror.setup();
    let mut build = mirror.build();
    if let Some(arm64) = build.arm64.as_mut() {
        arm64.sha256 = digest::sha256_hex(b"another zip");
    }
    let error = mirror
        .engine(&setup)
        .prepare_dxmt(
            &DxmtBuild::Commit(build),
            &Recorder::new(None),
            &CancelToken::new(),
        )
        .unwrap_err();
    assert!(
        matches!(&error, Error::Dxmt(DxmtError::Download(GithubError::Damaged { name, .. })) if name == "clang-release-arm64ec-windows-cross.zip"),
        "{error:?}"
    );
    assert!(setup.left().is_empty(), "{:?}", setup.left());
    assert!(setup.nothing_kept());
}

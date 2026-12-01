//! Preparing a made-up DXMT release, served by a server on this Mac in
//! github.com's place, signed with a throwaway chain and a stand-in
//! signer. Nothing reaches GitHub.

use std::cell::RefCell;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use super::*;
use crate::authenticode::{self, SignatureState};
use crate::dxmt::payload::tests::write_release;
use crate::github::{GithubClient, GithubError, ReleaseAsset};
use crate::jobs::TargetOutcome;
use crate::patch::testing::FakeSigner;
use crate::paths::Paths;
use crate::signing::testing::{identity, kept};
use crate::testing::{Server, answer};
use crate::{digest, dxmt};

const TAG: &str = "v0.80";
const ARCHIVE: &str = "dxmt-v0.80-builtin.tar.gz";
const PAGE: &str = "/3Shain/dxmt/releases/download/v0.80/dxmt-v0.80-builtin.tar.gz";

/// A release archive as DXMT packs one, made from a made-up tree.
fn archive(tree: impl FnOnce(&Path)) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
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
    _tmp: tempfile::TempDir,
    paths: Paths,
    server: Server,
    archive: Vec<u8>,
}

impl Setup {
    fn new(served: Vec<u8>) -> Setup {
        let tmp = tempfile::tempdir().unwrap();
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
            _tmp: tmp,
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
        .prepare_dxmt_release(&release(&setup.archive), &sink, &CancelToken::new())
        .unwrap();
    assert_eq!(payload.root(), setup.work().join(TAG));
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
        .prepare_dxmt_release(
            &release(&setup.archive),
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
        .prepare_dxmt_release(
            &release(&setup.archive),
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
}

#[test]
fn a_cancel_leaves_nothing_of_the_build() {
    for at in ["Downloading", "Checking"] {
        let setup = Setup::release();
        let sink = Recorder::new(Some(at));
        let error = setup
            .engine()
            .prepare_dxmt_release(&release(&setup.archive), &sink, &sink.cancel)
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
        .prepare_dxmt_release(&release(&setup.archive), &late, &cancel)
        .unwrap_err();
    assert!(matches!(error, Error::Cancelled), "{error:?}");
    assert!(setup.left().is_empty());
    assert_eq!(*sink.steps.borrow(), ["Downloading DXMT v0.80"]);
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
        .prepare_dxmt_release(&listed, &Recorder::new(None), &CancelToken::new())
        .unwrap_err();
    assert!(
        matches!(
            &error,
            Error::Dxmt(DxmtError::Download(GithubError::Damaged { .. }))
        ),
        "{error:?}"
    );
    assert!(setup.left().is_empty());
}

#[test]
fn an_archive_that_is_not_a_dxmt_build_leaves_nothing() {
    let setup = Setup::new(archive(|root| {
        write_release(root);
        fs::remove_file(root.join("v0.80/x86_64-windows/nvngx.dll")).unwrap();
    }));
    let error = setup
        .engine()
        .prepare_dxmt_release(
            &release(&setup.archive),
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
        .prepare_dxmt_release(
            &release(&setup.archive),
            &Recorder::new(None),
            &CancelToken::new(),
        )
        .unwrap_err();
    assert!(
        matches!(&error, Error::Dxmt(DxmtError::Signing { .. })),
        "{error:?}"
    );
    assert!(setup.left().is_empty());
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
        .prepare_dxmt_release(
            &release(&setup.archive),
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
        .prepare_dxmt_release(
            &release(&setup.archive),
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

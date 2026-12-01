//! Whole GPTK jobs on made-up CrossOver bundles in temporary folders, with
//! a server on this Mac standing in for Apple and serving a compressed
//! image made in the test. Nothing reaches Apple, every cookie is made up,
//! and the signing chain is a throwaway one.

use std::cell::RefCell;
use std::sync::OnceLock;
use std::time::Duration;

use super::*;
use crate::apple::testing::{Server, answer, redirect};
use crate::apple::{AppleClient, AppleCookie, AppleError, GPTK_NAME_PREFIX, gptk_releases};
use crate::authenticode::SignatureState;
use crate::crossover::ProcessProbe;
use crate::dmg::testing::{compressed, hdiutil_lock};
use crate::gptk::install::testing::{Gptk, ORIGINAL_SITE};
use crate::gptk::{GptkSource, Verifier};
use crate::patch::testing::FakeSigner;
use crate::paths::Paths;
use crate::signing::testing::{identity, kept};

/// CrossOver's version in the made-up bundles.
const VERSION: &str = "27.0.0.1";
/// A made-up path of the image, in the listing's shape.
const REMOTE_PATH: &str = "/Developer_Tools/Sample_Kit/Sample_Kit.dmg";
/// The start of the download endpoint's path.
const DOWNLOAD: &str = "/services-account/download";
/// The cookie Apple's download endpoint sets for the CDN.
const DOWNLOAD_AUTH: &str = "ADCDownloadAuth=made-up";

fn release() -> GptkRelease {
    let listing = format!(
        r#"{{"resultCode":0,"downloads":[{{"name":"{GPTK_NAME_PREFIX}9.0","dateModified":"11/30/26 18:19","files":[{{"remotePath":"{REMOTE_PATH}"}}]}}]}}"#
    );
    gptk_releases(listing.as_bytes()).unwrap().remove(0)
}

/// A server that serves `image` as Apple does: the endpoint sets the
/// download cookie and redirects to the CDN, which wants it back.
fn apple(image: Vec<u8>) -> Server {
    Server::start(move |seen, port| {
        if seen.target.starts_with(DOWNLOAD) {
            let path = seen.target.split_once("path=").map_or("", |(_, p)| p);
            redirect(
                302,
                &format!("http://127.0.0.1:{port}/cdn{path}"),
                Some(&format!("{DOWNLOAD_AUTH}; Path=/")),
            )
        } else if seen
            .cookie
            .as_deref()
            .is_some_and(|c| c.contains(DOWNLOAD_AUTH))
        {
            answer(200, &[("Content-Type", "application/octet-stream")], &image)
        } else {
            redirect(302, "/unauthorized/", None)
        }
    })
}

struct Accept;

impl Verifier for Accept {
    fn verify_apple(&self, _: &Path) -> std::result::Result<(), String> {
        Ok(())
    }
}

/// Lists `running` as the only running programs.
struct Running(Vec<PathBuf>);

impl ProcessProbe for Running {
    fn executables(&self) -> std::result::Result<Vec<PathBuf>, String> {
        Ok(self.0.clone())
    }
}

/// Hears a job, and cancels it when told to, after the first install or
/// on the first progress report.
#[derive(Default)]
struct Recorder {
    steps: RefCell<Vec<String>>,
    lines: RefCell<Vec<String>>,
    finished: RefCell<Vec<(PathBuf, TargetOutcome)>>,
    progress: RefCell<Vec<(u64, Option<u64>)>>,
    cancel_after_install: Option<CancelToken>,
    cancel_on_progress: Option<CancelToken>,
}

impl JobSink for Recorder {
    fn step(&self, text: &str) {
        self.steps.borrow_mut().push(text.to_owned());
    }

    fn log(&self, line: &str) {
        self.lines.borrow_mut().push(line.to_owned());
    }

    fn target_finished(&self, path: &Path, outcome: &TargetOutcome) {
        self.finished
            .borrow_mut()
            .push((path.to_path_buf(), outcome.clone()));
        if let Some(token) = &self.cancel_after_install {
            token.cancel();
        }
    }

    fn progress(&self, done: u64, total: Option<u64>) {
        self.progress.borrow_mut().push((done, total));
        if let Some(token) = &self.cancel_on_progress {
            token.cancel();
        }
    }
}

struct Fixture {
    tmp: tempfile::TempDir,
    server: Server,
    paths: Paths,
}

/// A made-up CrossOver bundle named `name`, holding CrossOver's own GPTK.
fn bundle(root: &Path, name: &str) -> PathBuf {
    let app = root.join(format!("Applications/{name}.app"));
    let lib = app.join("Contents/SharedSupport/CrossOver/lib");
    fs::create_dir_all(lib.join("wine/x86_64-unix")).unwrap();
    let mut info = plist::Dictionary::new();
    info.insert(
        "CFBundleIdentifier".into(),
        "com.codeweavers.CrossOver".into(),
    );
    info.insert("CFBundleVersion".into(), VERSION.into());
    plist::Value::Dictionary(info)
        .to_file_xml(app.join("Contents/Info.plist"))
        .unwrap();
    Gptk::crossover(ORIGINAL_SITE, 1).write(&lib.join("apple_gptk"));
    // CrossOver's fallback, which is only shown.
    Gptk::crossover(ORIGINAL_SITE, 7).write(&lib.join("apple_gptk3"));
    app
}

/// Apple's image as these tests serve it, made once per run: converting
/// takes seconds, and every test would pay them again per mutant.
fn image() -> Vec<u8> {
    static IMAGE: OnceLock<Vec<u8>> = OnceLock::new();
    IMAGE
        .get_or_init(|| {
            let _hdiutil = hdiutil_lock();
            let dir = tempfile::tempdir().unwrap();
            let image = compressed(dir.path(), "GPTK", |source| {
                Gptk::image(ORIGINAL_SITE, 2).write(&source.join("redist/lib"));
            });
            fs::read(image).unwrap()
        })
        .clone()
}

fn fixture() -> Fixture {
    let server = apple(image());
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::under_home(&tmp.path().join("home"));
    Fixture { tmp, server, paths }
}

impl Fixture {
    fn app(&self, name: &str) -> PathBuf {
        bundle(self.tmp.path(), name)
    }

    fn engine(&self) -> Engine {
        let store = kept(&self.paths.signing(), identity());
        self.engine_without_key().with_key_store(Box::new(store))
    }

    fn engine_without_key(&self) -> Engine {
        Engine::new(self.paths.clone())
            .with_apple(AppleClient::local(self.server.port, Duration::from_secs(2)))
            .with_verifier(Box::new(Accept))
            .with_process_probe(Box::new(Running(Vec::new())))
            .with_signer(Box::new(FakeSigner::default()))
    }

    fn cookies() -> AppleCookies {
        AppleCookies::new([AppleCookie {
            name: "myacinfo".into(),
            value: "made-up".into(),
            domain: "apple.com".into(),
            path: "/".into(),
            expires: None,
        }])
        .unwrap()
    }

    fn install(
        &self,
        engine: &Engine,
        apps: &[PathBuf],
        sink: &Recorder,
        cancel: &CancelToken,
    ) -> Result<GptkJobReport> {
        engine.install_gptk(apps, &release(), &mut Fixture::cookies(), sink, cancel)
    }

    /// Everything under the bundles and the keep root.
    fn snapshot(&self) -> crate::gptk::tree::Manifest {
        crate::gptk::tree::Manifest::of_tree(self.tmp.path(), None).unwrap()
    }

    fn nothing_attached_or_downloaded(&self) {
        assert_eq!(
            dmg::sweep(&self.paths.mounts()).unwrap(),
            Vec::<PathBuf>::new()
        );
        assert!(!self.paths.downloads().join(IMAGE_NAME).exists());
    }
}

fn outcomes(report: &GptkJobReport) -> Vec<TargetOutcome> {
    report.installs.iter().map(|i| i.outcome.clone()).collect()
}

#[test]
fn gptk_is_downloaded_once_installed_signed_and_put_back() {
    let f = fixture();
    // After the fixture, which takes the lock itself to make the image.
    let _hdiutil = hdiutil_lock();
    let app = f.app("CrossOver");
    let engine = f.engine();
    let sink = Recorder::default();
    let mut cookies = Fixture::cookies();
    let report = engine
        .install_gptk(
            std::slice::from_ref(&app),
            &release(),
            &mut cookies,
            &sink,
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(outcomes(&report), [TargetOutcome::Done], "{:?}", sink.lines);
    let install = &report.installs[0];
    assert_eq!(
        (install.path.as_path(), install.name.as_str()),
        (app.as_path(), "CrossOver")
    );
    assert_eq!(
        install.source,
        GptkSource::Cuvee {
            release: release().name
        }
    );
    let states: Vec<_> = install.dlls.iter().map(|d| d.state.clone()).collect();
    assert_eq!(
        states
            .iter()
            .filter(|s| **s == SignatureState::Ours)
            .count(),
        6
    );
    assert_eq!(
        states
            .iter()
            .filter(|s| **s == SignatureState::Others)
            .count(),
        1
    );
    assert!(
        cookies.names().any(|n| n == "ADCDownloadAuth"),
        "{cookies:?}"
    );
    assert_eq!(
        *sink.steps.borrow(),
        [
            "Downloading GPTK",
            "Checking GPTK",
            "Installing GPTK into CrossOver"
        ]
    );
    assert!(!sink.progress.borrow().is_empty());
    assert_eq!(sink.finished.borrow().len(), 1);
    f.nothing_attached_or_downloaded();

    let view = engine.inspect_runner(&app).unwrap();
    let current = view
        .gptk
        .iter()
        .find(|g| g.kind == GptkKind::Current)
        .unwrap();
    assert!(current.original_kept);
    assert_eq!(current.source, install.source);
    let fallback = view
        .gptk
        .iter()
        .find(|g| g.kind == GptkKind::Fallback)
        .unwrap();
    assert!(!fallback.original_kept);
    assert_eq!(fallback.source, GptkSource::CodeWeavers);

    let restored = engine.restore_gptk(&[app], &sink).unwrap();
    assert_eq!(outcomes(&restored), [TargetOutcome::Done]);
    assert_eq!(restored.installs[0].source, GptkSource::CodeWeavers);
}

#[test]
fn nothing_is_asked_of_apple_or_touched_while_a_job_cannot_start() {
    let f = fixture();
    let app = f.app("CrossOver");
    let before = f.snapshot();
    let sink = Recorder::default();
    let cancel = CancelToken::new();

    let error = f
        .install(
            &f.engine_without_key(),
            std::slice::from_ref(&app),
            &sink,
            &cancel,
        )
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "the signing key could not be read or saved: no key store was given"
    );

    let running = f.engine().with_process_probe(Box::new(Running(vec![
        app.join("Contents/MacOS/CrossOver"),
    ])));
    let error = f
        .install(&running, std::slice::from_ref(&app), &sink, &cancel)
        .unwrap_err();
    assert!(
        matches!(&error, Error::Blocked { reasons } if reasons == &[Blocker::Running { app: app.clone() }]),
        "{error:?}"
    );

    let error = f
        .install(&f.engine(), &[f.tmp.path().to_path_buf()], &sink, &cancel)
        .unwrap_err();
    assert!(matches!(error, Error::NotRunner { .. }), "{error:?}");

    cancel.cancel();
    let error = f
        .install(&f.engine(), std::slice::from_ref(&app), &sink, &cancel)
        .unwrap_err();
    assert_eq!(error.to_string(), "Cancelled. Nothing was changed.");

    assert!(f.server.seen().is_empty());
    let mut after = f.snapshot();
    // The first install with a key store writes the chain's certificates.
    after.files.retain(|path, _| !path.contains("/Signing/"));
    assert_eq!(after, before);
}

#[test]
fn a_cancel_during_the_download_changes_nothing() {
    let f = fixture();
    let app = f.app("CrossOver");
    let before = f.snapshot();
    let cancel = CancelToken::new();
    let sink = Recorder {
        cancel_on_progress: Some(cancel.clone()),
        ..Recorder::default()
    };
    let error = f.install(&f.engine(), &[app], &sink, &cancel).unwrap_err();
    assert!(matches!(error, Error::Cancelled), "{error:?}");
    f.nothing_attached_or_downloaded();
    let mut after = f.snapshot();
    after.files.retain(|path, _| !path.contains("/Signing/"));
    assert_eq!(after, before);
}

#[test]
fn a_cancel_after_one_install_reports_it_and_leaves_the_rest() {
    let f = fixture();
    // After the fixture, which takes the lock itself to make the image.
    let _hdiutil = hdiutil_lock();
    let apps = [f.app("CrossOver"), f.app("CrossOver Preview")];
    let cancel = CancelToken::new();
    let sink = Recorder {
        cancel_after_install: Some(cancel.clone()),
        ..Recorder::default()
    };
    let report = f.install(&f.engine(), &apps, &sink, &cancel).unwrap();
    assert_eq!(
        outcomes(&report),
        [
            TargetOutcome::Done,
            TargetOutcome::Refused {
                reason: "Cancelled before GPTK went in, so it was left as it was.".into()
            }
        ]
    );
    assert_eq!(report.installs[1].source, GptkSource::CodeWeavers);
    f.nothing_attached_or_downloaded();
}

#[test]
fn an_expired_session_ends_the_job_and_hands_back_what_apple_set() {
    let f = fixture();
    let app = f.app("CrossOver");
    let server = Server::start(|_, _| {
        answer(
            200,
            &[
                ("Content-Type", "text/html"),
                ("Set-Cookie", "myacinfo=renewed; Path=/"),
            ],
            b"<html>Sign in</html>",
        )
    });
    let engine = f
        .engine()
        .with_apple(AppleClient::local(server.port, Duration::from_secs(2)));
    let mut cookies = Fixture::cookies();
    let error = engine
        .install_gptk(
            &[app],
            &release(),
            &mut cookies,
            &Recorder::default(),
            &CancelToken::new(),
        )
        .unwrap_err();
    assert!(
        matches!(error, Error::Apple(AppleError::SignInNeeded)),
        "{error:?}"
    );
    assert_eq!(
        cookies.iter().next().map(|c| c.value.as_str()),
        Some("renewed")
    );
    f.nothing_attached_or_downloaded();
}

#[test]
fn volumes_without_room_for_what_goes_on_them_block() {
    let volume = |path: &Path| match path.to_str()? {
        p if p.starts_with("/a") => Some((1, 300)),
        p if p.starts_with("/b") => Some((2, 100)),
        _ => None,
    };
    let needs = |list: &[(&str, u64)]| -> Vec<(PathBuf, u64)> {
        list.iter().map(|(p, n)| (PathBuf::from(p), *n)).collect()
    };
    assert_eq!(
        space_blockers(&needs(&[("/a/1", 200), ("/a/2", 100)]), volume),
        []
    );
    assert_eq!(
        space_blockers(
            &needs(&[("/a/1", 200), ("/a/2", 101), ("/b", 100), ("/c", 999)]),
            volume
        ),
        [Blocker::NotEnoughSpace {
            path: "/a/1".into(),
            needed: 301,
            available: 300
        }]
    );
    assert_eq!(
        space_blockers(&needs(&[("/b", u64::MAX), ("/b/x", 1)]), volume),
        [Blocker::NotEnoughSpace {
            path: "/b".into(),
            needed: u64::MAX,
            available: 100
        }]
    );
    let here = free_space(Path::new("/nonexistent/below/root")).unwrap();
    assert_eq!(free_space(Path::new("/")).unwrap().0, here.0);
}

#[test]
fn a_cancel_when_nothing_changed_is_reported_as_cancelled() {
    let f = fixture();
    let apps = [f.app("CrossOver"), f.app("CrossOver Preview")];
    let _hdiutil = hdiutil_lock();
    let first = f.install(
        &f.engine(),
        &apps[..1],
        &Recorder::default(),
        &CancelToken::new(),
    );
    assert_eq!(outcomes(&first.unwrap()), [TargetOutcome::Done]);
    let before = f.snapshot();
    let cancel = CancelToken::new();
    let sink = Recorder {
        cancel_after_install: Some(cancel.clone()),
        ..Recorder::default()
    };
    let error = f.install(&f.engine(), &apps, &sink, &cancel).unwrap_err();
    assert!(matches!(error, Error::Cancelled), "{error:?}");
    assert_eq!(
        sink.finished
            .borrow()
            .iter()
            .map(|(_, o)| o.clone())
            .collect::<Vec<_>>()[0],
        TargetOutcome::Unchanged
    );
    assert_eq!(f.snapshot(), before);
    f.nothing_attached_or_downloaded();
}

#[test]
fn a_job_needs_room_for_the_image_each_new_tree_and_each_first_kept_tree() {
    let f = fixture();
    let app = f.app("CrossOver");
    let install = crossover::inspect(&app).unwrap();
    let dir = install::current_dir(&install).unwrap();
    let originals = f.paths.originals("CrossOver", VERSION);
    let downloads = f.paths.downloads();
    let installs = std::slice::from_ref(&install);
    assert_eq!(
        space_needs(&f.paths, installs, true),
        [
            (downloads, IMAGE_BYTES),
            (dir.clone(), TREE_BYTES),
            (originals.clone(), TREE_BYTES)
        ]
    );
    assert_eq!(
        space_needs(&f.paths, installs, false),
        [(dir.clone(), TREE_BYTES)]
    );
    fs::create_dir_all(originals.join("apple_gptk")).unwrap();
    assert_eq!(space_needs(&f.paths, installs, true).len(), 2);
}

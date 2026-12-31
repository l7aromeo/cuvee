//! Whole GPTK jobs on made-up CrossOver bundles in temporary folders, with
//! a server on this Mac standing in for Apple and serving a compressed
//! image made in the test. Nothing reaches Apple, every cookie is made up,
//! and the signing chain is a throwaway one.

use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use super::*;
use crate::apple::{AppleClient, AppleCookie, AppleError, GPTK_NAME_PREFIX, gptk_releases};
use crate::authenticode::SignatureState;
use crate::crossover::ProcessProbe;
use crate::gptk::mirror::{self, MIRRORED};
use crate::gptk::tree::Manifest;
use crate::gptk::{GptkSource, Verifier};
use crate::patch::testing::FakeSigner;
use crate::paths::Paths;
use crate::report::{FileReport, FileState, Outcome};
use crate::signing::testing::{DeniedStore, KEY_READ, Sequence, identity, kept};
use crate::testing::{Immutable, tempdir};
use crate::testing::{Server, answer, redirect};

mod licence;

/// A bottle's user.reg before anything trusts Cuvee's root.
const BOTTLE_USER_REG: &str = "WINE REGISTRY Version 2
;; All keys relative to REGISTRY\\\\User\\\\S-1-5-21-0-0-0-1000

#arch=win64

[Environment] 1794223111
\"TEMP\"=\"C:\\\\temp\"
";

/// What CrossOver leaves in a bottle's system32 for `dll`.
fn placeholder(dll: &str) -> Vec<u8> {
    format!("placeholder for {dll}").into_bytes()
}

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

/// Lists `running` as the only running programs.
struct Running(Vec<PathBuf>);

impl ProcessProbe for Running {
    fn executables(&self) -> std::result::Result<Vec<PathBuf>, String> {
        Ok(self.0.clone())
    }

    fn wine_processes(&self) -> std::result::Result<Vec<crate::crossover::WineProcess>, String> {
        Ok(Vec::new())
    }
    fn force_quit(&self, pid: u32) -> std::result::Result<(), String> {
        Err(format!("no test of this probe quits pid {pid}"))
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
    /// Cancels once this target is finished.
    cancel_after: Option<(PathBuf, CancelToken)>,
    /// Cancels once a step starting with this begins.
    cancel_at_step: Option<(&'static str, CancelToken)>,
}

impl JobSink for Recorder {
    fn step(&self, text: &str) {
        if let Some((at, token)) = &self.cancel_at_step
            && text.starts_with(at)
        {
            token.cancel();
        }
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
        if let Some((target, token)) = &self.cancel_after
            && target == path
        {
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
    crate::testing::crossover_bundle(root, name, VERSION)
}

/// Apple's image as these tests serve it, made once per test process
/// (each test's own under nextest), since converting takes about a second.
fn image() -> Vec<u8> {
    crate::testing::gptk_image()
}

fn fixture() -> Fixture {
    fixture_with(image())
}

/// [`fixture`], Apple serving `image`.
fn fixture_with(image: Vec<u8>) -> Fixture {
    let server = apple(image);
    let tmp = tempdir();
    let mut paths = Paths::under_home(&tmp.path().join("home"));
    // Where `bundle` puts the made-up bundles, so the real folder is never
    // searched.
    paths.applications = vec![tmp.path().join("Applications")];
    paths.bottle_dir = tmp.path().join("Bottles");
    Fixture { tmp, server, paths }
}

impl Fixture {
    fn app(&self, name: &str) -> PathBuf {
        bundle(self.tmp.path(), name)
    }

    /// The made-up CrossOver named `name`, as found where it was made; a
    /// path where none is when there is no such CrossOver.
    fn found(&self, name: &str) -> PathBuf {
        crossover::find(&self.paths)
            .into_iter()
            .find(|install| install.name == name)
            .map_or_else(|| self.tmp.path().join("none"), |install| install.app)
    }

    /// A made-up bottle named `name` on `backend`, with CrossOver's
    /// placeholders in system32.
    fn bottle(&self, name: &str, backend: &str) -> PathBuf {
        let dir = self.paths.bottle_dir.join(name);
        let system32 = dir.join("drive_c/windows/system32");
        fs::create_dir_all(&system32).unwrap();
        fs::write(
            dir.join("cxbottle.conf"),
            format!("[EnvironmentVariables]\n\"CX_GRAPHICS_BACKEND\" = \"{backend}\"\n"),
        )
        .unwrap();
        fs::write(dir.join(USER_REG), BOTTLE_USER_REG).unwrap();
        for dll in MIRRORED {
            fs::write(system32.join(dll), placeholder(dll)).unwrap();
        }
        dir
    }

    fn engine(&self) -> Engine {
        let store = kept(&self.paths.signing(), identity());
        self.engine_without_key().with_key_store(Box::new(store))
    }

    fn engine_without_key(&self) -> Engine {
        Engine::new(self.paths.clone())
            .with_apple(AppleClient::local(self.server.port, Duration::from_secs(2)))
            .with_verifier(Box::new(crate::testing::AcceptApple))
            .with_process_probe(Box::new(Running(Vec::new())))
            .with_signer(Box::new(FakeSigner::default()))
            .with_macos_major(Some(METALFX_MACOS))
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
        self.install_into(engine, apps, &[], sink, cancel)
    }

    /// Installs into `apps`, then into `bottles` from the first of `apps`,
    /// or with none from the CrossOver named "CrossOver".
    fn install_into(
        &self,
        engine: &Engine,
        apps: &[PathBuf],
        bottles: &[PathBuf],
        sink: &Recorder,
        cancel: &CancelToken,
    ) -> Result<GptkJobReport> {
        let source = apps
            .first()
            .cloned()
            .unwrap_or_else(|| self.found("CrossOver"));
        self.install_from(engine, apps, bottles, &source, sink, cancel)
    }

    /// Installs into `apps`, then into `bottles` from `source`.
    fn install_from(
        &self,
        engine: &Engine,
        apps: &[PathBuf],
        bottles: &[PathBuf],
        source: &Path,
        sink: &Recorder,
        cancel: &CancelToken,
    ) -> Result<GptkJobReport> {
        engine.install_gptk(
            &crate::identity::testing::legacy_cards(apps),
            Some(GptkBottles { source, bottles }),
            &release(),
            &mut Fixture::cookies(),
            sink,
            cancel,
        )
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
    let app = f.app("CrossOver");
    let engine = f.engine();
    let sink = Recorder::default();
    let mut cookies = Fixture::cookies();
    let report = engine
        .install_gptk(
            &crate::identity::testing::legacy_cards(std::slice::from_ref(&app)),
            None,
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
            release: "9.0".into()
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
            signing::KEYCHAIN_STEP,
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

    let restored = engine.restore_gptk(&[app], &[], &sink).unwrap();
    assert_eq!(outcomes(&restored), [TargetOutcome::Done]);
    assert_eq!(restored.installs[0].source, GptkSource::CodeWeavers);
}

#[test]
fn the_run_says_it_waits_on_the_keychain_while_the_key_is_read() {
    let f = fixture();
    let app = f.app("CrossOver");
    let sequence = Sequence::default();
    let engine = f
        .engine_without_key()
        .with_key_store(Box::new(sequence.store(Box::new(DeniedStore))));
    let error = engine
        .install_gptk(
            &crate::identity::testing::legacy_cards(std::slice::from_ref(&app)),
            None,
            &release(),
            &mut Fixture::cookies(),
            &sequence,
            &CancelToken::new(),
        )
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "the signing key could not be read or saved: the user denied access"
    );
    assert_eq!(sequence.events(), [signing::KEYCHAIN_STEP, KEY_READ]);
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
            TargetOutcome::Cancelled {
                reason: "Cancelled before GPTK went in, so it was left as it was.".into()
            }
        ]
    );
    assert_eq!(report.installs[1].source, GptkSource::CodeWeavers);
    f.nothing_attached_or_downloaded();
    // The image was whole and checked before the cancel, so it is kept.
    assert_eq!(fs::read(kept_image(&f)).unwrap(), image());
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
            &crate::identity::testing::legacy_cards(&[app]),
            None,
            &release(),
            &mut cookies,
            &Recorder::default(),
            &CancelToken::new(),
        )
        .unwrap_err();
    assert!(
        matches!(error, Error::Apple(AppleError::SignInNeeded(_))),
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
    // Made first: it writes the chain's certificates.
    let engine = f.engine();
    let before = f.snapshot();
    // Cancelled once the image is downloaded, before any CrossOver changed.
    let cancel = CancelToken::new();
    let sink = Recorder {
        cancel_at_step: Some(("Checking GPTK", cancel.clone())),
        ..Recorder::default()
    };
    let error = f.install(&engine, &apps, &sink, &cancel).unwrap_err();
    assert!(matches!(error, Error::Cancelled), "{error:?}");
    let refused = TargetOutcome::Cancelled {
        reason: "Cancelled before GPTK went in, so it was left as it was.".into(),
    };
    assert_eq!(
        sink.finished
            .borrow()
            .iter()
            .map(|(_, o)| o.clone())
            .collect::<Vec<_>>(),
        [refused.clone(), refused]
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

#[test]
fn putting_back_needs_room_for_the_tree_alone_where_an_install_needs_more() {
    let f = fixture();
    let app = [f.app("CrossOver")];
    let engine = f.engine();
    let room_for_a_tree = |_: &Path| Some((1, TREE_BYTES));
    let prepared = |purpose| engine.prepare_gptk_with(&app, &[], purpose, room_for_a_tree);
    assert!(prepared(Purpose::Restore).is_ok());
    let Err(Error::Blocked { reasons }) = prepared(Purpose::Install) else {
        panic!("an install started without room for it");
    };
    assert!(matches!(
        reasons.as_slice(),
        [Blocker::NotEnoughSpace {
            available: TREE_BYTES,
            ..
        }]
    ));
}

fn bottle_outcomes(report: &GptkJobReport) -> Vec<TargetOutcome> {
    report.bottles.iter().map(|b| b.outcome.clone()).collect()
}

fn states(files: &[FileReport]) -> Vec<(String, FileState, FileState, Outcome)> {
    files
        .iter()
        .map(|f| {
            (
                f.label.clone(),
                f.before.clone(),
                f.after.clone(),
                f.outcome.clone(),
            )
        })
        .collect()
}

/// Each file of a bottle's part, labelled, in one state with one outcome.
fn all(
    before: FileState,
    after: FileState,
    outcome: Outcome,
) -> Vec<(String, FileState, FileState, Outcome)> {
    [
        crate::certstore::TRUSTED_ROOT,
        METALFX.key,
        NVIDIA_EXTENSION.key,
        MIRRORED[0],
        MIRRORED[1],
    ]
    .map(|label| {
        (
            label.to_owned(),
            before.clone(),
            after.clone(),
            outcome.clone(),
        )
    })
    .to_vec()
}

#[test]
fn gptk_reaches_each_bottle_named_and_leaves_it_again() {
    let f = fixture();
    let app = f.app("CrossOver");
    let games = f.bottle("Games", "d3dmetal");
    let engine = f.engine();
    let fresh = engine
        .inspect_bottle(&games, RunnerKind::CrossOver.identities())
        .unwrap();
    assert_eq!(fresh.trusts_cuvee_ca, FileState::Original);
    let sink = Recorder::default();
    let report = f
        .install_into(
            &engine,
            std::slice::from_ref(&app),
            std::slice::from_ref(&games),
            &sink,
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(
        bottle_outcomes(&report),
        [TargetOutcome::Done],
        "{:?}",
        sink.lines
    );
    let part = &report.bottles[0];
    assert_eq!(
        (part.path.as_path(), part.name.as_str()),
        (games.as_path(), "Games")
    );
    assert_eq!(
        states(&part.files),
        all(FileState::Original, FileState::Patched, Outcome::Patched)
    );
    let gptk = install::current_dir(&crossover::inspect(&app).unwrap()).unwrap();
    for dll in MIRRORED {
        assert_eq!(
            fs::read(games.join("drive_c/windows/system32").join(dll)).unwrap(),
            fs::read(mirror::source(&gptk, dll, Arch::Intel)).unwrap()
        );
    }
    assert!(
        sink.steps
            .borrow()
            .contains(&"Putting GPTK into the bottle “Games”".to_owned())
    );
    assert!(
        sink.lines
            .borrow()
            .contains(&"Bottle Games: nvngx.dll: patched".to_owned())
    );
    assert_eq!(
        sink.finished.borrow().last(),
        Some(&(games.clone(), TargetOutcome::Done))
    );
    let view = engine.bottles().unwrap();
    assert_eq!(view.len(), 1);
    assert_eq!(view[0].trusts_cuvee_ca, FileState::Patched);
    assert_eq!(
        view[0]
            .mirrored_dlls
            .iter()
            .map(|d| (d.file.after.clone(), d.copier))
            .collect::<Vec<_>>(),
        [
            (FileState::Patched, Some(Copier::Gptk)),
            (FileState::Patched, Some(Copier::Gptk))
        ]
    );
    assert_eq!(view[0].restorable, [Copier::Gptk]);

    let sink = Recorder::default();
    let restored = engine
        .restore_gptk(&[app], std::slice::from_ref(&games), &sink)
        .unwrap();
    assert_eq!(bottle_outcomes(&restored), [TargetOutcome::Done]);
    let files = states(&restored.bottles[0].files);
    // The root and both DLSS switches are taken out, the DLLs put back.
    assert_eq!(
        files[..3],
        all(FileState::Patched, FileState::Original, Outcome::Removed)[..3]
    );
    assert_eq!(
        files[3..],
        all(
            FileState::Patched,
            FileState::Original,
            Outcome::Restored {
                signature_verified: true
            }
        )[3..]
    );
    assert_eq!(
        fs::read_to_string(games.join("cxbottle.conf")).unwrap(),
        "[EnvironmentVariables]\n\"CX_GRAPHICS_BACKEND\" = \"d3dmetal\"\n"
    );
    assert!(
        sink.steps
            .borrow()
            .contains(&"Putting back what the bottle “Games” had before GPTK".to_owned())
    );
    assert_eq!(
        fs::read_to_string(games.join(USER_REG)).unwrap(),
        BOTTLE_USER_REG
    );
    for dll in MIRRORED {
        assert_eq!(
            fs::read(games.join("drive_c/windows/system32").join(dll)).unwrap(),
            placeholder(dll)
        );
    }
}

#[test]
fn a_dxmt_bottle_is_left_alone_whole() {
    let f = fixture();
    let app = f.app("CrossOver");
    let dxmt = f.bottle("DXMT", "dxmt");
    // Nothing it holds is checked for writing either.
    let system32 = dxmt.join("drive_c/windows/system32");
    fs::set_permissions(&system32, fs::Permissions::from_mode(0o555)).unwrap();
    let before = Manifest::of_tree(&dxmt, None).unwrap();
    let reason = "The bottle “DXMT” runs games with DXMT, which brings its own nvapi64 and nvngx, so GPTK leaves it alone.";
    let refused = TargetOutcome::Refused {
        reason: reason.into(),
    };
    let engine = f.engine();
    let sink = Recorder::default();
    let report = f
        .install_into(
            &engine,
            std::slice::from_ref(&app),
            std::slice::from_ref(&dxmt),
            &sink,
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(bottle_outcomes(&report), std::slice::from_ref(&refused));
    assert_eq!(
        states(&report.bottles[0].files),
        all(FileState::Original, FileState::Original, Outcome::Unchanged)
    );
    assert!(
        sink.lines
            .borrow()
            .contains(&format!("Bottle DXMT: {reason}"))
    );
    fs::set_permissions(&system32, fs::Permissions::from_mode(0o755)).unwrap();
    // It holds nothing of GPTK's, so a restore finds nothing to do.
    assert!(engine.bottle_at(&dxmt).unwrap().restorable.is_empty());
    let restored = engine
        .restore_gptk(&[], std::slice::from_ref(&dxmt), &sink)
        .unwrap();
    assert_eq!(bottle_outcomes(&restored), [TargetOutcome::Unchanged]);
    assert_eq!(Manifest::of_tree(&dxmt, None).unwrap(), before);
}

#[test]
fn gptk_s_files_go_back_in_a_bottle_that_has_moved_to_dxmt() {
    let f = fixture();
    let app = f.app("CrossOver");
    let other = f.app("CrossOver Preview");
    let games = f.bottle("Games", "d3dmetal");
    f.install_into(
        &f.engine(),
        std::slice::from_ref(&app),
        std::slice::from_ref(&games),
        &Recorder::default(),
        &CancelToken::new(),
    )
    .unwrap();
    let conf = games.join("cxbottle.conf");
    let moved = fs::read_to_string(&conf)
        .unwrap()
        .replace("\"d3dmetal\"", "\"dxmt\"");
    fs::write(&conf, moved).unwrap();
    assert_eq!(
        f.engine().bottle_at(&games).unwrap().restorable,
        [Copier::Gptk]
    );
    // It changes the bottle, so no CrossOver may run meanwhile.
    let busy = f.engine().with_process_probe(Box::new(Running(vec![
        other.join("Contents/MacOS/CrossOver"),
    ])));
    let error = busy
        .restore_gptk(&[], std::slice::from_ref(&games), &Recorder::default())
        .unwrap_err();
    assert!(
        matches!(&error, Error::Blocked { reasons } if reasons == &[Blocker::Running { app: other.clone() }]),
        "{error:?}"
    );
    let restored = f
        .engine()
        .restore_gptk(&[], std::slice::from_ref(&games), &Recorder::default())
        .unwrap();
    assert_eq!(bottle_outcomes(&restored), [TargetOutcome::Done]);
    assert_eq!(
        fs::read_to_string(&conf).unwrap(),
        "[EnvironmentVariables]\n\"CX_GRAPHICS_BACKEND\" = \"dxmt\"\n"
    );
    assert_eq!(
        fs::read_to_string(games.join(USER_REG)).unwrap(),
        BOTTLE_USER_REG
    );
    for dll in MIRRORED {
        assert_eq!(
            fs::read(games.join("drive_c/windows/system32").join(dll)).unwrap(),
            placeholder(dll)
        );
    }
    assert!(f.engine().bottle_at(&games).unwrap().restorable.is_empty());
}

#[test]
fn bottles_are_left_alone_when_no_crossover_ends_with_cuvee_s_gptk() {
    let f = fixture();
    let app = f.app("CrossOver");
    let games = f.bottle("Games", "d3dmetal");
    let before = Manifest::of_tree(&games, None).unwrap();
    let report = f
        .install_into(
            &f.engine().with_verifier(Box::new(RejectCopies)),
            &[app],
            std::slice::from_ref(&games),
            &Recorder::default(),
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(report.installs[0].source, GptkSource::CodeWeavers);
    assert_eq!(
        bottle_outcomes(&report),
        [TargetOutcome::Refused {
            reason: "Install GPTK into CrossOver first.".into()
        }]
    );
    assert_eq!(Manifest::of_tree(&games, None).unwrap(), before);
}

#[test]
fn a_job_with_nothing_named_is_an_error_before_anything_else() {
    let f = fixture();
    let games = f.bottle("Games", "d3dmetal");
    let before = f.snapshot();
    let sink = Recorder::default();
    let error = f
        .install_into(
            &f.engine_without_key(),
            &[],
            &[],
            &sink,
            &CancelToken::new(),
        )
        .unwrap_err();
    assert!(matches!(error, Error::NothingNamed), "{error:?}");
    let error = f.engine().restore_gptk(&[], &[], &sink).unwrap_err();
    assert_eq!(
        error.to_string(),
        "Nothing was named to work on. Pick a CrossOver and try again."
    );
    // Bottles alone may be restored.
    assert!(f.engine().restore_gptk(&[], &[games], &sink).is_ok());
    assert!(f.server.seen().is_empty());
    let mut after = f.snapshot();
    // Making an engine with a key store writes the chain's certificates.
    after.files.retain(|path, _| !path.contains("/Signing/"));
    assert_eq!(after, before);
}

#[test]
fn a_cancel_after_the_installs_leaves_the_bottles() {
    let f = fixture();
    let app = f.app("CrossOver");
    let games = f.bottle("Games", "d3dmetal");
    let before = Manifest::of_tree(&games, None).unwrap();
    let cancel = CancelToken::new();
    let sink = Recorder {
        cancel_after_install: Some(cancel.clone()),
        ..Recorder::default()
    };
    let report = f
        .install_into(
            &f.engine(),
            &[app],
            std::slice::from_ref(&games),
            &sink,
            &cancel,
        )
        .unwrap();
    assert_eq!(outcomes(&report), [TargetOutcome::Done]);
    assert_eq!(
        bottle_outcomes(&report),
        [TargetOutcome::Cancelled {
            reason: "Cancelled before GPTK reached it, so it was left as it was.".into()
        }]
    );
    assert_eq!(Manifest::of_tree(&games, None).unwrap(), before);
}

#[test]
fn a_bottle_that_changed_counts_when_the_job_is_cancelled_after_it() {
    // GPTK goes in again; Wine put its own nvngx.dll back, so the first
    // bottle changes; then the job is cancelled.
    let f = fixture();
    let app = f.app("CrossOver");
    let games = f.bottle("Games", "d3dmetal");
    let engine = f.engine();
    f.install_into(
        &engine,
        std::slice::from_ref(&app),
        std::slice::from_ref(&games),
        &Recorder::default(),
        &CancelToken::new(),
    )
    .unwrap();
    let nvngx = games.join("drive_c/windows/system32").join(MIRRORED[1]);
    fs::write(&nvngx, placeholder(MIRRORED[1])).unwrap();
    let others = f.bottle("Others", "d3dmetal");
    let cancel = CancelToken::new();
    let sink = Recorder {
        cancel_after: Some((games.clone(), cancel.clone())),
        ..Recorder::default()
    };
    let report = f
        .install_into(&engine, &[app], &[games, others], &sink, &cancel)
        .unwrap();
    assert_eq!(outcomes(&report), [TargetOutcome::Done]);
    assert_eq!(
        bottle_outcomes(&report),
        [
            TargetOutcome::Done,
            TargetOutcome::Cancelled {
                reason: "Cancelled before GPTK reached it, so it was left as it was.".into()
            }
        ]
    );
    assert_eq!(
        states(&report.bottles[0].files)[4],
        (
            MIRRORED[1].to_owned(),
            FileState::Reverted,
            FileState::Patched,
            Outcome::Patched
        )
    );
}

#[test]
fn any_crossover_running_stops_a_job_that_changes_bottles() {
    let f = fixture();
    let named = f.app("CrossOver");
    let other = f.app("CrossOver Preview");
    let games = f.bottle("Games", "d3dmetal");
    let wine = Running(vec![
        other.join("Contents/SharedSupport/CrossOver/bin/wineserver"),
    ]);
    let engine = f.engine().with_process_probe(Box::new(wine));
    let sink = Recorder::default();

    // Without a bottle, only the CrossOver named matters.
    assert!(
        engine
            .restore_gptk(std::slice::from_ref(&named), &[], &sink)
            .is_ok()
    );
    let before = f.snapshot();
    let error = engine
        .restore_gptk(
            std::slice::from_ref(&named),
            std::slice::from_ref(&games),
            &sink,
        )
        .unwrap_err();
    assert!(
        matches!(&error, Error::Blocked { reasons } if reasons == &[Blocker::Running { app: other.clone() }]),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "CrossOver Preview is running. Quit it, including any running bottles, and try again."
    );
    // An install leaves a DXMT bottle as it is, so nothing stops it.
    let dxmt = f.bottle("DXMT", "dxmt");
    assert!(engine.check_gptk(&[], &[dxmt], None).is_ok());
    let mut after = f.snapshot();
    after.files.retain(|path, _| !path.contains("/DXMT/"));
    assert_eq!(after, before);
}

#[test]
fn a_windows_process_of_another_crossover_or_a_bottle_stops_a_bottle_job() {
    use crate::crossover::testing::{WineRunning, winedevice};
    let f = fixture();
    let named = f.app("CrossOver");
    let other = f.app("CrossOver Preview");
    let games = f.bottle("Games", "d3dmetal");
    let sink = Recorder::default();
    let cases: Vec<(Engine, PathBuf)> = [
        (
            other.join("Contents/SharedSupport/CrossOver/lib/a.dll"),
            other.clone(),
        ),
        (games.join("drive_c/windows"), games.clone()),
    ]
    .into_iter()
    .map(|(files, app)| {
        let probe = WineRunning(Ok(vec![winedevice(9, &[&files])]));
        (f.engine().with_process_probe(Box::new(probe)), app)
    })
    .collect();
    let before = f.snapshot();
    for (engine, app) in cases {
        let error = engine
            .restore_gptk(
                std::slice::from_ref(&named),
                std::slice::from_ref(&games),
                &sink,
            )
            .unwrap_err();
        assert!(
            matches!(&error, Error::Blocked { reasons } if reasons == &[Blocker::InUse { app: app.clone(), pid: 9, name: "winedevice.exe".into() }]),
            "{error:?}"
        );
    }
    assert_eq!(f.snapshot(), before);
}

#[test]
fn a_crossover_that_cannot_be_checked_stops_a_bottle_job() {
    struct Broken;
    impl ProcessProbe for Broken {
        fn executables(&self) -> std::result::Result<Vec<PathBuf>, String> {
            Err("ps failed".into())
        }

        fn wine_processes(
            &self,
        ) -> std::result::Result<Vec<crate::crossover::WineProcess>, String> {
            Err("ps failed".into())
        }
        fn force_quit(&self, pid: u32) -> std::result::Result<(), String> {
            Err(format!("no test of this probe quits pid {pid}"))
        }
    }
    let f = fixture();
    let app = f.app("CrossOver");
    let games = f.bottle("Games", "d3dmetal");
    let engine = f.engine().with_process_probe(Box::new(Broken));
    let error = engine
        .restore_gptk(&[], std::slice::from_ref(&games), &Recorder::default())
        .unwrap_err();
    let why = || "ps failed".to_owned();
    assert!(
        matches!(&error, Error::Blocked { reasons } if reasons == &[
            Blocker::CannotCheckRunning { app: games, why: why() },
            Blocker::CannotCheckRunning { app, why: why() },
        ]),
        "{error:?}"
    );
}

#[test]
fn a_bottle_that_cannot_be_written_stops_the_job() {
    let f = fixture();
    let games = f.bottle("Games", "d3dmetal");
    let system32 = games.join("drive_c/windows/system32");
    fs::set_permissions(&system32, fs::Permissions::from_mode(0o555)).unwrap();
    let error = f
        .engine()
        .restore_gptk(&[], std::slice::from_ref(&games), &Recorder::default())
        .unwrap_err();
    fs::set_permissions(&system32, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        matches!(&error, Error::Blocked { reasons } if reasons == &[Blocker::NotWritable { path: system32.clone() }]),
        "{error:?}"
    );
}

#[test]
fn a_bottle_s_user_reg_and_keep_folder_are_checked_too() {
    let f = fixture();
    let games = f.bottle("Games", "d3dmetal");
    let user_reg = games.join(USER_REG);
    fs::set_permissions(&user_reg, fs::Permissions::from_mode(0o444)).unwrap();
    let keep_root = &f.paths.keep_root;
    fs::create_dir_all(keep_root).unwrap();
    fs::set_permissions(keep_root, fs::Permissions::from_mode(0o555)).unwrap();
    let error = f
        .engine_without_key()
        .restore_gptk(&[], std::slice::from_ref(&games), &Recorder::default())
        .unwrap_err();
    fs::set_permissions(keep_root, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        matches!(&error, Error::Blocked { reasons } if reasons.contains(&Blocker::NotWritable { path: user_reg.clone() })
            && reasons.contains(&Blocker::NotWritable { path: keep_root.clone() })),
        "{error:?}"
    );
}

#[test]
fn a_path_that_is_not_a_bottle_is_an_error_naming_it() {
    let f = fixture();
    let error = f
        .engine()
        .restore_gptk(&[], &[f.tmp.path().to_path_buf()], &Recorder::default())
        .unwrap_err();
    assert!(
        matches!(&error, Error::NotBottle { path, .. } if path == f.tmp.path()),
        "{error:?}"
    );
}

#[test]
fn restore_without_a_kept_root_still_takes_out_cuvee_s_roots() {
    let f = fixture();
    let games = f.bottle("Games", "d3dmetal");
    let engine = f.engine_without_key();
    let (trust, _) = engine.bottle_mirror(&games);
    assert_eq!(trust.set(identity().root()).outcome, Outcome::Patched);
    let view = engine.bottle_at(&games).unwrap();
    assert_eq!(view.trusts_cuvee_ca, FileState::Original, "no root is kept");
    let report = engine
        .restore_gptk(&[], std::slice::from_ref(&games), &Recorder::default())
        .unwrap();
    assert_eq!(bottle_outcomes(&report), [TargetOutcome::Done]);
    assert_eq!(
        states(&report.bottles[0].files)[0],
        (
            crate::certstore::TRUSTED_ROOT.to_owned(),
            FileState::Original,
            FileState::Original,
            Outcome::Removed
        )
    );
    assert_eq!(
        fs::read_to_string(games.join(USER_REG)).unwrap(),
        BOTTLE_USER_REG
    );
}

#[test]
fn a_bottle_without_user_reg_reads_as_missing_without_a_root() {
    let f = fixture();
    let games = f.bottle("Games", "d3dmetal");
    fs::remove_file(games.join(USER_REG)).unwrap();
    let view = f.engine_without_key().bottle_at(&games).unwrap();
    assert_eq!(view.trusts_cuvee_ca, FileState::Missing);
    assert_eq!(
        view.mirrored_dlls
            .iter()
            .map(|d| (d.file.label.as_str(), d.file.after.clone(), d.copier))
            .collect::<Vec<_>>(),
        [
            (MIRRORED[0], FileState::Original, None),
            (MIRRORED[1], FileState::Original, None)
        ]
    );
    assert!(view.restorable.is_empty());
}

#[test]
fn a_bottle_that_does_not_trust_cuvee_s_root_gets_no_dlls() {
    let f = fixture();
    let app = f.app("CrossOver");
    let games = f.bottle("Games", "d3dmetal");
    fs::remove_file(games.join(USER_REG)).unwrap();
    let before = Manifest::of_tree(&games, None).unwrap();
    let report = f
        .install_into(
            &f.engine(),
            &[app],
            std::slice::from_ref(&games),
            &Recorder::default(),
            &CancelToken::new(),
        )
        .unwrap();
    let refused = Outcome::Refused {
        reason: NOT_TRUSTED.into(),
    };
    let files = states(&report.bottles[0].files);
    // Without the DLLs, DLSS's switches stay off too.
    assert_eq!(
        files[1..3],
        all(FileState::Original, FileState::Original, Outcome::Unchanged)[1..3]
    );
    assert_eq!(
        files[3..],
        all(FileState::Original, FileState::Original, refused)[3..]
    );
    assert_eq!(
        bottle_outcomes(&report),
        [TargetOutcome::Refused {
            reason: format!(
                "{}: {NOT_TRUSTED} {}: {NOT_TRUSTED}",
                MIRRORED[0], MIRRORED[1]
            )
        }]
    );
    assert_eq!(Manifest::of_tree(&games, None).unwrap(), before);
}

#[test]
fn restore_keeps_the_root_while_a_dll_is_still_cuvee_s_copy() {
    let f = fixture();
    let app = f.app("CrossOver");
    let games = f.bottle("Games", "d3dmetal");
    let engine = f.engine();
    f.install_into(
        &engine,
        &[app],
        std::slice::from_ref(&games),
        &Recorder::default(),
        &CancelToken::new(),
    )
    .unwrap();
    // The kept nvapi64.dll cannot be read, so it cannot go back.
    let kept = f
        .paths
        .bottle(&games)
        .join(MIRROR_KEEP)
        .join("system32")
        .join(MIRRORED[0]);
    fs::set_permissions(&kept, fs::Permissions::from_mode(0o000)).unwrap();
    let report = engine
        .restore_gptk(&[], std::slice::from_ref(&games), &Recorder::default())
        .unwrap();
    fs::set_permissions(&kept, fs::Permissions::from_mode(0o644)).unwrap();
    let files = states(&report.bottles[0].files);
    assert_eq!(
        files[0],
        (
            crate::certstore::TRUSTED_ROOT.to_owned(),
            FileState::Patched,
            FileState::Patched,
            Outcome::Refused {
                reason: KEPT_FOR_DLLS.into()
            }
        )
    );
    assert!(matches!(files[3].3, Outcome::Failed { .. }), "{files:?}");
    assert!(matches!(
        report.bottles[0].outcome,
        TargetOutcome::Failed { .. }
    ));
    assert_ne!(
        fs::read_to_string(games.join(USER_REG)).unwrap(),
        BOTTLE_USER_REG
    );
    // Once the DLL can go back, so does the root.
    let report = engine
        .restore_gptk(&[], std::slice::from_ref(&games), &Recorder::default())
        .unwrap();
    assert_eq!(bottle_outcomes(&report), [TargetOutcome::Done]);
    assert_eq!(
        fs::read_to_string(games.join(USER_REG)).unwrap(),
        BOTTLE_USER_REG
    );
}

/// Apple's signature holds in the image, but not on the copy an install
/// builds, so every install of a new release stops.
struct RejectCopies;

impl Verifier for RejectCopies {
    fn verify_apple(&self, framework: &Path) -> std::result::Result<(), String> {
        if framework.to_string_lossy().contains(".cuvee-incoming") {
            Err("made-up rejection".into())
        } else {
            Ok(())
        }
    }
}

#[test]
fn a_crossover_left_with_cuvee_s_gptk_serves_the_bottles() {
    let f = fixture();
    let app = f.app("CrossOver");
    let games = f.bottle("Games", "d3dmetal");
    f.install(
        &f.engine(),
        std::slice::from_ref(&app),
        &Recorder::default(),
        &CancelToken::new(),
    )
    .unwrap();
    let mut later = release();
    later.name = format!("{GPTK_NAME_PREFIX}9.1");
    later.version = crate::gptk::GptkVersion::parse("9.1").unwrap();
    let report = f
        .engine()
        .with_verifier(Box::new(RejectCopies))
        .install_gptk(
            &crate::identity::testing::legacy_cards(std::slice::from_ref(&app)),
            Some(GptkBottles {
                source: &app,
                bottles: std::slice::from_ref(&games),
            }),
            &later,
            &mut Fixture::cookies(),
            &Recorder::default(),
            &CancelToken::new(),
        )
        .unwrap();
    assert!(
        matches!(
            report.installs[0].outcome,
            TargetOutcome::Refused { .. } | TargetOutcome::Failed { .. }
        ),
        "{:?}",
        report.installs[0].outcome
    );
    assert_eq!(
        report.installs[0].source,
        GptkSource::Cuvee {
            release: release().version.to_string()
        }
    );
    assert_eq!(bottle_outcomes(&report), [TargetOutcome::Done]);
}

#[test]
fn a_file_left_untouched_is_refused_and_carries_no_note() {
    let report = FileReport {
        label: "nvngx.dll".into(),
        path: PathBuf::from("nvngx.dll"),
        before: FileState::Patched,
        after: FileState::Patched,
        outcome: Outcome::Patched,
        note: Some("Redone from the installed file.".into()),
    };
    let left = untouched(report, "kept for the DLLs");
    assert_eq!(
        left.outcome,
        Outcome::Refused {
            reason: "kept for the DLLs".into()
        }
    );
    assert_eq!(left.note, None, "nothing was redone");
}

/// Stands in for macOS refusing a write for want of App Management.
fn refused(_: &Path) -> std::io::Result<()> {
    Err(std::io::Error::from_raw_os_error(
        rustix::io::Errno::PERM.raw_os_error(),
    ))
}

#[test]
fn a_bundle_refusing_the_write_stops_gptk_before_it_starts() {
    let f = fixture();
    let app = f.app("CrossOver");
    let bundle = || crate::gptk::tree::Manifest::of_tree(&app, None).unwrap();
    let before = bundle();
    let engine = f.engine().with_bundle_write(refused);
    let mut cookies = Fixture::cookies();
    let installed = engine.install_gptk(
        &crate::identity::testing::legacy_cards(std::slice::from_ref(&app)),
        None,
        &release(),
        &mut cookies,
        &Recorder::default(),
        &CancelToken::new(),
    );
    let restored = engine.restore_gptk(std::slice::from_ref(&app), &[], &Recorder::default());
    for result in [installed.map(|_| ()), restored.map(|_| ())] {
        assert!(
            matches!(&result, Err(Error::Blocked { reasons }) if reasons == &[Blocker::NeedsAppManagement { app: app.clone() }]),
            "{result:?}"
        );
    }
    assert_eq!(bundle(), before);
}

// MARK: Images kept for reuse

/// Where the image of `release()` is kept.
fn kept_image(f: &Fixture) -> PathBuf {
    crate::downloads::kept_dir(&f.paths)
        .join("GPTK/Sample_Kit")
        .join(IMAGE_NAME)
}

/// The images the server handed out.
fn image_downloads(f: &Fixture) -> usize {
    f.server
        .seen()
        .iter()
        .filter(|seen| seen.target.starts_with("/cdn"))
        .count()
}

/// The release at `remote_path`, otherwise `release()`.
fn release_at(remote_path: &str) -> GptkRelease {
    GptkRelease {
        remote_path: remote_path.into(),
        ..release()
    }
}

/// Writes a record for the kept `image` as it is now, so only the checks
/// after the shelf's can refuse it.
fn record_as_is(image: &Path) {
    let data = fs::read(image).unwrap();
    fs::write(
        image.with_file_name("record"),
        format!(
            "{}  {}  {IMAGE_NAME}\n",
            crate::digest::sha256_hex(&data),
            data.len()
        ),
    )
    .unwrap();
}

#[test]
fn a_second_install_reuses_the_kept_image_and_says_so() {
    let f = fixture();
    let app = f.app("CrossOver");
    let engine = f.engine();
    f.install(
        &engine,
        std::slice::from_ref(&app),
        &Recorder::default(),
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(fs::read(kept_image(&f)).unwrap(), image());

    let sink = Recorder::default();
    let report = f
        .install(&engine, &[app], &sink, &CancelToken::new())
        .unwrap();
    assert_eq!(outcomes(&report), [TargetOutcome::Done], "{:?}", sink.lines);
    assert_eq!(image_downloads(&f), 1);
    assert_eq!(
        *sink.steps.borrow(),
        [
            signing::KEYCHAIN_STEP,
            "Checking GPTK",
            "Installing GPTK into CrossOver"
        ]
    );
    assert!(sink.progress.borrow().is_empty());
    assert!(
        sink.lines
            .borrow()
            .contains(&"Reusing GPTK 9.0 kept in Downloads".to_owned()),
        "{:?}",
        sink.lines
    );
    assert!(kept_image(&f).exists());
    f.nothing_attached_or_downloaded();
}

#[test]
fn a_release_is_kept_once_an_install_keeps_its_image() {
    let f = fixture();
    let app = f.app("CrossOver");
    let engine = f.engine();
    assert!(!engine.is_gptk_kept(&release()));
    f.install(&engine, &[app], &Recorder::default(), &CancelToken::new())
        .unwrap();
    assert!(engine.is_gptk_kept(&release()));
    // Another release's image is not this one's.
    assert!(!engine.is_gptk_kept(&release_at("/Developer_Tools/Other_Kit/Other_Kit.dmg")));
    // A name the shelf would take for an unfinished keep is never kept.
    assert!(!engine.is_gptk_kept(&release_at("/Developer_Tools/x/.hidden.dmg")));
    // Asking leaves the kept image as it was.
    assert!(kept_image(&f).exists());
}

/// Ejects every image mounted under its folder, as macOS or another app
/// may while one is checked, and then fails as `codesign` does on files gone.
struct EjectsImages(PathBuf);

impl Verifier for EjectsImages {
    fn verify_apple(&self, _framework: &Path) -> std::result::Result<(), String> {
        for mount in dmg::testing::mounts_under(&self.0) {
            dmg::detach(&mount).unwrap();
        }
        Err("made-up: no such file".into())
    }
}

#[test]
fn an_image_ejected_while_it_is_checked_stops_the_job_saying_so() {
    let f = fixture();
    let app = f.app("CrossOver");
    let engine = f
        .engine()
        .with_verifier(Box::new(EjectsImages(f.paths.mounts())));
    let error = f
        .install(&engine, &[app], &Recorder::default(), &CancelToken::new())
        .unwrap_err();
    assert!(
        matches!(error, Error::Payload(PayloadError::Ejected)),
        "{error:?}"
    );
    assert_eq!(
        dmg::testing::mounts_under(&f.paths.mounts()),
        Vec::<PathBuf>::new()
    );
}

#[test]
fn a_kept_image_ejected_while_it_is_checked_stops_the_job_and_stays_kept() {
    let f = fixture();
    let app = f.app("CrossOver");
    f.install(
        &f.engine(),
        std::slice::from_ref(&app),
        &Recorder::default(),
        &CancelToken::new(),
    )
    .unwrap();
    let engine = f
        .engine()
        .with_verifier(Box::new(EjectsImages(f.paths.mounts())));
    let sink = Recorder::default();
    let error = f
        .install(&engine, &[app], &sink, &CancelToken::new())
        .unwrap_err();
    assert!(
        matches!(error, Error::Payload(PayloadError::Ejected)),
        "{error:?}"
    );
    assert_eq!(fs::read(kept_image(&f)).unwrap(), image());
    assert_eq!(image_downloads(&f), 1, "{:?}", sink.lines);
}

#[test]
fn a_kept_image_changed_since_is_refused_and_downloaded_again() {
    let f = fixture();
    let app = f.app("CrossOver");
    let engine = f.engine();
    f.install(
        &engine,
        std::slice::from_ref(&app),
        &Recorder::default(),
        &CancelToken::new(),
    )
    .unwrap();
    let mut changed = image();
    let middle = changed.len() / 2;
    changed[middle] ^= 0xff;
    fs::write(kept_image(&f), &changed).unwrap();

    let sink = Recorder::default();
    let report = f
        .install(&engine, &[app], &sink, &CancelToken::new())
        .unwrap();
    assert_eq!(outcomes(&report), [TargetOutcome::Done], "{:?}", sink.lines);
    assert_eq!(image_downloads(&f), 2);
    assert_eq!(
        sink.steps.borrow()[..2],
        [signing::KEYCHAIN_STEP, "Downloading GPTK"]
    );
    assert!(
        sink.lines.borrow().contains(
            &"GPTK 9.0 kept in Downloads was not reused: GPTK.dmg's checksum is not the one expected. It is downloaded again."
                .to_owned()
        ),
        "{:?}",
        sink.lines
    );
    assert_eq!(fs::read(kept_image(&f)).unwrap(), image());
}

#[test]
fn a_kept_image_that_is_not_a_disk_image_or_fails_hdiutil_is_downloaded_again() {
    let mut damaged = image();
    let middle = damaged.len() / 2;
    damaged[middle] ^= 0xff;
    // Not a disk image at all; then one whose trailer holds but whose
    // checksums hdiutil refuses.
    for (kept, why) in [
        (b"not a disk image".to_vec(), "GPTK.dmg is not a disk image"),
        (damaged, ""),
    ] {
        let f = fixture();
        let app = f.app("CrossOver");
        let engine = f.engine();
        f.install(
            &engine,
            std::slice::from_ref(&app),
            &Recorder::default(),
            &CancelToken::new(),
        )
        .unwrap();
        fs::write(kept_image(&f), &kept).unwrap();
        record_as_is(&kept_image(&f));

        let sink = Recorder::default();
        let report = f
            .install(&engine, &[app], &sink, &CancelToken::new())
            .unwrap();
        assert_eq!(outcomes(&report), [TargetOutcome::Done], "{:?}", sink.lines);
        assert_eq!(image_downloads(&f), 2);
        let lines = sink.lines.borrow();
        let refused = lines
            .iter()
            .find(|line| line.starts_with("GPTK 9.0 kept in Downloads was not reused: "))
            .unwrap_or_else(|| panic!("{lines:?}"));
        assert!(refused.ends_with(". It is downloaded again."), "{refused}");
        assert!(refused.contains(why), "{refused}");
        assert_eq!(fs::read(kept_image(&f)).unwrap(), image());
        f.nothing_attached_or_downloaded();
    }
}

#[test]
fn a_refused_kept_image_that_cannot_be_removed_says_so() {
    let f = fixture();
    let app = f.app("CrossOver");
    let engine = f.engine();
    f.install(
        &engine,
        std::slice::from_ref(&app),
        &Recorder::default(),
        &CancelToken::new(),
    )
    .unwrap();
    fs::write(kept_image(&f), b"not a disk image").unwrap();
    record_as_is(&kept_image(&f));
    let _locked = Immutable::set(&kept_image(&f));

    let sink = Recorder::default();
    let report = f
        .install(&engine, &[app], &sink, &CancelToken::new())
        .unwrap();
    // The fresh image cannot take the stuck entry's place either, which
    // the log says too; the install itself goes ahead.
    assert_eq!(outcomes(&report), [TargetOutcome::Done], "{:?}", sink.lines);
    assert_eq!(image_downloads(&f), 2);
    let lines = sink.lines.borrow();
    let refused = lines
        .iter()
        .find(|line| line.starts_with("GPTK 9.0 kept in Downloads was not reused: "))
        .unwrap_or_else(|| panic!("{lines:?}"));
    assert!(
        refused.contains("GPTK.dmg is not a disk image, and it could not be removed: "),
        "{refused}"
    );
    assert!(refused.ends_with(". It is downloaded again."), "{refused}");
}

#[test]
fn an_image_that_is_not_a_disk_image_is_not_kept() {
    let server = apple(b"not a disk image".to_vec());
    let mut f = fixture();
    f.server = server;
    let app = f.app("CrossOver");
    let error = f
        .install(
            &f.engine(),
            &[app],
            &Recorder::default(),
            &CancelToken::new(),
        )
        .unwrap_err();
    assert!(matches!(error, Error::Apple(_)), "{error:?}");
    assert!(!crate::downloads::kept_dir(&f.paths).exists());
    f.nothing_attached_or_downloaded();
}

#[test]
fn only_the_last_two_images_are_kept() {
    let f = fixture();
    let app = f.app("CrossOver");
    let engine = f.engine();
    for name in ["First", "Second", "Third"] {
        engine
            .install_gptk(
                &crate::identity::testing::legacy_cards(std::slice::from_ref(&app)),
                None,
                &release_at(&format!("/Developer_Tools/{name}/{name}.dmg")),
                &mut Fixture::cookies(),
                &Recorder::default(),
                &CancelToken::new(),
            )
            .unwrap();
    }
    let mut kept: Vec<String> = fs::read_dir(crate::downloads::kept_dir(&f.paths).join("GPTK"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    kept.sort();
    assert_eq!(kept, ["Second", "Third"]);
}

#[test]
fn an_old_image_that_cannot_be_removed_past_the_last_two_says_so() {
    let f = fixture();
    let app = f.app("CrossOver");
    let engine = f.engine();
    let install = |name: &str, sink: &Recorder| {
        engine
            .install_gptk(
                &crate::identity::testing::legacy_cards(std::slice::from_ref(&app)),
                None,
                &release_at(&format!("/Developer_Tools/{name}/{name}.dmg")),
                &mut Fixture::cookies(),
                sink,
                &CancelToken::new(),
            )
            .unwrap()
    };
    install("First", &Recorder::default());
    install("Second", &Recorder::default());
    let first = crate::downloads::kept_dir(&f.paths).join("GPTK/First");
    let _locked = Immutable::set(&first.join(IMAGE_NAME));

    let sink = Recorder::default();
    let report = install("Third", &sink);
    assert_eq!(outcomes(&report), [TargetOutcome::Done], "{:?}", sink.lines);
    assert!(first.exists());
    let lines = sink.lines.borrow();
    let left = lines
        .iter()
        .find(|line| line.starts_with("GPTK First kept in Downloads "))
        .unwrap_or_else(|| panic!("{lines:?}"));
    assert!(
        left.contains("is past the last 2 kept, and it could not be removed: "),
        "{left}"
    );
}

#[test]
fn an_image_is_kept_by_its_file_s_name_unless_that_is_hidden() {
    assert_eq!(kept_name(&release()).as_deref(), Some("Sample_Kit"));
    assert_eq!(kept_name(&release_at("/Developer_Tools/Kit/.dmg")), None);
}

#[test]
fn a_bottle_named_alone_takes_gptk_from_a_crossover_that_holds_cuvee_s() {
    let f = fixture();
    let app = f.app("CrossOver");
    let games = f.bottle("Games", "d3dmetal");
    f.install(
        &f.engine(),
        std::slice::from_ref(&app),
        &Recorder::default(),
        &CancelToken::new(),
    )
    .unwrap();
    let crossover = Manifest::of_tree(&app, None).unwrap();
    let asked = f.server.seen().len();
    let sink = Recorder::default();
    // No key store: bottles alone sign nothing.
    let report = f
        .install_into(
            &f.engine_without_key(),
            &[],
            std::slice::from_ref(&games),
            &sink,
            &CancelToken::new(),
        )
        .unwrap();
    assert!(report.installs.is_empty());
    assert_eq!(bottle_outcomes(&report), [TargetOutcome::Done]);
    let after: Vec<FileState> = report.bottles[0]
        .files
        .iter()
        .map(|f| f.after.clone())
        .collect();
    assert_eq!(after, vec![FileState::Patched; 5]);
    assert_eq!(Manifest::of_tree(&app, None).unwrap(), crossover);
    assert_eq!(f.server.seen().len(), asked, "Apple was asked again");
    f.nothing_attached_or_downloaded();
    assert_eq!(
        *sink.steps.borrow(),
        ["Putting GPTK into the bottle “Games”"]
    );
}

#[test]
fn a_bottle_named_alone_is_left_alone_when_no_crossover_holds_cuvee_s_gptk() {
    let f = fixture();
    f.app("CrossOver");
    let games = f.bottle("Games", "d3dmetal");
    let before = Manifest::of_tree(&games, None).unwrap();
    let report = f
        .install_into(
            &f.engine_without_key(),
            &[],
            std::slice::from_ref(&games),
            &Recorder::default(),
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(
        bottle_outcomes(&report),
        [TargetOutcome::Refused {
            reason: "Install GPTK into CrossOver first.".into()
        }]
    );
    assert_eq!(Manifest::of_tree(&games, None).unwrap(), before);
    assert!(f.server.seen().is_empty());
}

/// Two made-up CrossOvers running the same bottle, as CrossOver and
/// CrossOver Preview do: each listed first in turn.
fn two_crossovers(f: &Fixture) -> [PathBuf; 2] {
    [f.app("CrossOver"), f.app("CrossOver Preview")]
}

#[test]
fn a_bottle_named_alone_takes_gptk_only_from_the_crossover_named_in_either_order() {
    for named in 0..2 {
        let f = fixture();
        let apps = two_crossovers(&f);
        let (source, other) = (&apps[named], &apps[1 - named]);
        let games = f.bottle("Games", "d3dmetal");
        let before = Manifest::of_tree(&games, None).unwrap();
        // Only the other CrossOver holds Cuvee's GPTK: the bottle waits on
        // the one named and is not served by the other.
        f.install(
            &f.engine(),
            std::slice::from_ref(other),
            &Recorder::default(),
            &CancelToken::new(),
        )
        .unwrap();
        let report = f
            .install_from(
                &f.engine_without_key(),
                &[],
                std::slice::from_ref(&games),
                source,
                &Recorder::default(),
                &CancelToken::new(),
            )
            .unwrap();
        let name = crossover::inspect(source).unwrap().name;
        assert_eq!(
            bottle_outcomes(&report),
            [TargetOutcome::Refused {
                reason: format!("Install GPTK into {name} first.")
            }]
        );
        assert_eq!(Manifest::of_tree(&games, None).unwrap(), before);
        // Once the one named holds it, the bottle takes it from there.
        f.install(
            &f.engine(),
            std::slice::from_ref(source),
            &Recorder::default(),
            &CancelToken::new(),
        )
        .unwrap();
        let report = f
            .install_from(
                &f.engine_without_key(),
                &[],
                std::slice::from_ref(&games),
                source,
                &Recorder::default(),
                &CancelToken::new(),
            )
            .unwrap();
        assert_eq!(bottle_outcomes(&report), [TargetOutcome::Done]);
    }
}

#[test]
fn a_bottle_takes_gptk_from_the_crossover_named_even_when_another_is_installed_into() {
    for named in 0..2 {
        let f = fixture();
        let apps = two_crossovers(&f);
        let (source, installed) = (&apps[named], &apps[1 - named]);
        let games = f.bottle("Games", "d3dmetal");
        let report = f
            .install_from(
                &f.engine(),
                std::slice::from_ref(installed),
                std::slice::from_ref(&games),
                source,
                &Recorder::default(),
                &CancelToken::new(),
            )
            .unwrap();
        assert_eq!(report.installs[0].outcome, TargetOutcome::Done);
        let name = crossover::inspect(source).unwrap().name;
        assert_eq!(
            bottle_outcomes(&report),
            [TargetOutcome::Refused {
                reason: format!("Install GPTK into {name} first.")
            }]
        );
    }
}

#[test]
fn a_bottle_s_source_must_be_a_crossover() {
    let f = fixture();
    // A CrossOver with Cuvee's GPTK is there, but it is not the one named.
    let app = f.app("CrossOver");
    f.install(
        &f.engine(),
        std::slice::from_ref(&app),
        &Recorder::default(),
        &CancelToken::new(),
    )
    .unwrap();
    let games = f.bottle("Games", "d3dmetal");
    let others = f.bottle("Others", "d3dmetal");
    let before = f.snapshot();
    for source in [others, f.tmp.path().join("Applications/Missing.app")] {
        let error = f
            .install_from(
                &f.engine_without_key(),
                &[],
                std::slice::from_ref(&games),
                &source,
                &Recorder::default(),
                &CancelToken::new(),
            )
            .unwrap_err();
        assert!(matches!(error, Error::NotRunner { .. }), "{error:?}");
    }
    assert_eq!(f.snapshot(), before);
}

#[test]
fn a_job_naming_an_empty_list_of_bottles_names_nothing() {
    let f = fixture();
    let app = f.app("CrossOver");
    let error = f
        .engine_without_key()
        .install_gptk(
            &[],
            Some(GptkBottles {
                source: &app,
                bottles: &[],
            }),
            &release(),
            &mut Fixture::cookies(),
            &Recorder::default(),
            &CancelToken::new(),
        )
        .unwrap_err();
    assert!(matches!(error, Error::NothingNamed), "{error:?}");
    let report = f
        .install_from(
            &f.engine(),
            std::slice::from_ref(&app),
            &[],
            &app,
            &Recorder::default(),
            &CancelToken::new(),
        )
        .unwrap();
    assert!(report.bottles.is_empty());
}

#[test]
fn a_bottle_named_alone_takes_gptk_after_its_crossover_s_identity_changed_in_the_same_apply() {
    let f = fixture();
    let app = f.app("CrossOver");
    let games = f.bottle("Games", "d3dmetal");
    f.install(
        &f.engine(),
        std::slice::from_ref(&app),
        &Recorder::default(),
        &CancelToken::new(),
    )
    .unwrap();
    // The window's Apply with the CrossOver's GPU identity and the
    // bottle's GPTK ticked: the identity job first, which patches the
    // D3DMetal of Cuvee's GPTK and signs its framework again, then the
    // bottle's GPTK alone. These test bundles' D3DMetal has no sites to
    // patch, so the test writes the two files that job writes.
    let install = crossover::inspect(&app).unwrap();
    let current = install::current_dir(&install).unwrap();
    for file in install::IDENTITY_FILES {
        let path = current.join(file);
        let mut bytes = fs::read(&path).unwrap();
        bytes.extend_from_slice(b"another card");
        fs::write(&path, bytes).unwrap();
    }
    let report = f
        .install_into(
            &f.engine_without_key(),
            &[],
            std::slice::from_ref(&games),
            &Recorder::default(),
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(bottle_outcomes(&report), [TargetOutcome::Done]);
}

/// The bottle's cxbottle.conf as the fixture writes it, with `lines` after
/// the section header.
fn conf_with(backend: &str, lines: &str) -> String {
    format!("[EnvironmentVariables]\n{lines}\"CX_GRAPHICS_BACKEND\" = \"{backend}\"\n")
}

#[test]
fn below_macos_26_or_on_an_unknown_one_dlss_stays_off_saying_why() {
    for (major, why) in [
        (Some(METALFX_MACOS - 1), DLSS_NEEDS_MACOS),
        (None, DLSS_MACOS_UNKNOWN),
    ] {
        let f = fixture();
        let app = f.app("CrossOver");
        let games = f.bottle("Games", "d3dmetal");
        let engine = f.engine().with_macos_major(major);
        let report = f
            .install_into(
                &engine,
                &[app],
                std::slice::from_ref(&games),
                &Recorder::default(),
                &CancelToken::new(),
            )
            .unwrap();
        assert_eq!(bottle_outcomes(&report), [TargetOutcome::Done]);
        let files = &report.bottles[0].files;
        for switch in &files[1..3] {
            assert_eq!(
                (switch.after.clone(), switch.outcome.clone()),
                (FileState::Original, Outcome::Unchanged),
                "{major:?}"
            );
            assert_eq!(switch.note.as_deref(), Some(why));
        }
        assert_eq!(
            fs::read_to_string(games.join("cxbottle.conf")).unwrap(),
            conf_with("d3dmetal", "")
        );
    }
    assert!(DLSS_NEEDS_MACOS.contains(&METALFX_MACOS.to_string()));
}

#[test]
fn the_bottle_s_own_dlss_setting_stays_through_install_and_restore() {
    let f = fixture();
    let app = f.app("CrossOver");
    let games = f.bottle("Games", "d3dmetal");
    let own = conf_with("d3dmetal", "\"D3DM_ENABLE_METALFX\" = \"0\"\n");
    fs::write(games.join("cxbottle.conf"), &own).unwrap();
    let engine = f.engine();
    let report = f
        .install_into(
            &engine,
            std::slice::from_ref(&app),
            std::slice::from_ref(&games),
            &Recorder::default(),
            &CancelToken::new(),
        )
        .unwrap();
    let metalfx = &report.bottles[0].files[1];
    assert_eq!(metalfx.label, METALFX.key);
    assert_eq!(metalfx.outcome, Outcome::Unchanged);
    assert_eq!(metalfx.note.as_deref(), Some(METALFX.turned_off));
    // The NVIDIA extension, which the bottle does not set, stays unset too:
    // CrossOver would sync METALFX back on to match it.
    let nvext = &report.bottles[0].files[2];
    assert_eq!(
        (nvext.after.clone(), nvext.outcome.clone()),
        (FileState::Original, Outcome::Unchanged)
    );
    assert_eq!(
        nvext.note.as_deref(),
        Some(
            "Left alone, since this bottle turns D3DM_ENABLE_METALFX off and CrossOver keeps the pair alike"
        )
    );
    assert_eq!(
        fs::read_to_string(games.join("cxbottle.conf")).unwrap(),
        own
    );
    engine
        .restore_gptk(&[app], std::slice::from_ref(&games), &Recorder::default())
        .unwrap();
    assert_eq!(
        fs::read_to_string(games.join("cxbottle.conf")).unwrap(),
        own
    );
}

#[test]
fn the_nvidia_extension_the_dxmt_step_added_stays_after_gptk_s_restore() {
    let f = fixture();
    let app = f.app("CrossOver");
    let games = f.bottle("Games", "d3dmetal");
    let engine = f.engine();
    // As the DXMT step leaves it: the switch on, noted as its own.
    let on = conf_with("d3dmetal", "\"DXMT_ENABLE_NVEXT\" = \"1\"\n");
    fs::write(games.join("cxbottle.conf"), &on).unwrap();
    let record = f.paths.bottle(&games).join(NVEXT_RECORD);
    fs::create_dir_all(record.parent().unwrap()).unwrap();
    fs::write(&record, "dxmt\n").unwrap();
    let report = f
        .install_into(
            &engine,
            std::slice::from_ref(&app),
            std::slice::from_ref(&games),
            &Recorder::default(),
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(report.bottles[0].files[2].outcome, Outcome::Unchanged);
    assert_eq!(fs::read_to_string(&record).unwrap(), "dxmt\ngptk\n");
    let restored = engine
        .restore_gptk(&[app], std::slice::from_ref(&games), &Recorder::default())
        .unwrap();
    let nvext = &restored.bottles[0].files[2];
    assert_eq!(
        (nvext.after.clone(), nvext.outcome.clone()),
        (FileState::Patched, Outcome::Unchanged)
    );
    assert_eq!(
        nvext.note.as_deref(),
        Some("Kept, since Cuvee's DXMT step still needs it")
    );
    assert_eq!(fs::read_to_string(&record).unwrap(), "dxmt\n");
    // METALFX, the GPTK step's alone, is gone again.
    assert_eq!(fs::read_to_string(games.join("cxbottle.conf")).unwrap(), on);
}

// MARK: Checking a GPTK install without running it

/// Everything below `root` as it lies on disk: each entry's path, mode,
/// size, time of last change and, for a file, its bytes. A file made and
/// removed again changes its folder's time, so this sees that too.
fn tree_state(root: &Path) -> Vec<(PathBuf, u32, u64, std::time::SystemTime, Vec<u8>)> {
    let meta = std::fs::symlink_metadata(root).unwrap();
    let bytes = if meta.is_file() {
        std::fs::read(root).unwrap()
    } else {
        Vec::new()
    };
    let mut state = vec![(
        root.to_path_buf(),
        meta.permissions().mode(),
        meta.len(),
        meta.modified().unwrap(),
        bytes,
    )];
    if meta.is_dir() {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(root)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        entries.sort();
        for entry in entries {
            state.extend(tree_state(&entry));
        }
    }
    state
}

/// Stands in for a write App Management would be asked about, which a
/// check must never try.
fn never_tried(path: &Path) -> std::io::Result<()> {
    panic!("a write was tried at {}", path.display())
}

/// The check of installing GPTK into `apps` and `bottles` on `volume`,
/// seen to write nothing, and what a run's own checks give for the same
/// disk, each as the bottles' reasons or the refusal.
fn checked_and_prepared(
    f: &Fixture,
    engine: &Engine,
    apps: &[PathBuf],
    bottles: &[PathBuf],
    volume: impl Fn(&Path) -> Option<(u64, u64)> + Copy,
) -> (String, String) {
    let before = tree_state(f.tmp.path());
    let checked = engine.check_gptk_with(apps, bottles, None, volume);
    assert_eq!(tree_state(f.tmp.path()), before, "the check wrote");
    let prepared = engine
        .prepare_gptk_with(apps, bottles, Purpose::installing(apps), volume)
        .map(|(_, bottles)| {
            bottles
                .iter()
                .map(|bottle| left_alone(bottle, false))
                .collect::<Vec<_>>()
        });
    (format!("{checked:?}"), format!("{prepared:?}"))
}

#[test]
fn a_check_writes_nothing_and_names_the_bottles_a_run_leaves_alone() {
    let f = fixture();
    let app = f.app("CrossOver");
    let games = f.bottle("Games", "d3dmetal");
    let dxmt = f.bottle("DXMT", "dxmt");
    let bottles = [games, dxmt];
    let engine = f.engine().with_bundle_write(never_tried);
    let before = tree_state(f.tmp.path());
    let checked = engine
        .check_gptk(std::slice::from_ref(&app), &bottles, None)
        .unwrap();
    assert_eq!(tree_state(f.tmp.path()), before);
    let report = f
        .install_into(
            &f.engine(),
            std::slice::from_ref(&app),
            &bottles,
            &Recorder::default(),
            &CancelToken::new(),
        )
        .unwrap();
    let ran: Vec<Option<String>> = bottle_outcomes(&report)
        .iter()
        .map(|outcome| outcome.reason().map(str::to_owned))
        .collect();
    assert_eq!(checked, ran);
    assert!(checked[1].is_some(), "{checked:?}");
}

#[test]
fn a_check_refuses_a_running_crossover_as_a_run_does() {
    let f = fixture();
    let app = f.app("CrossOver");
    let engine = f.engine().with_process_probe(Box::new(Running(vec![
        app.join("Contents/MacOS/CrossOver"),
    ])));
    let (checked, prepared) =
        checked_and_prepared(&f, &engine, std::slice::from_ref(&app), &[], free_space);
    assert_eq!(checked, prepared);
    assert!(checked.contains("Running"), "{checked}");
}

#[test]
fn a_check_refuses_a_bottle_that_cannot_be_written_as_a_run_does() {
    let f = fixture();
    let app = f.app("CrossOver");
    let games = f.bottle("Games", "d3dmetal");
    let system32 = games.join("drive_c/windows/system32");
    fs::set_permissions(&system32, fs::Permissions::from_mode(0o555)).unwrap();
    let (checked, prepared) = checked_and_prepared(
        &f,
        &f.engine(),
        std::slice::from_ref(&app),
        std::slice::from_ref(&games),
        free_space,
    );
    fs::set_permissions(&system32, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(checked, prepared);
    assert!(checked.contains("NotWritable"), "{checked}");
}

#[test]
fn a_check_refuses_a_volume_without_room_as_a_run_does() {
    let f = fixture();
    let app = f.app("CrossOver");
    let full = |_: &Path| Some((1, 0));
    let (checked, prepared) =
        checked_and_prepared(&f, &f.engine(), std::slice::from_ref(&app), &[], full);
    assert_eq!(checked, prepared);
    assert!(checked.contains("NotEnoughSpace"), "{checked}");
}

#[test]
fn a_check_leaves_app_management_to_the_run_that_writes() {
    let f = fixture();
    let app = f.app("CrossOver");
    let engine = f.engine().with_bundle_write(refused);
    let (checked, prepared) =
        checked_and_prepared(&f, &engine, std::slice::from_ref(&app), &[], free_space);
    assert_eq!(checked, "Ok([])");
    assert!(prepared.contains("NeedsAppManagement"), "{prepared}");
}

#[test]
fn a_check_with_nothing_named_is_refused_as_a_run_is() {
    let f = fixture();
    let error = f.engine().check_gptk(&[], &[], None).unwrap_err();
    assert!(matches!(error, Error::NothingNamed), "{error:?}");
}

impl Fixture {
    /// A made-up Arm bottle named `name` on `backend`.
    fn arm_bottle(&self, name: &str, backend: &str) -> PathBuf {
        let arm = self.bottle(name, backend);
        let conf = arm.join("cxbottle.conf");
        let text = fs::read_to_string(&conf).unwrap();
        fs::write(&conf, format!("[Bottle]\n\"WineArch\" = \"arm64\"\n{text}")).unwrap();
        arm
    }
}

/// Why a CrossOver whose Arm Wine does not load D3DMetal leaves the Arm
/// bottle "Arm" alone.
const NOT_IN_ARM: &str = "The bottle “Arm” is an Arm bottle, and D3DMetal does not run in Arm bottles, so GPTK leaves it alone.";

#[test]
fn an_arm_bottle_is_left_alone_whole_whatever_its_backend() {
    let f = fixture();
    let app = f.app("CrossOver");
    let arm = f.arm_bottle("Arm", "d3dmetal");
    let before = Manifest::of_tree(&arm, None).unwrap();
    let reason = NOT_IN_ARM;
    let engine = f.engine();
    let sink = Recorder::default();
    let report = f
        .install_into(
            &engine,
            std::slice::from_ref(&app),
            std::slice::from_ref(&arm),
            &sink,
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(
        bottle_outcomes(&report),
        [TargetOutcome::Refused {
            reason: reason.into()
        }]
    );
    assert_eq!(Manifest::of_tree(&arm, None).unwrap(), before);
}

/// CrossOver's own CrossArchitecture beside `app`'s GPTK, as CrossOver 27
/// ships it.
fn with_cross_architecture(app: &Path) -> PathBuf {
    let install = crossover::inspect(app).unwrap();
    let cross = install::cross_dir(&install::current_dir(&install).unwrap());
    install::testing::write_cross(&cross, Some(crate::signing::testing::foreign_identity()), 1);
    cross
}

#[test]
fn a_crossarchitecture_folder_that_cannot_be_written_stops_the_job() {
    let f = fixture();
    let app = f.app("CrossOver");
    let cross = with_cross_architecture(&app);
    fs::set_permissions(&cross, fs::Permissions::from_mode(0o555)).unwrap();
    let error = f
        .engine()
        .restore_gptk(std::slice::from_ref(&app), &[], &Recorder::default())
        .unwrap_err();
    fs::set_permissions(&cross, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        matches!(&error, Error::Blocked { reasons } if reasons == &[Blocker::NotWritable { path: cross.clone() }]),
        "{error:?}"
    );
}

#[test]
fn the_runner_view_reads_crossarchitecture_beside_the_current_gptk_only() {
    let f = fixture();
    let app = f.app("CrossOver");
    let engine = f.engine();
    let view = engine.inspect_runner(&app).unwrap();
    assert!(view.gptk.iter().all(|g| g.cross_architecture.is_none()));
    let cross = with_cross_architecture(&app);
    let view = engine.inspect_runner(&app).unwrap();
    let found: Vec<_> = view
        .gptk
        .iter()
        .map(|g| (g.kind, g.cross_architecture.clone()))
        .collect();
    assert_eq!(
        found,
        [
            (
                GptkKind::Current,
                Some(crate::runner::CrossArchitectureView {
                    dir: cross,
                    source: GptkSource::CodeWeavers,
                    original_kept: false,
                })
            ),
            (GptkKind::Fallback, None),
        ]
    );
}

/// What the Arm bottle at `arm` gets from installing into `app`, which
/// it takes GPTK from, and what a check said before.
fn arm_run(f: &Fixture, app: &Path, arm: &Path) -> (Vec<Option<String>>, Vec<TargetOutcome>) {
    let engine = f.engine();
    let checked = engine
        .check_gptk(&[app.to_path_buf()], &[arm.to_path_buf()], Some(app))
        .unwrap();
    let report = f
        .install_into(
            &engine,
            &[app.to_path_buf()],
            &[arm.to_path_buf()],
            &Recorder::default(),
            &CancelToken::new(),
        )
        .unwrap();
    (checked, bottle_outcomes(&report))
}

#[test]
fn an_arm_bottle_of_a_crossover_whose_arm_wine_does_not_load_d3dmetal_is_left_alone() {
    let f = fixture_with(crate::testing::gptk_arm_image());
    let app = f.app("CrossOver");
    crate::testing::arm_wine(&app, false);
    let arm = f.arm_bottle("Arm", "d3dmetal");
    let before = Manifest::of_tree(&arm, None).unwrap();
    let refused = TargetOutcome::Refused {
        reason: NOT_IN_ARM.into(),
    };
    assert_eq!(
        arm_run(&f, &app, &arm),
        (vec![Some(NOT_IN_ARM.to_owned())], vec![refused])
    );
    assert_eq!(Manifest::of_tree(&arm, None).unwrap(), before);
}

#[test]
fn an_arm_bottle_takes_gptk_s_arm_dlls_from_a_crossover_that_loads_d3dmetal_there() {
    let f = fixture_with(crate::testing::gptk_arm_image());
    let app = f.app("CrossOver");
    crate::testing::arm_wine(&app, true);
    let arm = f.arm_bottle("Arm", "d3dmetal");
    assert_eq!(
        arm_run(&f, &app, &arm),
        (vec![None], vec![TargetOutcome::Done])
    );
    let gptk = install::current_dir(&crossover::inspect(&app).unwrap()).unwrap();
    for dll in MIRRORED {
        let copied = fs::read(mirror::in_bottle(&arm, dll)).unwrap();
        assert_eq!(
            copied,
            fs::read(mirror::source(&gptk, dll, Arch::Arm)).unwrap(),
            "{dll}"
        );
        assert_ne!(
            copied,
            fs::read(mirror::source(&gptk, dll, Arch::Intel)).unwrap(),
            "{dll}"
        );
    }
    let restored = f
        .engine()
        .restore_gptk(&[], std::slice::from_ref(&arm), &Recorder::default())
        .unwrap();
    assert_eq!(bottle_outcomes(&restored), [TargetOutcome::Done]);
    for dll in MIRRORED {
        assert_eq!(
            fs::read(mirror::in_bottle(&arm, dll)).unwrap(),
            placeholder(dll)
        );
    }
}

#[test]
fn an_intel_and_an_arm_bottle_in_one_job_each_take_their_own_processor_s_dlls() {
    let f = fixture_with(crate::testing::gptk_arm_image());
    let app = f.app("CrossOver");
    crate::testing::arm_wine(&app, true);
    let intel = f.bottle("Intel", "d3dmetal");
    let arm = f.arm_bottle("Arm", "d3dmetal");
    let bottles = [intel.clone(), arm.clone()];
    let before = bottles
        .each_ref()
        .map(|b| Manifest::of_tree(b, None).unwrap());
    let engine = f.engine();
    let report = f
        .install_into(
            &engine,
            std::slice::from_ref(&app),
            &bottles,
            &Recorder::default(),
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(
        bottle_outcomes(&report),
        [TargetOutcome::Done, TargetOutcome::Done]
    );
    let gptk = install::current_dir(&crossover::inspect(&app).unwrap()).unwrap();
    for (bottle, own, other) in [
        (&intel, Arch::Intel, Arch::Arm),
        (&arm, Arch::Arm, Arch::Intel),
    ] {
        for dll in MIRRORED {
            let copied = fs::read(mirror::in_bottle(bottle, dll)).unwrap();
            let name = bottle.display();
            assert_eq!(
                copied,
                fs::read(mirror::source(&gptk, dll, own)).unwrap(),
                "{name}: {dll}"
            );
            assert_ne!(
                copied,
                fs::read(mirror::source(&gptk, dll, other)).unwrap(),
                "{name}: {dll}"
            );
        }
    }
    let restored = engine
        .restore_gptk(&[], &bottles, &Recorder::default())
        .unwrap();
    assert_eq!(
        bottle_outcomes(&restored),
        [TargetOutcome::Done, TargetOutcome::Done]
    );
    let after = bottles
        .each_ref()
        .map(|b| Manifest::of_tree(b, None).unwrap());
    assert_eq!(after, before);
}

#[test]
fn an_arm_bottle_is_left_alone_when_cuvee_s_gptk_has_no_arm_files() {
    let f = fixture();
    let app = f.app("CrossOver");
    crate::testing::arm_wine(&app, true);
    let arm = f.arm_bottle("Arm", "d3dmetal");
    let before = Manifest::of_tree(&arm, None).unwrap();
    let (checked, outcomes) = arm_run(&f, &app, &arm);
    assert_eq!(checked, [None]);
    assert_eq!(
        outcomes,
        [TargetOutcome::Refused {
            reason: words::no_arm_files("Arm", "CrossOver")
        }]
    );
    assert_eq!(Manifest::of_tree(&arm, None).unwrap(), before);
}

#[test]
fn the_runner_view_reads_whether_arm_bottles_may_run_d3dmetal_from_disk() {
    let f = fixture_with(crate::testing::gptk_arm_image());
    let app = f.app("CrossOver");
    let engine = f.engine();
    let read = |engine: &Engine| {
        let view = engine.inspect_runner(&app).unwrap();
        let current = view
            .gptk
            .iter()
            .find(|g| g.kind == GptkKind::Current)
            .unwrap();
        (view.d3dmetal_in_arm, current.serves_arm)
    };
    // No arm64 Wine, as CrossOver 26.3.
    assert_eq!(read(&engine), (false, false));
    // An arm64 Wine that names no GPTK, as 27.0.0.41303.
    crate::testing::arm_wine(&app, false);
    assert_eq!(read(&engine), (false, false));
    // One that loads D3DMetal, as 27.0.0.41428; Cuvee's GPTK with Arm DLLs.
    crate::testing::arm_wine(&app, true);
    assert_eq!(read(&engine), (true, false));
    let report = f
        .install(
            &engine,
            std::slice::from_ref(&app),
            &Recorder::default(),
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(outcomes(&report), [TargetOutcome::Done]);
    assert_eq!(read(&engine), (true, true));
}

//! The bridge on a made-up home: a CrossOver bundle with no Wine in it and
//! one bottle, and where a test asks for it a Yaagl folder with an empty
//! Wine, so every call runs through the real engine and writes nothing but
//! the bottle's own settings file.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use cuvee_core::testing::{Server, answer};

use super::*;
use cuvee_core::testing::tempdir;

const INFO_PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleIdentifier</key>
	<string>com.codeweavers.CrossOver</string>
	<key>CFBundleVersion</key>
	<string>27.0.0.1</string>
</dict>
</plist>
"#;

const BOTTLE_CONF: &str = r#"[Bottle]
"WineArch" = "win64"

[EnvironmentVariables]
"CX_GRAPHICS_BACKEND" = "d3dmetal"
"#;

/// The macOS every test engine runs as: one whose D3DMetal keeps DLSS on,
/// so no answer depends on the Mac running the tests.
pub(crate) const MACOS: u32 = 26;

/// How long the local Apple may stall before a read gives up.
const APPLE_STALL: Duration = Duration::from_secs(5);

/// A local Apple that answers every request with an error, for jobs that
/// must stop before they ask Apple anything.
fn unreachable_apple() -> Server {
    Server::start(|_, _| answer(500, &[], b""))
}

/// The made-up Yaagl folder's name for its Wine build.
const YAAGL_WINE_TAG: &str = "1.0-made-up";

/// A home folder with its own applications folder, so the engine never
/// sees what is installed on the machine running the tests.
struct World {
    dir: tempfile::TempDir,
}

impl World {
    fn new() -> World {
        let world = World { dir: tempdir() };
        let app = world.app();
        fs::create_dir_all(app.join("Contents/SharedSupport/CrossOver")).unwrap();
        fs::write(app.join("Contents/Info.plist"), INFO_PLIST).unwrap();
        fs::create_dir_all(world.bottle()).unwrap();
        fs::write(world.bottle().join("cxbottle.conf"), BOTTLE_CONF).unwrap();
        world
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    /// Gives the CrossOver a DXMT folder, so bottles can name it as the
    /// one they take DXMT from.
    fn with_dxmt_folder(self) -> World {
        fs::create_dir_all(self.app().join("Contents/SharedSupport/CrossOver/lib/dxmt")).unwrap();
        self
    }

    fn applications(&self) -> PathBuf {
        self.dir.path().join("Applications")
    }

    fn app(&self) -> PathBuf {
        self.applications().join("CrossOver.app")
    }

    fn bottle(&self) -> PathBuf {
        self.home()
            .join("Library/Application Support/CrossOver/Bottles/Games")
    }

    /// Adds a Yaagl folder with an empty Wine in it, and its launcher app,
    /// whose script runs that Wine build with DXMT.
    fn with_yaagl(self) -> World {
        let yaagl = self.yaagl();
        fs::create_dir_all(yaagl.join("wine")).unwrap();
        fs::create_dir_all(yaagl.join(".storage")).unwrap();
        fs::write(yaagl.join(".storage/wine_tag.neustorage"), YAAGL_WINE_TAG).unwrap();
        let resources = self.applications().join("Yaagl OS.app/Contents/Resources");
        fs::create_dir_all(&resources).unwrap();
        fs::write(
            resources.join("resources.neu"),
            format!(r#"[{{id:"{YAAGL_WINE_TAG}",renderBackend:"dxmt"}}]"#),
        )
        .unwrap();
        self
    }

    fn yaagl(&self) -> PathBuf {
        self.home().join("Library/Application Support/Yaagl OS")
    }

    fn engine(&self) -> Arc<CuveeEngine> {
        self.engine_with(Arc::new(Keys::default()))
    }

    fn engine_with(&self, keys: Arc<Keys>) -> Arc<CuveeEngine> {
        CuveeEngine::in_folders(
            text(&self.home()),
            vec![text(&self.applications())],
            keys,
            MACOS,
        )
    }

    /// An engine for GPTK jobs, whose Apple is `apple`: a local server, so
    /// no test reaches Apple.
    fn gptk_engine(&self, keys: Arc<Keys>, apple: &Server) -> Arc<CuveeEngine> {
        let mut paths = core::Paths::under_home(&self.home());
        paths.applications = vec![self.applications()];
        Arc::new(CuveeEngine {
            engine: core::Engine::new(paths)
                .with_key_store(Box::new(handles::ForeignKeyStore(keys)))
                .with_apple(core::AppleClient::local(apple.port, APPLE_STALL)),
        })
    }
}

fn text(path: &Path) -> String {
    types::text(path)
}

#[derive(Default)]
struct Heard {
    steps: Mutex<Vec<String>>,
    lines: Mutex<Vec<String>>,
    finished: Mutex<Vec<(String, TargetOutcome)>>,
    progress: Mutex<Vec<(u64, Option<u64>)>>,
}

impl JobListener for Heard {
    fn step(&self, text: String) {
        self.steps.lock().unwrap().push(text);
    }

    fn log(&self, line: String) {
        self.lines.lock().unwrap().push(line);
    }

    fn target_finished(&self, path: String, outcome: TargetOutcome) {
        self.finished.lock().unwrap().push((path, outcome));
    }

    fn progress(&self, done: u64, total: Option<u64>) {
        self.progress.lock().unwrap().push((done, total));
    }
}

impl Heard {
    fn heard_nothing(&self) -> bool {
        self.steps.lock().unwrap().is_empty()
            && self.lines.lock().unwrap().is_empty()
            && self.finished.lock().unwrap().is_empty()
            && self.progress.lock().unwrap().is_empty()
    }
}

/// A key store in memory, as the app's Keychain would be, that fails with
/// `failure` when one is set.
#[derive(Default)]
struct Keys {
    key: Mutex<Option<Vec<u8>>>,
    failure: Option<String>,
}

impl KeyStore for Keys {
    fn load(&self) -> Result<Option<Vec<u8>>, KeyStoreError> {
        match &self.failure {
            Some(message) => Err(KeyStoreError::Failed {
                message: message.clone(),
            }),
            None => Ok(self.key.lock().unwrap().clone()),
        }
    }

    fn save(&self, key: Vec<u8>) -> Result<(), KeyStoreError> {
        match &self.failure {
            Some(message) => Err(KeyStoreError::Failed {
                message: message.clone(),
            }),
            None => {
                *self.key.lock().unwrap() = Some(key);
                Ok(())
            }
        }
    }
}

#[test]
fn the_version_is_the_engine_s() {
    assert_eq!(core_version(), core::version());
}

#[test]
fn the_library_s_terms_name_the_library_and_reach_their_end() {
    let terms = library_terms();
    assert!(terms.starts_with("cuvee-d3dmetal.dylib\n"), "{terms}");
    assert!(terms.ends_with("/issues.\n"), "{terms}");
}

#[test]
fn runners_are_listed_with_what_the_engine_read() {
    let world = World::new();
    let runners = world.engine().runners();
    assert_eq!(runners.len(), 1, "{runners:?}");
    let runner = &runners[0];
    assert_eq!(runner.kind, RunnerKind::CrossOver);
    assert_eq!(runner.name, "CrossOver");
    assert_eq!(runner.path, text(&world.app()));
    assert_eq!(runner.version.as_deref(), Some("27.0.0.1"));
    assert_eq!(runner.wine_version, None);
    assert_eq!(runner.wine.summary, PatchSummary::Missing);
    assert!(runner.gptk.is_empty());
    assert!(!runner.dxmt_present);
    assert!(!runner.arm_bottles);
    assert!(!runner.d3dmetal_in_arm);
    assert_eq!(runner.render_backend, None);
    assert_eq!(
        runner.wineloader.as_ref().map(|r| r.summary.clone()),
        Some(PatchSummary::Missing)
    );
    assert_eq!(
        runner.launcher_env.as_ref().map(|r| r.summary.clone()),
        Some(PatchSummary::Missing)
    );
    assert_eq!(
        runner.cpu_features.as_ref().map(|r| r.summary.clone()),
        Some(PatchSummary::Missing)
    );
    assert_eq!(
        runner.video_decoder.as_ref().map(|r| r.summary.clone()),
        Some(PatchSummary::Missing)
    );
    let shaders = runner.shader_cache.as_ref().unwrap();
    assert_eq!(shaders.report.summary, PatchSummary::Missing);
    assert_eq!(
        (&shaders.intel, &shaders.arm),
        (&ShaderCacheCover::Absent, &ShaderCacheCover::Absent)
    );
    let ray_tracing = runner.ray_tracing.as_ref().unwrap();
    assert_eq!(ray_tracing.report.summary, PatchSummary::Missing);
    assert_eq!(
        (&ray_tracing.intel, &ray_tracing.arm),
        (&FrontCover::Absent, &FrontCover::Absent)
    );
    let nothing = Reach {
        intel: false,
        arm: false,
        layer: None,
    };
    assert_eq!(
        runner.reach,
        Some(Reaches {
            wineloader: nothing,
            launcher_env: nothing,
            cpu_features: nothing,
            shader_cache: nothing,
            ray_tracing: nothing,
            video_decoder: nothing,
            frame_generation: nothing,
        })
    );
    assert_eq!(runner.blockers, []);
    let mut again = world.engine().inspect_runner(text(&world.app())).unwrap();
    // The Mac's free space may change between two reads.
    again.shader_cache.as_mut().unwrap().free_bytes = shaders.free_bytes;
    assert_eq!(again, *runner);
}

#[test]
fn a_yaagl_folder_is_a_runner_with_the_backend_its_launcher_chose() {
    let world = World::new().with_yaagl();
    let runners = world.engine().runners();
    assert_eq!(runners.len(), 2, "{runners:?}");
    let runner = &runners[1];
    assert_eq!(runner.kind, RunnerKind::Yaagl);
    assert_eq!(runner.name, "Yaagl OS");
    assert_eq!(runner.path, text(&world.yaagl()));
    assert_eq!(runner.render_backend, Some(Backend::Dxmt));
    assert_eq!(runner.wineloader, None);
    assert_eq!(runner.launcher_env, None);
    assert_eq!(runner.cpu_features, None);
    assert_eq!(runner.shader_cache, None);
    assert_eq!(runner.ray_tracing, None);
    assert_eq!(runner.video_decoder, None);
    assert_eq!(runner.reach, None);
    assert!(runner.gptk.is_empty());
    assert_eq!(
        world.engine().inspect_runner(text(&world.yaagl())),
        Ok(runner.clone())
    );
}

#[test]
fn a_bottle_named_for_a_runner_without_bottles_is_an_error_naming_both() {
    let world = World::new().with_yaagl();
    let heard = Arc::new(Heard::default());
    let (yaagl, bottle) = (text(&world.yaagl()), text(&world.bottle()));
    match world.engine().apply_identity(
        yaagl.clone(),
        vec![bottle.clone()],
        Card::Rtx5090,
        heard.clone(),
    ) {
        Err(EngineError::NoBottles {
            path,
            runner,
            message,
        }) => {
            assert_eq!(path, bottle);
            assert_eq!(runner, yaagl);
            assert!(
                message.contains(&bottle) && message.contains(&yaagl),
                "{message}"
            );
        }
        other => panic!("{other:?}"),
    }
    assert!(heard.steps.lock().unwrap().is_empty());
    assert!(heard.finished.lock().unwrap().is_empty());
}

#[test]
fn what_a_settings_file_holds_and_what_was_done_to_it_cross_unchanged() {
    let keys = vec!["dxgi.customDeviceId".to_owned()];
    assert_eq!(
        FileState::from(core::FileState::OwnValues { keys: keys.clone() }),
        FileState::OwnValues { keys }
    );
    assert_eq!(
        FileOutcome::from(core::Outcome::Removed),
        FileOutcome::Removed
    );
}

#[test]
fn a_file_s_note_crosses_unchanged() {
    let note = "Redone from the installed file.".to_owned();
    let report = FileReport::from(core::FileReport {
        label: "winemac.so".into(),
        path: PathBuf::from("/Runner/winemac.so"),
        before: core::FileState::Patched,
        after: core::FileState::Patched,
        outcome: core::Outcome::Patched,
        note: Some(note.clone()),
    });
    assert_eq!(report.note, Some(note));
}

#[test]
fn bottles_are_listed_and_a_picked_one_is_judged_the_same() {
    let world = World::new();
    let bottles = world.engine().bottles().unwrap();
    assert_eq!(bottles.len(), 1, "{bottles:?}");
    let bottle = &bottles[0];
    assert_eq!(bottle.path, text(&world.bottle()));
    assert_eq!(bottle.name, "Games");
    assert_eq!(bottle.backend, Backend::D3DMetal);
    assert!(!bottle.nvidia_extension);
    assert_eq!(bottle.identity, BottleIdentity::NotSet);
    assert_eq!(bottle.family, RunnerKind::CrossOver);
    assert_eq!(bottle.unreadable, None);
    assert_eq!(
        world.engine().inspect_bottle(text(&world.bottle())),
        Ok(bottle.clone())
    );
}

#[test]
fn a_bottle_whose_settings_cannot_be_read_is_listed_with_the_reason() {
    let world = World::new();
    let broken = world.bottle().with_file_name("Broken");
    let conf = broken.join("cxbottle.conf");
    fs::create_dir_all(&conf).unwrap();
    let bottles = world.engine().bottles().unwrap();
    let names: Vec<_> = bottles.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, vec!["Broken", "Games"]);
    let reason = bottles[0].unreadable.clone().expect("Broken is unreadable");
    assert!(reason.contains(&text(&conf)), "{reason}");
    assert_eq!(bottles[0].path, text(&broken));
    assert_eq!(
        bottles[0].identity,
        BottleIdentity::NotApplicable {
            reason: reason.clone()
        }
    );
    assert_eq!(bottles[1].unreadable, None);
}

#[test]
fn a_path_that_is_no_runner_is_an_error_naming_it() {
    let world = World::new();
    let elsewhere = text(&world.home());
    match world.engine().inspect_runner(elsewhere.clone()) {
        Err(EngineError::NotRunner { path, message }) => {
            assert_eq!(path, elsewhere);
            assert!(message.contains(&elsewhere), "{message}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_path_that_is_no_bottle_is_an_error_naming_it() {
    let world = World::new();
    let elsewhere = text(&world.home());
    match world.engine().inspect_bottle(elsewhere.clone()) {
        Err(EngineError::NotBottle { path, message }) => {
            assert_eq!(path, elsewhere);
            assert!(message.contains(&elsewhere), "{message}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_job_reports_each_target_once_to_the_listener_and_in_its_report() {
    let world = World::new();
    let heard = Arc::new(Heard::default());
    let report = world
        .engine()
        .apply_identity(
            text(&world.app()),
            vec![text(&world.bottle())],
            Card::Rtx5090,
            heard.clone(),
        )
        .unwrap();

    // The bundle has no Wine, so nothing reports the identity and the
    // bottle is left alone, with the engine's reason.
    assert_eq!(report.runner.path, text(&world.app()));
    assert_eq!(report.runner.wine.summary, PatchSummary::Missing);
    assert_eq!(report.bottles.len(), 1);
    let bottle = &report.bottles[0];
    assert_eq!(bottle.path, text(&world.bottle()));
    assert!(
        matches!(&bottle.outcome, TargetOutcome::Refused { reason } if reason.starts_with("Left alone")),
        "{:?}",
        bottle.outcome
    );
    assert_eq!(
        fs::read_to_string(world.bottle().join("cxbottle.conf")).unwrap(),
        BOTTLE_CONF
    );

    assert_eq!(
        *heard.finished.lock().unwrap(),
        [
            (report.runner.path.clone(), report.runner.outcome.clone()),
            (bottle.path.clone(), bottle.outcome.clone()),
        ]
    );
    assert_eq!(
        heard.steps.lock().unwrap().first().map(String::as_str),
        Some("Patching Wine")
    );
    assert!(!heard.lines.lock().unwrap().is_empty());
}

#[test]
fn a_job_on_what_is_no_runner_fails_before_the_listener_hears_anything() {
    let world = World::new();
    let heard = Arc::new(Heard::default());
    let result = world.engine().restore_identity(
        text(&world.home()),
        vec![text(&world.bottle())],
        heard.clone(),
    );
    assert!(
        matches!(result, Err(EngineError::NotRunner { .. })),
        "{result:?}"
    );
    assert!(heard.steps.lock().unwrap().is_empty());
    assert!(heard.lines.lock().unwrap().is_empty());
    assert!(heard.finished.lock().unwrap().is_empty());
}

#[test]
fn a_job_naming_what_is_no_bottle_fails_before_anything_is_touched() {
    let world = World::new();
    let heard = Arc::new(Heard::default());
    let result = world.engine().apply_identity(
        text(&world.app()),
        vec![text(&world.home())],
        Card::Rtx5090,
        heard.clone(),
    );
    assert!(
        matches!(result, Err(EngineError::NotBottle { .. })),
        "{result:?}"
    );
    assert!(heard.finished.lock().unwrap().is_empty());
}

#[test]
fn a_blocker_keeps_its_kind_its_path_and_the_engine_s_sentence() {
    let app = PathBuf::from("/Applications/CrossOver.app");
    let file = PathBuf::from("/Applications/CrossOver.app/lib/winemac.so");
    for (blocker, kind, path) in [
        (
            core::Blocker::Running { app: app.clone() },
            BlockerKind::Running,
            &app,
        ),
        (
            core::Blocker::CannotCheckRunning {
                app: app.clone(),
                why: "ps failed".into(),
            },
            BlockerKind::CannotCheckRunning,
            &app,
        ),
        (
            core::Blocker::AwaitingFirstLaunch { app: app.clone() },
            BlockerKind::AwaitingFirstLaunch,
            &app,
        ),
        (
            core::Blocker::NotWritable { path: file.clone() },
            BlockerKind::NotWritable,
            &file,
        ),
        (
            core::Blocker::NeedsAppManagement { app: app.clone() },
            BlockerKind::NeedsAppManagement,
            &app,
        ),
        (
            core::Blocker::NotEnoughSpace {
                path: app.clone(),
                needed: 3_000_000_000,
                available: 1_000_000_000,
            },
            BlockerKind::NotEnoughSpace,
            &app,
        ),
    ] {
        let sentence = blocker.to_string();
        assert_eq!(
            Blocker::from(blocker),
            Blocker {
                kind,
                path: text(path),
                message: sentence,
            }
        );
    }
}

#[test]
fn a_process_in_use_crosses_as_running_with_its_sentence() {
    let app = PathBuf::from("/Applications/CrossOver.app");
    let blocker = Blocker::from(core::Blocker::InUse {
        app: app.clone(),
        pid: 2535,
        name: "winedevice.exe".into(),
    });
    assert_eq!(blocker.kind, BlockerKind::Running);
    assert_eq!(blocker.path, text(&app));
    assert_eq!(
        blocker.message,
        "CrossOver is in use: winedevice.exe (pid 2535) is still running from it. Force Quit it in Activity Monitor, or restart the Mac, and try again."
    );
}

#[test]
fn a_blocked_job_carries_its_blockers_and_the_engine_s_sentence() {
    let reasons = vec![core::Blocker::Running {
        app: PathBuf::from("/Applications/CrossOver.app"),
    }];
    let error = core::Error::Blocked {
        reasons: reasons.clone(),
    };
    let sentence = error.to_string();
    assert_eq!(
        EngineError::from(error),
        EngineError::Blocked {
            blockers: reasons.into_iter().map(Into::into).collect(),
            message: sentence.clone(),
        }
    );
    assert!(sentence.contains("CrossOver is running"), "{sentence}");
}

#[test]
fn other_engine_errors_keep_their_sentence() {
    let path = PathBuf::from("/somewhere/Yaagl OS");
    let unsupported = core::Error::NotSupported {
        path: path.clone(),
        why: "not yet".into(),
    };
    let sentence = unsupported.to_string();
    assert_eq!(
        EngineError::from(unsupported),
        EngineError::NotSupported {
            path: text(&path),
            message: sentence,
        }
    );
    let no_home = core::Error::NoHome;
    let sentence = no_home.to_string();
    assert_eq!(
        EngineError::from(no_home),
        EngineError::Failed { message: sentence }
    );
}

/// Each answer of Apple's that reads as an ended session, made up.
fn refusals() -> [core::AppleRefusal; 4] {
    let listing = "developer.apple.com/services-account/listDownloads.action";
    [
        core::AppleRefusal::Unauthorized {
            from: listing.into(),
            status: 302,
            to: "developer.apple.com/unauthorized".into(),
        },
        core::AppleRefusal::NotJson {
            at: listing.into(),
            status: 200,
            content_type: Some("text/html".into()),
        },
        core::AppleRefusal::ResultCode {
            at: listing.into(),
            code: 1100,
            result_string: Some("Made up".into()),
            user_string: None,
        },
        core::AppleRefusal::WebPage {
            at: "developer.apple.com/services-account/download".into(),
            status: 200,
            content_type: None,
        },
    ]
}

#[test]
fn every_answer_that_ends_apple_s_session_asks_to_sign_in_again_with_its_sentence() {
    for refusal in refusals() {
        let error = core::Error::Apple(core::AppleError::SignInNeeded(refusal));
        let sentence = error.to_string();
        assert_eq!(
            EngineError::from(error),
            EngineError::AppleSignInNeeded { message: sentence }
        );
    }
}

#[test]
fn apple_s_answers_the_app_acts_on_get_their_own_case_with_the_engine_s_sentence() {
    type Case = fn(String) -> EngineError;
    let [refusal, ..] = refusals();
    let cases: [(core::Error, Case); 4] = [
        (
            core::Error::Apple(core::AppleError::SignInNeeded(refusal)),
            |message| EngineError::AppleSignInNeeded { message },
        ),
        (
            core::Error::Apple(core::AppleError::NotEntitled),
            |message| EngineError::GptkNotEntitled { message },
        ),
        (
            core::Error::Apple(core::AppleError::NoGptkListed),
            |message| EngineError::NoGptkListed { message },
        ),
        (core::Error::Cancelled, |message| EngineError::Cancelled {
            message,
        }),
    ];
    for (error, case) in cases {
        let sentence = error.to_string();
        assert!(!sentence.is_empty());
        assert_eq!(EngineError::from(error), case(sentence));
    }
}

#[test]
fn every_other_download_image_or_signing_failure_is_failed_with_its_sentence() {
    for error in [
        core::Error::Apple(core::AppleError::UnexpectedStatus {
            status: 500,
            at: "developer.apple.com/services-account/download".into(),
        }),
        core::Error::Signing(core::SigningError::KeyStore(
            "no key store was given".into(),
        )),
        core::Error::Dxmt(core::DxmtError::Missing {
            file: "x86_64-windows/nvngx.dll".into(),
        }),
    ] {
        let sentence = error.to_string();
        assert_eq!(
            EngineError::from(error),
            EngineError::Failed { message: sentence }
        );
    }
}

#[test]
fn a_gptk_folder_carries_its_kind_source_kept_original_and_dll_signatures() {
    let dir = PathBuf::from("/Applications/CrossOver.app/lib/apple_gptk");
    let dll = dir.join("wine/x86_64-windows/dxgi.dll");
    let view = core::GptkView {
        dir: dir.clone(),
        d3dmetal_version: Some("3.0".into()),
        identity: core::Report {
            files: Vec::new(),
            summary: core::Summary::Patched,
        },
        card: Some(core::Card::Rtx4070),
        kind: core::GptkKind::Current,
        source: core::GptkSource::Cuvee {
            release: "4.0 beta 3".into(),
        },
        original_kept: true,
        dlls: vec![core::DllSignature {
            label: "dxgi.dll".into(),
            path: dll.clone(),
            state: core::SignatureState::Invalid {
                why: "the file changed after it was signed".into(),
            },
        }],
        serves_arm: true,
        cross_architecture: Some(core::CrossArchitectureView {
            dir: dir.with_file_name("apple_crossarchitecture"),
            source: core::GptkSource::CodeWeavers,
            original_kept: true,
        }),
    };
    let folder = GptkFolder::from(view);
    assert_eq!(folder.dir, text(&dir));
    assert_eq!(folder.card, Some(Card::Rtx4070));
    assert_eq!(folder.kind, GptkKind::Current);
    assert_eq!(
        folder.source,
        GptkSource::Cuvee {
            release: "4.0 beta 3".into()
        }
    );
    assert!(folder.original_kept);
    assert_eq!(
        folder.dlls,
        vec![DllSignature {
            label: "dxgi.dll".into(),
            path: text(&dll),
            state: SignatureState::Invalid {
                why: "the file changed after it was signed".into()
            },
        }]
    );
    assert!(folder.serves_arm);
    assert_eq!(
        folder.cross_architecture,
        Some(CrossArchitectureFolder {
            dir: text(&dir.with_file_name("apple_crossarchitecture")),
            source: GptkSource::CodeWeavers,
            original_kept: true,
        })
    );
}

#[test]
fn every_gptk_source_kind_and_signature_state_crosses_unchanged() {
    assert_eq!(GptkKind::from(core::GptkKind::Fallback), GptkKind::Fallback);
    for (source, expected) in [
        (core::GptkSource::CodeWeavers, GptkSource::CodeWeavers),
        (
            core::GptkSource::EarlierTool {
                stamp: "4.0 beta 3".into(),
            },
            GptkSource::EarlierTool {
                stamp: "4.0 beta 3".into(),
            },
        ),
        (
            core::GptkSource::Unrecognised {
                reason: "no D3DMetal".into(),
            },
            GptkSource::Unrecognised {
                reason: "no D3DMetal".into(),
            },
        ),
    ] {
        assert_eq!(GptkSource::from(source), expected);
    }
    for (state, expected) in [
        (core::SignatureState::Unsigned, SignatureState::Unsigned),
        (core::SignatureState::Ours, SignatureState::Ours),
        (core::SignatureState::Others, SignatureState::Others),
    ] {
        assert_eq!(SignatureState::from(state), expected);
    }
}

/// A cookie of each kind the jar keeps: a session cookie for one host and
/// a lasting one for a domain. The values are made up.
fn made_up_cookies() -> Vec<AppleCookie> {
    vec![
        AppleCookie {
            name: "myacinfo".into(),
            value: "made-up-session".into(),
            domain: "apple.com".into(),
            path: "/".into(),
            expires: None,
        },
        AppleCookie {
            name: "DSESSIONID".into(),
            value: "\"made-up-quoted\"".into(),
            domain: "developer.apple.com".into(),
            path: "/services-account".into(),
            expires: Some(1_900_000_000),
        },
    ]
}

/// A release as the engine lists one; the path is made up.
fn made_up_release() -> GptkRelease {
    GptkRelease {
        name: "Evaluation environment for Windows games 4.0 beta 3".into(),
        version: "4.0 beta 3".into(),
        date: ListingDate {
            year: 2026,
            month: 10,
            day: 7,
            hour: 18,
            minute: 5,
        },
        remote_path: "/Developer_Tools/made_up/made_up.dmg".into(),
    }
}

#[test]
fn a_cookie_jar_gives_back_every_field_of_the_cookies_it_was_made_with() {
    let jar = CookieJar::new(made_up_cookies()).unwrap();
    assert_eq!(jar.cookies(), made_up_cookies());
}

#[test]
fn a_cookie_jar_refuses_a_name_given_twice_with_the_engine_s_sentence() {
    let mut cookies = made_up_cookies();
    cookies[1].name = cookies[0].name.clone();
    let result = CookieJar::new(cookies);
    let expected = core::AppleError::DuplicateCookie.to_string();
    assert!(
        matches!(&result, Err(EngineError::Failed { message }) if *message == expected),
        "{:?}",
        result.err()
    );
}

#[test]
fn a_cookie_s_value_is_never_printed() {
    let printed = format!("{:?}", made_up_cookies());
    assert!(printed.contains("myacinfo"), "{printed}");
    assert!(!printed.contains("made-up-session"), "{printed}");
    assert!(!printed.contains("made-up-quoted"), "{printed}");
}

#[test]
fn a_release_the_engine_lists_comes_back_from_the_app_unchanged() {
    let listed = core::GptkRelease {
        name: "Evaluation environment for Windows games 4.0 beta 3".into(),
        version: core::GptkVersion::parse("4.0 beta 3").unwrap(),
        date: core::ListingDate {
            year: 2026,
            month: 10,
            day: 7,
            hour: 18,
            minute: 5,
        },
        remote_path: "/Developer_Tools/made_up/made_up.dmg".into(),
    };
    let crossed = GptkRelease::from(listed.clone());
    assert_eq!(crossed, made_up_release());
    assert_eq!(core::GptkRelease::try_from(crossed).unwrap(), listed);
}

#[test]
fn a_release_whose_version_the_engine_would_not_write_is_refused_naming_it() {
    let mut release = made_up_release();
    release.version = "four".into();
    let result = core::GptkRelease::try_from(release);
    assert!(
        matches!(&result, Err(EngineError::Failed { message }) if message.contains("\"four\"")),
        "{result:?}"
    );
}

#[test]
fn a_cancel_from_the_app_is_seen_by_the_engine_s_token() {
    let cancel = CancelToken::new();
    assert!(!cancel.is_cancelled());
    let engine_side = cancel.0.clone();
    cancel.cancel();
    assert!(engine_side.is_cancelled());
    assert!(cancel.is_cancelled());
}

#[test]
fn the_engine_keeps_its_key_in_the_app_s_store_and_reads_it_back() {
    let keys = Arc::new(Keys::default());
    let store = handles::ForeignKeyStore(keys.clone());
    assert_eq!(core::KeyStore::load(&store), Ok(None));
    core::KeyStore::save(&store, b"made-up key").unwrap();
    assert_eq!(
        keys.key.lock().unwrap().as_deref(),
        Some(&b"made-up key"[..])
    );
    assert_eq!(
        core::KeyStore::load(&store),
        Ok(Some(b"made-up key".to_vec()))
    );
}

#[test]
fn a_key_store_failure_reaches_the_engine_as_the_app_s_sentence() {
    let keys = Arc::new(Keys {
        failure: Some("The Keychain is locked.".into()),
        ..Keys::default()
    });
    let store = handles::ForeignKeyStore(keys);
    assert_eq!(
        core::KeyStore::load(&store),
        Err("The Keychain is locked.".to_owned())
    );
    assert_eq!(
        core::KeyStore::save(&store, b"made-up key"),
        Err("The Keychain is locked.".to_owned())
    );
}

#[test]
fn an_undeclared_swift_error_in_the_key_store_keeps_its_reason() {
    let error = KeyStoreError::from(uniffi::UnexpectedUniFFICallbackError::new("made-up reason"));
    assert_eq!(error.to_string(), "made-up reason");
}

#[test]
fn download_progress_reaches_the_listener_as_the_engine_counted_it() {
    let heard = Arc::new(Heard::default());
    let listening = Listening(heard.clone());
    core::JobSink::progress(&listening, 5, Some(10));
    core::JobSink::progress(&listening, 7, None);
    assert_eq!(*heard.progress.lock().unwrap(), [(5, Some(10)), (7, None)]);
}

#[test]
fn installing_gptk_into_what_is_no_crossover_fails_before_apple_is_asked() {
    let world = World::new();
    let heard = Arc::new(Heard::default());
    let jar = CookieJar::new(made_up_cookies()).unwrap();
    let apple = unreachable_apple();
    let result = world
        .gptk_engine(Arc::new(Keys::default()), &apple)
        .install_gptk(
            picked(vec![text(&world.home())]),
            None,
            made_up_release(),
            jar.clone(),
            heard.clone(),
            CancelToken::new(),
        );
    assert!(
        matches!(result, Err(EngineError::NotRunner { .. })),
        "{result:?}"
    );
    assert!(heard.heard_nothing());
    assert_eq!(jar.cookies(), made_up_cookies());
    assert!(apple.seen().is_empty(), "{:?}", apple.seen());
}

#[test]
fn an_install_cancelled_before_it_starts_is_cancelled_without_asking_apple() {
    let world = World::new();
    let heard = Arc::new(Heard::default());
    let jar = CookieJar::new(made_up_cookies()).unwrap();
    let cancel = CancelToken::new();
    cancel.cancel();
    let apple = unreachable_apple();
    let result = world
        .gptk_engine(Arc::new(Keys::default()), &apple)
        .install_gptk(
            picked(vec![text(&world.app())]),
            None,
            made_up_release(),
            jar.clone(),
            heard.clone(),
            cancel,
        );
    assert!(
        matches!(result, Err(EngineError::Cancelled { .. })),
        "{result:?}"
    );
    assert!(heard.heard_nothing());
    assert_eq!(jar.cookies(), made_up_cookies());
    assert!(apple.seen().is_empty(), "{:?}", apple.seen());
}

#[test]
fn restoring_gptk_on_what_is_no_crossover_fails_before_the_listener_hears_anything() {
    let world = World::new();
    let heard = Arc::new(Heard::default());
    let result = world
        .engine()
        .restore_gptk(vec![text(&world.home())], Vec::new(), heard.clone());
    assert!(
        matches!(result, Err(EngineError::NotRunner { .. })),
        "{result:?}"
    );
    assert!(heard.heard_nothing());
}

#[test]
fn a_gptk_job_s_report_carries_each_install_and_bottle_as_the_engine_read_them() {
    let app = PathBuf::from("/Applications/CrossOver.app");
    let bottle = PathBuf::from("/Bottles/Games");
    let mirrored = bottle.join("drive_c/windows/system32/nvngx.dll");
    let dll =
        app.join("Contents/SharedSupport/CrossOver/lib/apple_gptk/wine/x86_64-windows/dxgi.dll");
    let report = GptkJobReport::from(core::GptkJobReport {
        installs: vec![core::GptkInstallResult {
            path: app.clone(),
            name: "CrossOver".into(),
            outcome: core::TargetOutcome::Done,
            source: core::GptkSource::Cuvee {
                release: "4.0 beta 3".into(),
            },
            dlls: vec![core::DllSignature {
                label: "dxgi.dll".into(),
                path: dll.clone(),
                state: core::SignatureState::Ours,
            }],
            identity: core::Report {
                files: Vec::new(),
                summary: core::Summary::Patched,
            },
        }],
        bottles: vec![core::GptkBottleResult {
            path: bottle.clone(),
            name: "Games".into(),
            outcome: core::TargetOutcome::PartlyDone {
                reason: "made-up reason".into(),
            },
            files: vec![core::FileReport {
                label: "nvngx.dll".into(),
                path: mirrored.clone(),
                before: core::FileState::Missing,
                after: core::FileState::Patched,
                outcome: core::Outcome::Patched,
                note: None,
            }],
        }],
    });
    assert_eq!(
        report,
        GptkJobReport {
            installs: vec![GptkInstallResult {
                path: text(&app),
                name: "CrossOver".into(),
                outcome: TargetOutcome::Done,
                source: GptkSource::Cuvee {
                    release: "4.0 beta 3".into()
                },
                dlls: vec![DllSignature {
                    label: "dxgi.dll".into(),
                    path: text(&dll),
                    state: SignatureState::Ours,
                }],
                identity: PatchReport {
                    files: Vec::new(),
                    summary: PatchSummary::Patched,
                },
            }],
            bottles: vec![GptkBottleResult {
                path: text(&bottle),
                name: "Games".into(),
                outcome: TargetOutcome::PartlyDone {
                    reason: "made-up reason".into()
                },
                files: vec![FileReport {
                    label: "nvngx.dll".into(),
                    path: text(&mirrored),
                    before: FileState::Missing,
                    after: FileState::Patched,
                    outcome: FileOutcome::Patched,
                    note: None,
                }],
            }],
        }
    );
}

#[test]
fn an_install_whose_key_store_fails_stops_with_the_app_s_sentence_before_apple_is_asked() {
    let world = World::new();
    let heard = Arc::new(Heard::default());
    let jar = CookieJar::new(made_up_cookies()).unwrap();
    let keys = Arc::new(Keys {
        failure: Some("The Keychain is locked.".into()),
        ..Keys::default()
    });
    let apple = unreachable_apple();
    let result = world.gptk_engine(keys, &apple).install_gptk(
        picked(vec![text(&world.app())]),
        None,
        made_up_release(),
        jar.clone(),
        heard.clone(),
        CancelToken::new(),
    );
    assert!(
        matches!(&result, Err(EngineError::Failed { message }) if message.contains("The Keychain is locked.")),
        "{result:?}"
    );
    // Only the step that says the run waits on the Keychain.
    let steps = std::mem::take(&mut *heard.steps.lock().unwrap());
    assert_eq!(
        steps,
        ["Waiting for the Keychain to open Cuvee's signing key"]
    );
    assert!(heard.heard_nothing());
    assert_eq!(jar.cookies(), made_up_cookies());
    assert!(apple.seen().is_empty(), "{:?}", apple.seen());
}

#[test]
fn a_job_given_nothing_to_work_on_is_nothing_named_with_the_engine_s_sentence() {
    let sentence = core::Error::NothingNamed.to_string();
    assert!(!sentence.is_empty());
    assert_eq!(
        EngineError::from(core::Error::NothingNamed),
        EngineError::NothingNamed { message: sentence }
    );
}

#[test]
fn another_versions_lines_cross_as_their_own_state() {
    assert_eq!(
        FileState::from(core::FileState::AnotherVersion {
            reason: "why".into()
        }),
        FileState::AnotherVersion {
            reason: "why".into()
        }
    );
}

#[test]
fn an_unknown_file_crosses_with_the_site_it_missed_at() {
    assert_eq!(
        FileState::from(core::FileState::Unrecognised {
            reason: "WINELOADER: not found".into(),
            site: Some("WINELOADER".into()),
        }),
        FileState::Unrecognised {
            reason: "WINELOADER: not found".into(),
            site: Some("WINELOADER".into()),
        }
    );
}

#[test]
fn a_mirrored_file_something_replaced_crosses_as_reverted() {
    assert_eq!(
        FileState::from(core::FileState::Reverted),
        FileState::Reverted
    );
}

#[test]
fn a_bottle_carries_its_trust_its_switch_and_whose_copy_each_dll_is() {
    let dir = PathBuf::from("/Bottles/Games");
    let dll = dir.join("drive_c/windows/system32/nvapi64.dll");
    let bottle = Bottle::from(core::Bottle {
        dir: dir.clone(),
        name: "Games".into(),
        backend: core::Backend::D3DMetal,
        nvidia_extension: true,
        nvidia_extension_added: true,
        own_frame_generation: Some(true),
        own_frame_pacing: Some(false),
        identity: core::BottleIdentity::Set,
        card: Some(core::Card::Rtx4080),
        identity_restorable: true,
        family: core::RunnerKind::CrossOver,
        arch: core::Arch::Arm,
        trusts_cuvee_ca: core::FileState::Patched,
        mirrored_dlls: vec![core::MirroredDll {
            file: core::FileReport {
                label: "nvapi64.dll".into(),
                path: dll.clone(),
                before: core::FileState::Reverted,
                after: core::FileState::Patched,
                outcome: core::Outcome::Patched,
                note: None,
            },
            copier: Some(core::Copier::Dxmt),
            crossover_put_back: true,
        }],
        restorable: vec![core::Copier::Dxmt],
        dxmt_card: Some(core::Card::Rtx4070),
        unreadable: Some("made-up reason".into()),
    });
    assert_eq!(bottle.restorable, vec![Copier::Dxmt]);
    assert_eq!(bottle.unreadable.as_deref(), Some("made-up reason"));
    assert_eq!(bottle.trusts_cuvee_ca, FileState::Patched);
    assert_eq!(bottle.card, Some(Card::Rtx4080));
    assert!(bottle.identity_restorable);
    assert_eq!(bottle.dxmt_card, Some(Card::Rtx4070));
    assert_eq!(bottle.arch, Arch::Arm);
    assert!(bottle.nvidia_extension_added);
    assert_eq!(bottle.own_frame_generation, Some(true));
    assert_eq!(bottle.own_frame_pacing, Some(false));
    assert_eq!(
        bottle.mirrored_dlls,
        vec![MirroredDll {
            file: FileReport {
                label: "nvapi64.dll".into(),
                path: text(&dll),
                before: FileState::Reverted,
                after: FileState::Patched,
                outcome: FileOutcome::Patched,
                note: None,
            },
            copier: Some(Copier::Dxmt),
            crossover_put_back: true,
        }]
    );
}

#[test]
fn every_copier_crosses_unchanged() {
    assert_eq!(Copier::from(core::Copier::Gptk), Copier::Gptk);
    assert_eq!(Copier::from(core::Copier::Dxmt), Copier::Dxmt);
}

#[test]
fn the_listing_comes_from_apple_with_its_renewed_cookie_in_the_jar() {
    let world = World::new();
    let apple = Server::start(|_, _| {
        let body = format!(
            r#"{{"resultCode":0,"downloads":[{{"name":"{}4.0 beta 3","dateModified":"10/7/26 18:05","files":[{{"remotePath":"/Developer_Tools/made_up/made_up.dmg"}}]}}]}}"#,
            core::GPTK_NAME_PREFIX
        );
        answer(
            200,
            &[
                ("Content-Type", "application/json"),
                ("Set-Cookie", "myacinfo=made-up-renewed; Path=/"),
            ],
            body.as_bytes(),
        )
    });
    let jar = CookieJar::new(made_up_cookies()).unwrap();
    let releases = world
        .gptk_engine(Arc::new(Keys::default()), &apple)
        .list_gptk_releases(jar.clone())
        .unwrap();
    assert_eq!(releases, vec![made_up_release()]);
    assert_eq!(apple.seen().len(), 1);
    let renewed = jar
        .cookies()
        .into_iter()
        .find(|cookie| cookie.domain == "127.0.0.1")
        .unwrap();
    assert_eq!(renewed.name, "myacinfo");
    assert_eq!(renewed.value, "made-up-renewed");
}

#[test]
fn an_install_naming_only_bottles_asks_nothing_of_apple() {
    let world = World::new();
    let heard = Arc::new(Heard::default());
    let jar = CookieJar::new(made_up_cookies()).unwrap();
    let apple = unreachable_apple();
    let report = world
        .gptk_engine(Arc::new(Keys::default()), &apple)
        .install_gptk(
            picked(Vec::new()),
            Some(GptkBottles {
                source: text(&world.app()),
                bottles: vec![text(&world.bottle())],
            }),
            made_up_release(),
            jar.clone(),
            heard.clone(),
            CancelToken::new(),
        )
        .unwrap();
    // With the CrossOver named holding no Cuvee's GPTK, the bottle says
    // what to do.
    assert!(report.installs.is_empty());
    let [bottle] = report.bottles.as_slice() else {
        panic!("{report:?}");
    };
    assert!(
        matches!(&bottle.outcome, TargetOutcome::Refused { reason } if reason.starts_with("Install GPTK into ") && reason.ends_with(" first.")),
        "{report:?}"
    );
    assert!(apple.seen().is_empty(), "{:?}", apple.seen());
}

#[test]
fn bottles_alone_take_gptk_without_a_release_or_cookies() {
    let world = World::new();
    let heard = Arc::new(Heard::default());
    let report = world
        .engine()
        .install_gptk_bottles_alone(
            GptkBottles {
                source: text(&world.app()),
                bottles: vec![text(&world.bottle())],
            },
            heard.clone(),
            CancelToken::new(),
        )
        .unwrap();
    // With the CrossOver named holding no Cuvee's GPTK, the bottle says
    // what to do.
    assert!(report.installs.is_empty());
    let [bottle] = report.bottles.as_slice() else {
        panic!("{report:?}");
    };
    assert_eq!(bottle.path, text(&world.bottle()));
    assert!(
        matches!(&bottle.outcome, TargetOutcome::Refused { reason } if reason.starts_with("Install GPTK into ") && reason.ends_with(" first.")),
        "{report:?}"
    );
}

#[test]
fn bottles_alone_naming_no_bottle_is_nothing_named() {
    let world = World::new();
    let error = world
        .engine()
        .install_gptk_bottles_alone(
            GptkBottles {
                source: text(&world.app()),
                bottles: Vec::new(),
            },
            Arc::new(Heard::default()),
            CancelToken::new(),
        )
        .unwrap_err();
    assert!(
        matches!(error, EngineError::NothingNamed { .. }),
        "{error:?}"
    );
}

#[test]
fn restoring_a_bottle_alone_reports_it_once_to_the_listener_and_in_the_report() {
    let world = World::new();
    let heard = Arc::new(Heard::default());
    let report = world
        .engine()
        .restore_gptk(Vec::new(), vec![text(&world.bottle())], heard.clone())
        .unwrap();
    assert!(report.installs.is_empty());
    assert_eq!(report.bottles.len(), 1, "{report:?}");
    let bottle = &report.bottles[0];
    assert_eq!(bottle.path, text(&world.bottle()));
    assert_eq!(
        *heard.finished.lock().unwrap(),
        [(bottle.path.clone(), bottle.outcome.clone())]
    );
}

// MARK: - DXMT listing

/// How long a test waits on the stand-in for GitHub before giving up.
const GITHUB_STALL: Duration = Duration::from_secs(5);
/// Made-up SHA-256s for a commit build's two archives, and one that is
/// neither.
const DXMT_64: &str = "6464646464646464646464646464646464646464646464646464646464646464";
const DXMT_32: &str = "3232323232323232323232323232323232323232323232323232323232323232";
const NOT_DXMT: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
/// A made-up SHA-256 for a commit build's Arm archive.
const DXMT_ARM: &str = "a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4";
const RELEASE_SHA: &str = "abababababababababababababababababababababababababababababababab";

/// A stand-in for GitHub: one release, made from the commit run 6 built,
/// and three successful runs on main: 7 mirrored whole with its Arm build,
/// 6 whole from a run without one, and 8 mirrored with a 64-bit file that is
/// not DXMT's.
fn dxmt_github() -> Server {
    Server::start(|seen, _| {
        let run = |id: u64| {
            format!(
                r#"{{"id":{id},"head_sha":"{sha}","head_branch":"main","event":"push","status":"completed","conclusion":"success","run_started_at":"2026-11-30T06:58:10Z","head_commit":{{"id":"{sha}","message":"change {id}\n\nBody."}}}}"#,
                sha = format!("{id:040x}")
            )
        };
        let copy = |name: &str, digest: &str| {
            format!(
                r#"{{"id":500,"name":"{name}","state":"uploaded","size":1000,"digest":"sha256:{digest}"}}"#
            )
        };
        let mirrored = |id: u64, x86_64: &str, arm: bool| {
            let arm = if arm {
                format!(
                    ",{}",
                    copy("clang-release-arm64ec-windows-cross.zip", DXMT_ARM)
                )
            } else {
                String::new()
            };
            format!(
                r#"{{"tag_name":"run-{id}","name":"dxmt-{short}","draft":false,"prerelease":false,"published_at":"2026-11-30T07:30:00Z","assets":[{a},{b}{arm}]}}"#,
                short = &format!("{id:040x}")[..7],
                a = copy("clang-release-x86_64-windows-cross.zip", x86_64),
                b = copy("clang-release-x86-windows-cross.zip", DXMT_32),
            )
        };
        let artifacts = |arm: bool| {
            let arm = if arm {
                format!(
                    r#",{{"id":4,"name":"clang-release-arm64ec-windows-cross","size_in_bytes":1000,"digest":"sha256:{DXMT_ARM}","expired":false,"expires_at":"2027-02-28T06:58:10Z"}}"#
                )
            } else {
                String::new()
            };
            format!(
                r#"{{"artifacts":[{{"id":2,"name":"clang-release-x86_64-windows-cross","size_in_bytes":1000,"digest":"sha256:{DXMT_64}","expired":false,"expires_at":"2027-02-28T06:58:10Z"}},{{"id":3,"name":"clang-release-x86-windows-cross","size_in_bytes":1000,"digest":"sha256:{DXMT_32}","expired":true,"expires_at":"2027-02-28T06:58:10Z"}}{arm}]}}"#
            )
        };
        let path = seen.target.split('?').next().unwrap_or_default();
        let body = match path {
            "/repos/3Shain/dxmt/releases" => format!(
                r#"[{{"tag_name":"v0.81","draft":false,"prerelease":false,"published_at":"2026-12-08T09:00:00Z","assets":[{{"id":301,"name":"notes.txt","state":"uploaded","size":1}}]}},{{"tag_name":"v0.80","draft":false,"prerelease":false,"published_at":"2026-04-23T10:52:06Z","assets":[{{"id":300,"name":"dxmt-v0.80-builtin.tar.gz","state":"uploaded","size":18681669,"digest":"sha256:{RELEASE_SHA}"}}]}}]"#
            ),
            "/repos/3Shain/dxmt/tags" => {
                format!(r#"[{{"name":"v0.80","commit":{{"sha":"{:040x}"}}}}]"#, 6)
            }
            "/repos/3Shain/dxmt/actions/workflows/ci.yml/runs" => {
                format!(
                    r#"{{"total_count":3,"workflow_runs":[{},{},{}]}}"#,
                    run(8),
                    run(7),
                    run(6)
                )
            }
            "/repos/l7aromeo/dxmt-builds/releases" => {
                format!(
                    "[{},{},{}]",
                    mirrored(8, NOT_DXMT, false),
                    mirrored(7, DXMT_64, true),
                    mirrored(6, DXMT_64, false)
                )
            }
            "/repos/3Shain/dxmt/actions/runs/7/artifacts" => artifacts(true),
            "/repos/3Shain/dxmt/actions/runs/6/artifacts"
            | "/repos/3Shain/dxmt/actions/runs/8/artifacts" => artifacts(false),
            _ => return answer(404, &[], b"{}"),
        };
        answer(
            200,
            &[("Content-Type", "application/json")],
            body.as_bytes(),
        )
    })
}

fn dxmt_engine(world: &World, github: &Server) -> CuveeEngine {
    let mut paths = core::Paths::under_home(&world.home());
    paths.applications = vec![world.applications()];
    CuveeEngine {
        engine: core::Engine::new(paths)
            .with_github(core::GithubClient::local(github.port, GITHUB_STALL)),
    }
}

#[test]
fn dxmt_s_releases_and_the_mirror_s_unchanged_builds_reach_swift_whole() {
    let world = World::new();
    let github = dxmt_github();
    let builds = dxmt_engine(&world, &github).list_dxmt_builds().unwrap();

    assert_eq!(
        builds.releases,
        vec![DxmtRelease {
            tag: "v0.80".into(),
            published: "2026-04-23T10:52:06Z".into(),
            commit: Some(format!("{:040x}", 6)),
            built: "2026-11-30T06:58:10Z".into(),
            prerelease: false,
            asset: DxmtReleaseAsset {
                id: 300,
                name: "dxmt-v0.80-builtin.tar.gz".into(),
                size: 18_681_669,
                sha256: Some(RELEASE_SHA.into()),
            },
            carries_d3d12: None,
        }]
    );
    let artifact = |sha256: &str, expired| DxmtRunArtifact {
        size: 1000,
        sha256: sha256.into(),
        expired,
        expires: "2027-02-28T06:58:10Z".into(),
    };
    let commit = |id: u64, arm64| DxmtCommitBuild {
        sha: format!("{id:040x}"),
        title: format!("change {id}"),
        date: "2026-11-30T06:58:10Z".into(),
        run_id: id,
        x86_64: artifact(DXMT_64, false),
        x86: artifact(DXMT_32, true),
        arm64,
        carries_d3d12: Some(true),
    };
    assert_eq!(
        builds.commits,
        vec![commit(7, Some(artifact(DXMT_ARM, false))), commit(6, None)]
    );
    assert_eq!(
        builds.intel_only,
        vec![IntelOnlyBuild {
            sha: format!("{:040x}", 6),
            run_id: 6,
            why: "DXMT's run has no clang-release-arm64ec-windows-cross".into(),
        }]
    );
    assert_eq!(builds.withheld.len(), 1);
    assert_eq!(builds.withheld[0].run_id, 8);
    assert_eq!(builds.withheld[0].sha, format!("{:040x}", 8));
    assert!(
        builds.withheld[0].why.contains("is not DXMT's"),
        "{}",
        builds.withheld[0].why
    );
    assert_eq!(
        builds.withheld_releases,
        vec![WithheldRelease {
            tag: "v0.81".into(),
            why: "it has no dxmt-v0.81.tar.gz or dxmt-v0.81-builtin.tar.gz".into(),
        }]
    );
}

#[test]
fn github_out_of_reach_is_a_failure_with_github_s_sentence() {
    let world = World::new();
    let github = Server::start(|_, _| answer(500, &[], b""));
    let error = dxmt_engine(&world, &github).list_dxmt_builds().unwrap_err();
    let EngineError::Failed { message } = error else {
        panic!("not Failed: {error:?}");
    };
    assert_eq!(
        message,
        core::GithubError::UnexpectedStatus {
            status: 500,
            at: "127.0.0.1/repos/3Shain/dxmt/releases".into()
        }
        .to_string()
    );
}

#[test]
fn a_build_swift_hands_back_is_the_one_the_engine_listed() {
    let world = World::new();
    let github = dxmt_github();
    let engine = dxmt_engine(&world, &github);
    let listed = engine.engine.list_dxmt_builds().unwrap();
    let swift = engine.list_dxmt_builds().unwrap();

    let release: core::DxmtBuild = DxmtBuild::Release {
        release: swift.releases[0].clone(),
    }
    .into();
    assert_eq!(
        release,
        core::DxmtBuild::Release(listed.releases[0].clone())
    );
    let commit: core::DxmtBuild = DxmtBuild::Commit {
        build: swift.commits[0].clone(),
    }
    .into();
    assert_eq!(commit, core::DxmtBuild::Commit(listed.commits[0].clone()));
}

// MARK: - DXMT install

#[test]
fn a_dxmt_job_report_crosses_whole() {
    let report = core::DxmtJobReport {
        runners: vec![core::DxmtRunnerResult {
            path: "/made/up/Yaagl OS".into(),
            name: "Yaagl OS".into(),
            kind: core::RunnerKind::Yaagl,
            outcome: core::TargetOutcome::Done,
            notes: vec!["Direct3D 12 was not put in.".into()],
            view: core::DxmtView {
                dir: "/made/up/Yaagl OS/dxmt".into(),
                source: core::DxmtSource::Cuvee {
                    build: "f0f9000".into(),
                },
                nvapi: core::NvapiIdentity::AsShipped {
                    why: "its card name is not there".into(),
                },
                d3d12: true,
                original_kept: true,
                arm64: Some(core::DxmtArmView {
                    nvapi: core::NvapiIdentity::Patched {
                        card: core::Card::Rtx4070,
                    },
                    d3d12: true,
                    crossover_s_own: true,
                }),
                dlls: vec![core::DllSignature {
                    label: "dxgi.dll".into(),
                    path: "/made/up/Yaagl OS/dxmt/dxgi.dll".into(),
                    state: core::SignatureState::Ours,
                }],
            },
        }],
        bottles: Vec::new(),
    };
    assert_eq!(
        DxmtJobReport::from(report),
        DxmtJobReport {
            runners: vec![DxmtRunnerResult {
                path: "/made/up/Yaagl OS".into(),
                name: "Yaagl OS".into(),
                kind: RunnerKind::Yaagl,
                outcome: TargetOutcome::Done,
                notes: vec!["Direct3D 12 was not put in.".into()],
                view: DxmtView {
                    dir: "/made/up/Yaagl OS/dxmt".into(),
                    source: DxmtSource::Cuvee {
                        build: "f0f9000".into()
                    },
                    nvapi: NvapiIdentity::AsShipped {
                        why: "its card name is not there".into()
                    },
                    d3d12: true,
                    original_kept: true,
                    arm64: Some(DxmtArmView {
                        nvapi: NvapiIdentity::Patched {
                            card: Card::Rtx4070
                        },
                        d3d12: true,
                        crossover_s_own: true,
                    }),
                    dlls: vec![DllSignature {
                        label: "dxgi.dll".into(),
                        path: "/made/up/Yaagl OS/dxmt/dxgi.dll".into(),
                        state: SignatureState::Ours,
                    }],
                },
            }],
            bottles: Vec::new(),
        }
    );
}

#[test]
fn a_dxmt_bottle_s_result_crosses_whole() {
    let note = "Took DXMT v0.80 from CrossOver; CrossOver Preview holds DXMT f0f9000.".to_owned();
    let switch = core::FileReport {
        label: "DXMT_ENABLE_NVEXT".into(),
        path: "/made/up/Bottles/DXMT/cxbottle.conf".into(),
        before: core::FileState::OwnValues {
            keys: vec!["DXMT_ENABLE_NVEXT".into()],
        },
        after: core::FileState::OwnValues {
            keys: vec!["DXMT_ENABLE_NVEXT".into()],
        },
        outcome: core::Outcome::Unchanged,
        note: Some("NVIDIA extension turned off in this bottle's settings".into()),
    };
    let report = core::DxmtJobReport {
        runners: Vec::new(),
        bottles: vec![core::DxmtBottleResult {
            path: "/made/up/Bottles/DXMT".into(),
            name: "DXMT".into(),
            outcome: core::TargetOutcome::Done,
            notes: vec![note.clone()],
            files: vec![switch.clone()],
        }],
    };
    assert_eq!(
        DxmtJobReport::from(report),
        DxmtJobReport {
            runners: Vec::new(),
            bottles: vec![DxmtBottleResult {
                path: "/made/up/Bottles/DXMT".into(),
                name: "DXMT".into(),
                outcome: TargetOutcome::Done,
                notes: vec![note],
                files: vec![FileReport::from(switch)],
            }],
        }
    );
}

#[test]
fn every_dxmt_source_and_nvapi_answer_crosses_unchanged() {
    let sources = [
        (core::DxmtSource::Vendor, DxmtSource::Vendor),
        (
            core::DxmtSource::Cuvee {
                build: "v0.80".into(),
            },
            DxmtSource::Cuvee {
                build: "v0.80".into(),
            },
        ),
        (core::DxmtSource::EarlierTool, DxmtSource::EarlierTool),
        (
            core::DxmtSource::Unrecognised { why: "odd".into() },
            DxmtSource::Unrecognised { why: "odd".into() },
        ),
        (core::DxmtSource::Missing, DxmtSource::Missing),
    ];
    for (core_source, expected) in sources {
        assert_eq!(DxmtSource::from(core_source), expected);
    }
    for card in core::Card::ALL {
        assert_eq!(
            NvapiIdentity::from(core::NvapiIdentity::Patched { card }),
            NvapiIdentity::Patched { card: card.into() }
        );
    }
    assert_eq!(
        NvapiIdentity::from(core::NvapiIdentity::NoCard),
        NvapiIdentity::NoCard
    );
}

/// A release the stand-in for GitHub would list, for jobs that must stop
/// before asking for it.
fn made_up_dxmt_release() -> DxmtBuild {
    DxmtBuild::Release {
        release: DxmtRelease {
            tag: "v0.80".into(),
            published: "2026-04-23T10:52:06Z".into(),
            commit: None,
            built: "2026-04-23T10:52:06Z".into(),
            prerelease: false,
            asset: DxmtReleaseAsset {
                id: 300,
                name: "dxmt-v0.80-builtin.tar.gz".into(),
                size: 18_681_669,
                sha256: Some(RELEASE_SHA.into()),
            },
            carries_d3d12: None,
        },
    }
}

#[test]
fn a_dxmt_install_naming_a_folder_that_is_no_bottle_asks_github_nothing() {
    let world = World::new().with_dxmt_folder();
    let github = dxmt_github();
    let error = dxmt_engine(&world, &github)
        .install_dxmt(
            Some(made_up_dxmt_release()),
            picked(vec![]),
            Some(DxmtBottles {
                source: text(&world.app()),
                bottles: vec![text(&world.home().join("CrossOverBottles/Steam"))],
            }),
            false,
            Arc::new(Heard::default()),
            CancelToken::new(),
        )
        .unwrap_err();
    assert!(matches!(error, EngineError::NotBottle { .. }), "{error:?}");
    assert!(github.seen().is_empty());
}

#[test]
fn a_dxmt_restore_naming_a_folder_that_is_no_bottle_says_so() {
    let world = World::new();
    let github = dxmt_github();
    let error = dxmt_engine(&world, &github)
        .restore_dxmt(
            vec![],
            vec![text(&world.home().join("CrossOverBottles/Steam"))],
            Arc::new(Heard::default()),
        )
        .unwrap_err();
    assert!(matches!(error, EngineError::NotBottle { .. }), "{error:?}");
}

#[test]
fn a_dxmt_restore_naming_nothing_is_nothing_named() {
    let world = World::new();
    let github = dxmt_github();
    let error = dxmt_engine(&world, &github)
        .restore_dxmt(vec![], vec![], Arc::new(Heard::default()))
        .unwrap_err();
    assert!(
        matches!(error, EngineError::NothingNamed { .. }),
        "{error:?}"
    );
}

#[test]
fn the_dxmt_view_of_a_folder_that_is_no_runner_says_so() {
    let world = World::new();
    let github = dxmt_github();
    let error = dxmt_engine(&world, &github)
        .dxmt_view(text(&world.home()))
        .unwrap_err();
    assert!(matches!(error, EngineError::NotRunner { .. }), "{error:?}");
}

#[test]
fn every_field_of_a_layer_report_crosses_unchanged() {
    let report = LayerReport::from(core::LayerReport {
        layer: core::Layer::Nvapi,
        backend: Some(core::Backend::Dxmt),
        source: Some(PathBuf::from("/Runner/lib/dxmt/x86_64-windows/nvapi64.dll")),
        card: Some("RTX 5090".into()),
        vendor_id: Some(0x10de),
        device_id: Some(0x2b85),
        driver: Some("999.99 (r999_99)".into()),
        why_unknown: None,
        verdict: core::Verdict::Other,
        short_of_card: Some("DXMT's NVAPI reports RTX 5090, not the RTX 4090.".into()),
        runner_wide: false,
        folders: Vec::new(),
        remedies: vec![
            core::Remedy::GpuIdentity,
            core::Remedy::BottleIdentity {
                bottle: PathBuf::from("/Bottles/Games"),
            },
            core::Remedy::Dxmt,
            core::Remedy::BottleDxmt {
                bottle: PathBuf::from("/Bottles/Games"),
            },
            core::Remedy::BottleGptk {
                bottle: PathBuf::from("/Bottles/Games"),
            },
            core::Remedy::Setting {
                setting: "D3DM_DEVICE_ID".into(),
                file: PathBuf::from("/Bottles/Games/cxbottle.conf"),
            },
            core::Remedy::Card {
                card: core::Card::Rtx4080,
            },
            core::Remedy::OtherDxmtBuild,
        ],
        left_as_is: Some("Cuvee leaves this nvapi64.dll as it is.".into()),
        mac_gpu: false,
        no_card: false,
        old_driver: true,
        tells: Some("RTX 5090".into()),
        unsupported: Some(core::Unsupported {
            file: "nvapi64.dll".into(),
            detail: "its card name is found 2 times".into(),
        }),
        named_games: Some(vec![core::NamedGame {
            exe: "Game.exe".into(),
            vendor: 0x106b,
            device: Some(0),
        }]),
        arch: Some(core::Arch::Arm),
    });
    assert_eq!(
        report,
        LayerReport {
            layer: Layer::Nvapi,
            backend: Some(Backend::Dxmt),
            source: Some("/Runner/lib/dxmt/x86_64-windows/nvapi64.dll".into()),
            card: Some("RTX 5090".into()),
            vendor_id: Some(0x10de),
            device_id: Some(0x2b85),
            driver: Some("999.99 (r999_99)".into()),
            why_unknown: None,
            verdict: Verdict::Other,
            short_of_card: Some("DXMT's NVAPI reports RTX 5090, not the RTX 4090.".into()),
            runner_wide: false,
            old_driver: true,
            folders: Vec::new(),
            remedies: vec![
                Remedy::GpuIdentity,
                Remedy::BottleIdentity {
                    bottle: "/Bottles/Games".into(),
                },
                Remedy::Dxmt,
                Remedy::BottleDxmt {
                    bottle: "/Bottles/Games".into(),
                },
                Remedy::BottleGptk {
                    bottle: "/Bottles/Games".into(),
                },
                Remedy::Setting {
                    setting: "D3DM_DEVICE_ID".into(),
                    file: "/Bottles/Games/cxbottle.conf".into(),
                },
                Remedy::Card {
                    card: Card::Rtx4080,
                },
                Remedy::OtherDxmtBuild,
            ],
            left_as_is: Some("Cuvee leaves this nvapi64.dll as it is.".into()),
            tells: Some("RTX 5090".into()),
            unsupported: Some(Unsupported {
                file: "nvapi64.dll".into(),
                detail: "its card name is found 2 times".into(),
            }),
            named_games: Some(vec![NamedGame {
                exe: "Game.exe".into(),
                vendor: 0x106b,
                device: Some(0),
            }]),
            arch: Some(Arch::Arm),
        }
    );
}

#[test]
fn every_verdict_crosses_as_itself() {
    for (core, ffi) in [
        (core::Verdict::Tells, Verdict::Tells),
        (core::Verdict::Other, Verdict::Other),
        (core::Verdict::Unread, Verdict::Unread),
        (core::Verdict::PerBottle, Verdict::PerBottle),
    ] {
        assert_eq!(Verdict::from(core), ffi);
    }
}

#[test]
fn an_unknown_layer_keeps_the_engine_s_sentence_and_every_layer_its_kind() {
    let why = "nvapi64.dll is not in the bottle, so games find no NVAPI.".to_owned();
    let seen = GamesSee::from(core::GamesSee {
        layers: [
            core::Layer::WineDevices,
            core::Layer::Dxgi,
            core::Layer::Nvapi,
        ]
        .into_iter()
        .map(|layer| core::LayerReport {
            layer,
            backend: None,
            source: None,
            card: None,
            vendor_id: None,
            device_id: None,
            driver: None,
            why_unknown: Some(why.clone()),
            verdict: core::Verdict::Unread,
            short_of_card: None,
            runner_wide: false,
            folders: Vec::new(),
            remedies: Vec::new(),
            left_as_is: None,
            mac_gpu: true,
            no_card: false,
            old_driver: false,
            tells: None,
            unsupported: None,
            named_games: None,
            arch: None,
        })
        .collect(),
    });
    let layers: Vec<Layer> = seen.layers.iter().map(|report| report.layer).collect();
    assert_eq!(layers, [Layer::WineDevices, Layer::Dxgi, Layer::Nvapi]);
    assert!(
        seen.layers
            .iter()
            .all(|report| report.why_unknown.as_ref() == Some(&why))
    );
}

#[test]
fn what_a_runner_tells_games_is_read_through_the_bridge() {
    let world = World::new();
    let seen = world
        .engine()
        .games_see(text(&world.app()), Card::Rtx5090)
        .unwrap();
    assert_eq!(
        seen.layers.first().map(|report| report.layer),
        Some(Layer::WineDevices),
        "{seen:?}"
    );
}

#[test]
fn what_a_bottle_tells_games_is_read_through_the_bridge() {
    let world = World::new();
    let seen = world
        .engine()
        .games_see_bottle(text(&world.bottle()), text(&world.app()), Card::Rtx5090)
        .unwrap();
    assert!(
        seen.layers
            .iter()
            .any(|report| report.layer == Layer::Dxgi && report.backend == Some(Backend::D3DMetal)),
        "{seen:?}"
    );
}

#[test]
fn games_see_of_what_is_no_runner_or_no_bottle_says_so() {
    let world = World::new();
    let elsewhere = text(&world.home());
    let engine = world.engine();
    assert!(
        matches!(
            engine.games_see(elsewhere.clone(), Card::Rtx5090),
            Err(EngineError::NotRunner { .. })
        ),
        "a folder that is no runner"
    );
    assert!(
        matches!(
            engine.games_see_bottle(elsewhere.clone(), text(&world.app()), Card::Rtx5090),
            Err(EngineError::NotBottle { .. })
        ),
        "a folder that is no bottle"
    );
    assert!(
        matches!(
            engine.games_see_bottle(text(&world.bottle()), elsewhere, Card::Rtx5090),
            Err(EngineError::NotRunner { .. })
        ),
        "a bottle under a folder that is no runner"
    );
}

/// Stands in for `ps` and `lsof`: no runner executable is running, and the
/// Windows processes given are.
/// Force Quit ends a process here: it leaves the list and is recorded, so
/// no test signals a real process.
struct WindowsProcesses {
    running: Mutex<Vec<core::WineProcess>>,
    quit: Arc<Mutex<Vec<u32>>>,
}

impl WindowsProcesses {
    fn new(running: Vec<core::WineProcess>) -> WindowsProcesses {
        WindowsProcesses {
            running: Mutex::new(running),
            quit: Arc::default(),
        }
    }
}

impl core::ProcessProbe for WindowsProcesses {
    fn executables(&self) -> Result<Vec<PathBuf>, String> {
        Ok(Vec::new())
    }

    fn wine_processes(&self) -> Result<Vec<core::WineProcess>, String> {
        Ok(self.running.lock().unwrap().clone())
    }

    fn force_quit(&self, pid: u32) -> Result<(), String> {
        self.running
            .lock()
            .unwrap()
            .retain(|process| process.pid != pid);
        self.quit.lock().unwrap().push(pid);
        Ok(())
    }

    /// Only the Windows processes run, so they are all that has files open.
    fn open_files(&self) -> Result<core::OpenFiles, String> {
        Ok(self
            .running
            .lock()
            .unwrap()
            .iter()
            .map(|process| (process.pid, process.files.clone()))
            .collect())
    }
}

/// An engine whose Windows processes are `running`.
fn engine_with_processes(world: &World, probe: WindowsProcesses) -> CuveeEngine {
    let mut paths = core::Paths::under_home(&world.home());
    paths.applications = vec![world.applications()];
    CuveeEngine {
        engine: core::Engine::new(paths).with_process_probe(Box::new(probe)),
    }
}

/// The ntdll.so of a CrossOver that is not on the disk.
fn gone_wine() -> PathBuf {
    PathBuf::from(
        "/Applications/Gone.app/Contents/SharedSupport/CrossOver/lib/wine/x86_64-unix/ntdll.so",
    )
}

fn leftover(world: &World, pid: u32) -> core::WineProcess {
    core::WineProcess {
        pid,
        name: "winedevice.exe".into(),
        path: r"C:\windows\system32\winedevice.exe".into(),
        files: vec![gone_wine(), world.bottle().join("drive_c/windows")],
    }
}

#[test]
fn a_windows_process_of_a_removed_wine_is_a_leftover_with_its_files() {
    let world = World::new();
    let gone = gone_wine();
    let working = world.bottle().join("drive_c/windows");
    let leftover = core::WineProcess {
        pid: 2535,
        name: "winedevice.exe".into(),
        path: r"C:\windows\system32\winedevice.exe".into(),
        files: vec![gone.clone(), working.clone()],
    };
    let unix = world
        .app()
        .join("Contents/SharedSupport/CrossOver/lib/wine/x86_64-unix");
    let installed = unix.join("ntdll.so");
    std::fs::create_dir_all(&unix).unwrap();
    std::fs::write(&installed, b"made up").unwrap();
    let of_a_runner = core::WineProcess {
        pid: 4242,
        name: "game.exe".into(),
        path: r"C:\Game\game.exe".into(),
        files: vec![installed],
    };
    let engine = engine_with_processes(&world, WindowsProcesses::new(vec![leftover, of_a_runner]));
    assert_eq!(
        engine.leftover_wine_processes(),
        vec![WineProcess {
            pid: 2535,
            name: "winedevice.exe".into(),
            files: vec![text(&gone), text(&working)],
        }]
    );
}

#[test]
fn a_dxmt_install_of_a_bottle_alone_needs_no_build_and_reports_the_bottle() {
    let world = World::new().with_dxmt_folder();
    let github = dxmt_github();
    let report = dxmt_engine(&world, &github)
        .install_dxmt(
            None,
            picked(vec![]),
            Some(DxmtBottles {
                source: text(&world.app()),
                bottles: vec![text(&world.bottle())],
            }),
            false,
            Arc::new(Heard::default()),
            CancelToken::new(),
        )
        .unwrap();
    assert!(report.runners.is_empty());
    let paths: Vec<&str> = report.bottles.iter().map(|b| b.path.as_str()).collect();
    assert_eq!(paths, [text(&world.bottle())]);
    assert!(github.seen().is_empty());
}

#[test]
fn a_dxmt_build_handed_in_reaches_the_engine() {
    let world = World::new().with_yaagl();
    let github = dxmt_github();
    let result = dxmt_engine(&world, &github).install_dxmt(
        Some(made_up_dxmt_release()),
        picked(vec![text(&world.yaagl())]),
        None,
        false,
        Arc::new(Heard::default()),
        CancelToken::new(),
    );
    // The made-up engine has no key store, so the job stops there: past
    // the point where a missing build would have stopped it.
    match result {
        Err(EngineError::Failed { message }) => {
            assert!(!message.contains("No DXMT build"), "{message}");
            assert!(message.contains("signing key"), "{message}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn force_quit_ends_a_leftover_and_says_so_with_the_engine_s_sentence() {
    let world = World::new();
    let probe = WindowsProcesses::new(vec![leftover(&world, 2535)]);
    let quit = probe.quit.clone();
    let engine = engine_with_processes(&world, probe);
    assert_eq!(
        engine.force_quit_leftovers(vec![2535, 404]),
        vec![
            QuitResult {
                pid: 2535,
                name: Some("winedevice.exe".into()),
                outcome: QuitOutcome::Quit,
                message: "winedevice.exe (pid 2535) has ended.".into(),
            },
            QuitResult {
                pid: 404,
                name: None,
                outcome: QuitOutcome::Gone,
                message: "pid 404 had already ended.".into(),
            },
        ]
    );
    assert_eq!(*quit.lock().unwrap(), [2535]);
}

#[test]
fn every_force_quit_outcome_crosses_unchanged() {
    let why = "winedevice.exe (pid 2535) is still running after Force Quit.".to_owned();
    let outcomes = [
        (core::QuitOutcome::Quit, QuitOutcome::Quit),
        (core::QuitOutcome::Gone, QuitOutcome::Gone),
        (core::QuitOutcome::NotLeftover, QuitOutcome::NotLeftover),
        (
            core::QuitOutcome::Failed { why: why.clone() },
            QuitOutcome::Failed { why: why.clone() },
        ),
        (
            core::QuitOutcome::LeftRunning { why: why.clone() },
            QuitOutcome::LeftRunning { why },
        ),
    ];
    for (core, bridged) in outcomes {
        assert_eq!(QuitOutcome::from(core), bridged);
    }
}

/// Each runner named with the card CrossOver reported before a card could
/// be picked.
fn picked(runners: Vec<String>) -> Vec<RunnerCard> {
    runners
        .into_iter()
        .map(|runner| RunnerCard {
            runner,
            card: Card::Rtx5090,
        })
        .collect()
}

#[test]
fn the_downloads_kept_are_sized_and_cleared_through_the_engine() {
    let world = World::new();
    let engine = world.engine();
    assert_eq!(engine.kept_downloads_size().unwrap(), 0);
    let entry = world
        .home()
        .join("Library/Application Support/Cuvee/Downloads/Kept/DXMT/v0.80-0123456789ab");
    fs::create_dir_all(&entry).unwrap();
    fs::write(entry.join("dxmt-v0.80-builtin.tar.gz"), [0; 300]).unwrap();
    fs::write(entry.join("record"), [0; 20]).unwrap();
    assert_eq!(engine.kept_downloads_size().unwrap(), 320);
    assert_eq!(engine.clear_kept_downloads().unwrap(), 320);
    assert_eq!(engine.kept_downloads_size().unwrap(), 0);
    assert!(!entry.exists());
}

/// Writes a kept entry under `kind` named `name` holding `file` with
/// `data`, and its record, as the engine keeps one.
fn kept_entry(world: &World, kind: &str, name: &str, file: &str, data: &[u8]) -> PathBuf {
    let entry = world
        .home()
        .join("Library/Application Support/Cuvee/Downloads/Kept")
        .join(kind)
        .join(name);
    fs::create_dir_all(&entry).unwrap();
    fs::write(entry.join(file), data).unwrap();
    fs::write(
        entry.join("record"),
        format!("{RELEASE_SHA}  {}  {file}\n", data.len()),
    )
    .unwrap();
    entry
}

#[test]
fn whether_a_download_is_kept_is_asked_through_the_engine() {
    let world = World::new();
    let engine = world.engine();
    let release = made_up_release();
    let DxmtBuild::Release { release: mut dxmt } = made_up_dxmt_release() else {
        unreachable!("made_up_dxmt_release is a release")
    };
    dxmt.asset.size = 7;
    let build = DxmtBuild::Release { release: dxmt };
    assert!(!engine.is_gptk_kept(release.clone()).unwrap());
    assert!(!engine.is_dxmt_kept(build.clone()));

    kept_entry(&world, "GPTK", "made_up", "GPTK.dmg", b"image");
    kept_entry(
        &world,
        "DXMT",
        &format!("v0.80-{}", &RELEASE_SHA[..12]),
        "dxmt-v0.80-builtin.tar.gz",
        b"archive",
    );
    assert!(engine.is_gptk_kept(release).unwrap());
    assert!(engine.is_dxmt_kept(build));
}

#[test]
fn running_tells_each_runner_in_use_and_none_for_one_gone() {
    let world = World::new();
    let game = core::WineProcess {
        pid: 4242,
        name: "game.exe".into(),
        path: r"C:\Game\game.exe".into(),
        files: vec![world.app().join("Contents/SharedSupport/CrossOver/lib")],
    };
    let engine = engine_with_processes(&world, WindowsProcesses::new(vec![game]));
    let gone = text(&world.app().with_file_name("Gone.app"));
    let read = engine.running(vec![text(&world.app()), gone.clone()]);
    let kinds: Vec<_> = read
        .iter()
        .map(|r| {
            (
                r.path.clone(),
                r.blockers
                    .as_ref()
                    .map(|b| b.iter().map(|b| b.kind).collect::<Vec<_>>()),
            )
        })
        .collect();
    assert_eq!(
        kinds,
        vec![
            (text(&world.app()), Some(vec![BlockerKind::Running])),
            (gone, None),
        ]
    );
}

/// A crash handler of `game` left running on the world's CrossOver, and
/// an engine seeing it with `caches` as the cache folder.
fn left_handler(world: &World, caches: &Path, game: &str) -> CuveeEngine {
    let handler = core::WineProcess {
        pid: 4243,
        name: "crashpad_handler.exe".into(),
        path: r"C:\Game\crashpad_handler.exe".into(),
        files: vec![
            world.app().join("Contents/SharedSupport/CrossOver/lib"),
            caches
                .join("d3dm")
                .join(game)
                .join("shaders.cache/libraries.data"),
        ],
    };
    let mut paths = core::Paths::under_home(&world.home());
    paths.applications = vec![world.applications()];
    paths.caches = Some(caches.to_path_buf());
    CuveeEngine {
        engine: core::Engine::new(paths)
            .with_process_probe(Box::new(WindowsProcesses::new(vec![handler]))),
    }
}

#[test]
fn a_handler_left_running_crosses_and_is_force_quit_by_what_was_listed() {
    let world = World::new();
    let caches = world.home().join("caches");
    let engine = left_handler(&world, &caches, "Game.exe");
    let read = engine.running(vec![text(&world.app())]);
    let handler = LeftHandler {
        pid: 4243,
        name: "crashpad_handler.exe".into(),
        game: "Game.exe".into(),
    };
    assert_eq!(read[0].handlers, [handler]);
    assert!(read[0].only_handlers);
    assert_eq!(
        engine.force_quit_handlers(text(&world.app()), read[0].handlers.clone()),
        vec![QuitResult {
            pid: 4243,
            name: Some("crashpad_handler.exe".into()),
            outcome: QuitOutcome::Quit,
            message: "crashpad_handler.exe (pid 4243) has ended.".into(),
        }]
    );
}

#[test]
fn a_handler_no_longer_as_listed_is_left_running_with_the_engine_s_sentence() {
    let world = World::new();
    let caches = world.home().join("caches");
    let engine = left_handler(&world, &caches, "Other.exe");
    let why = "crashpad_handler.exe (pid 4243) was left running: it is no longer the crash handler of Game.exe that was listed.";
    assert_eq!(
        engine.force_quit_handlers(
            text(&world.app()),
            vec![LeftHandler {
                pid: 4243,
                name: "crashpad_handler.exe".into(),
                game: "Game.exe".into(),
            }]
        ),
        vec![QuitResult {
            pid: 4243,
            name: Some("crashpad_handler.exe".into()),
            outcome: QuitOutcome::LeftRunning { why: why.into() },
            message: why.into(),
        }]
    );
}

#[test]
fn places_are_the_folders_the_engine_reads() {
    let world = World::new();
    let engine = engine_with_processes(&world, WindowsProcesses::new(Vec::new()));
    let support = world.home().join("Library/Application Support");
    assert_eq!(
        engine.places(),
        Places {
            applications: vec![text(&world.applications())],
            // Outside home, where an engine for tests looks, it reads as it is.
            applications_shown: vec![text(&world.applications())],
            application_support: text(&support),
            application_support_shown: "~/Library/Application Support".into(),
            bottle_dir: text(&support.join("CrossOver/Bottles")),
            keep_root: text(&support.join("Cuvee")),
            crossover_preferences: text(
                &world
                    .home()
                    .join("Library/Preferences/com.codeweavers.CrossOver.plist")
            ),
        }
    );
    // An engine for tests never asks the Mac where CrossOver's bottles are.
    assert!(!engine.reread_bottle_dir());
}

#[test]
fn a_bottle_folder_moved_in_crossover_shows_in_the_places() {
    use std::os::unix::fs::PermissionsExt;
    let world = World::new();
    // A stand-in for `defaults` that says CrossOver keeps its bottles in
    // ~/Games.
    let defaults = world.home().join("defaults");
    fs::write(&defaults, "#!/bin/sh\necho '~/Games'\n").unwrap();
    fs::set_permissions(&defaults, fs::Permissions::from_mode(0o755)).unwrap();
    let mut paths = core::Paths::under_home(&world.home());
    paths.defaults = Some(defaults);
    let engine = CuveeEngine {
        engine: core::Engine::new(paths),
    };
    assert!(engine.reread_bottle_dir());
    assert_eq!(
        engine.places().bottle_dir,
        text(&world.home().join("Games"))
    );
    assert!(!engine.reread_bottle_dir(), "unchanged");
}

#[test]
fn a_driver_crosses_in_the_form_the_window_shows() {
    assert_eq!(crate::shown_driver("32.0.16.2124".into()), "621.24");
}

#[test]
fn gptk_versions_are_ordered_as_the_engine_orders_the_listing() {
    use crate::VersionOrder::{Newer, Older};
    for (installed, chosen, order) in [
        ("4.0 beta 3", "4.0 beta 4", Some(Older)),
        ("4.0", "4.0 beta 4", Some(Newer)),
        ("4.0", "4.0.0", None),
        ("4.0b3", "4.0 beta 4", None),
        ("4.0 beta 3", "4.0b4", None),
    ] {
        let found = crate::gptk_version_order(installed.into(), chosen.into());
        assert_eq!(found, order, "{installed} beside {chosen}");
    }
}

/// Asks a run of this test binary to build a sample disk: the scenario, a
/// line break, and the folder to build it in.
const BUILD_DISK: &str = "CUVEE_TEST_BUILD_DISK";

/// The disk of `scenario`, built among the sample disks under a name of its
/// own, and that name: what `--sample=` would take. It is built in a
/// process of its own, as `xtask sample-disk` builds one: building confines
/// its process to the disk, and the engine under test copies it beside.
fn sample_disk(scenario: &str) -> (tempfile::TempDir, String) {
    let dir = cuvee_core::testing::sample_tempdir();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "tests::builds_a_sample_disk_when_asked",
            "--nocapture",
        ])
        .env(BUILD_DISK, format!("{scenario}\n{}", dir.path().display()))
        .status()
        .unwrap();
    assert!(status.success(), "the {scenario} disk was not built");
    let name = dir.path().file_name().unwrap().to_str().unwrap().to_owned();
    (dir, name)
}

/// Builds the disk [`BUILD_DISK`] asks for, in the process [`sample_disk`]
/// runs; any other run has nothing to do.
#[test]
fn builds_a_sample_disk_when_asked() {
    let Ok(asked) = std::env::var(BUILD_DISK) else {
        return;
    };
    let (scenario, dir) = asked.split_once('\n').unwrap();
    cuvee_core::testing::sample::build(scenario, std::path::Path::new(dir)).unwrap();
}

#[test]
fn a_sample_engine_reads_the_disk_of_its_scenario() {
    let (_dir, name) = sample_disk("typical");
    let engine = CuveeEngine::sample(name).unwrap();
    let names: Vec<String> = engine.runners().into_iter().map(|r| r.name).collect();
    assert!(names.iter().any(|n| n == "CrossOver Preview"), "{names:?}");
    let pids: Vec<u32> = engine
        .leftover_wine_processes()
        .into_iter()
        .map(|p| p.pid)
        .collect();
    assert!(
        !pids.is_empty() && pids.iter().all(|pid| *pid > 99_999),
        "{pids:?}"
    );
}

#[test]
fn a_sample_engine_reads_what_the_disk_s_build_kept_for_its_bottles() {
    // The build kept each bottle's copies, which CrossOver then put back;
    // the launch runs on a copy of the disk elsewhere and still finds them.
    let (_dir, name) = sample_disk("putBack");
    let engine = CuveeEngine::sample(name).unwrap();
    let put_back: Vec<String> = engine
        .bottles()
        .unwrap()
        .into_iter()
        .filter(|b| b.mirrored_dlls.iter().any(|dll| dll.crossover_put_back))
        .map(|b| b.name)
        .collect();
    assert_eq!(put_back.len(), 2, "{put_back:?}");
}

#[test]
fn a_sample_engine_of_a_scenario_with_no_disk_is_refused() {
    let Err(error) = CuveeEngine::sample("noDiskWasBuiltForThis".into()) else {
        panic!("an engine started with no disk");
    };
    assert!(
        matches!(&error, EngineError::Failed { message } if message.contains("is not a sample disk")),
        "{error:?}"
    );
}

#[test]
fn a_sample_engine_opens_and_quits_its_runners() {
    let (_dir, name) = sample_disk("typical");
    let engine = CuveeEngine::sample(name).unwrap();
    let preview = engine
        .runners()
        .into_iter()
        .find(|r| r.name == "CrossOver Preview")
        .unwrap()
        .path;
    engine.set_sample_running(preview.clone(), true).unwrap();
    let read = engine.running(vec![preview.clone()]);
    assert!(
        matches!(read[0].blockers.as_deref(), Some([b]) if b.kind == BlockerKind::Running),
        "{read:?}"
    );
    engine.set_sample_running(preview.clone(), false).unwrap();
    assert_eq!(engine.running(vec![preview])[0].blockers, Some(Vec::new()));
}

#[test]
fn a_sample_engine_installs_a_main_build_the_disk_serves() {
    let (_dir, name) = sample_disk("fresh");
    let engine = CuveeEngine::sample(name).unwrap();
    let newest = engine.list_dxmt_builds().unwrap().commits.remove(0);
    let short = newest.sha[..7].to_owned();
    let preview = engine
        .runners()
        .into_iter()
        .find(|r| r.name == "CrossOver Preview")
        .unwrap()
        .path;
    let report = engine
        .install_dxmt(
            Some(DxmtBuild::Commit { build: newest }),
            vec![RunnerCard {
                runner: preview.clone(),
                card: Card::Rtx4090,
            }],
            None,
            false,
            Arc::new(Heard::default()),
            CancelToken::new(),
        )
        .unwrap();
    assert!(
        matches!(report.runners.as_slice(), [r] if matches!(r.outcome, TargetOutcome::Done)),
        "{report:?}"
    );
    assert!(
        matches!(engine.dxmt_view(preview).unwrap().source, DxmtSource::Cuvee { build } if build == short),
        "{report:?}"
    );
}

#[test]
fn only_a_sample_engine_opens_runners() {
    let world = World::new();
    let error = world
        .engine()
        .set_sample_running(text(&world.applications().join("CrossOver.app")), true)
        .unwrap_err();
    assert!(
        matches!(&error, EngineError::Failed { message } if message.contains("only Cuvee running on a sample disk")),
        "{error:?}"
    );
}

#[test]
fn a_d3dmetal_library_that_does_nothing_reaches_the_app_as_such() {
    let (_dir, name) = sample_disk("frameGenerationNoRelease");
    let engine = CuveeEngine::sample(name).unwrap();
    assert!(!engine.d3dmetal_library_works());
}

#[test]
fn a_sample_engine_shows_its_places_as_a_mac_s_and_takes_picks_on_its_disk_alone() {
    let (_dir, name) = sample_disk("fresh");
    let engine = CuveeEngine::sample(name).unwrap();
    assert!(engine.d3dmetal_library_works());
    let places = engine.places();
    assert_eq!(places.applications_shown, ["/Applications"]);
    assert_eq!(
        places.application_support_shown,
        "~/Library/Application Support"
    );
    let preview = engine
        .runners()
        .into_iter()
        .find(|r| r.name == "CrossOver Preview")
        .unwrap()
        .path;
    assert_eq!(engine.check_pick(preview), Ok(()));
    let elsewhere = tempdir();
    let error = engine
        .check_pick(elsewhere.path().display().to_string())
        .unwrap_err();
    assert!(
        matches!(&error, EngineError::Failed { message } if message.contains("is not on the sample disk")),
        "{error}"
    );
}

#[test]
fn a_sample_engine_checks_a_gptk_install_as_its_engine_does() {
    let (_dir, name) = sample_disk("typical");
    let engine = CuveeEngine::sample(name).unwrap();
    let preview = engine
        .runners()
        .into_iter()
        .find(|r| r.name == "CrossOver Preview")
        .unwrap()
        .path;
    let bottles: Vec<String> = ["D3DMetal", "DXMT"]
        .iter()
        .map(|name| {
            engine
                .bottles()
                .unwrap()
                .into_iter()
                .find(|b| b.name == *name)
                .unwrap()
                .path
        })
        .collect();
    // The disk's made-up Wine leftovers run from the D3DMetal bottle, so
    // a run would not start on it.
    let blocked = engine.check_gptk(vec![preview.clone()], bottles.clone(), None);
    assert!(
        matches!(&blocked, Err(EngineError::Blocked { blockers, .. })
            if blockers.iter().all(|b| b.kind == BlockerKind::Running && b.path == bottles[0])),
        "{blocked:?}"
    );
    let checked = engine
        .check_gptk(vec![preview], vec![bottles[1].clone()], None)
        .unwrap();
    assert_eq!(checked.len(), 1);
    assert!(
        checked[0]
            .as_deref()
            .is_some_and(|r| r.contains("runs games with DXMT")),
        "{checked:?}"
    );
    assert!(matches!(
        engine.check_gptk(Vec::new(), Vec::new(), None),
        Err(EngineError::NothingNamed { .. })
    ));
}

#[test]
fn gptk_s_words_are_the_engine_s() {
    use cuvee_core::gptk_words as words;
    assert_eq!(
        crate::gptk_words(),
        crate::GptkWords {
            keychain_step: words::KEYCHAIN_STEP.into(),
            downloading: words::DOWNLOADING.into(),
            checking: words::CHECKING.into(),
            done: words::DONE.into(),
            cancelled_before_install: words::CANCELLED_BEFORE_INSTALL.into(),
            cancelled_before_bottle: words::CANCELLED_BEFORE_BOTTLE.into(),
            cancelled: "Cancelled. Nothing was changed.".into(),
        }
    );
    let named = |x: &str| x.to_owned();
    assert_eq!(
        crate::gptk_install_into_first(named("X")),
        words::install_into_first("X")
    );
    assert_eq!(
        crate::gptk_installing_into(named("X")),
        words::installing_into("X")
    );
    assert_eq!(
        crate::gptk_putting_into(named("B")),
        words::putting_into("B")
    );
    assert_eq!(
        crate::gptk_putting_back_in(named("X")),
        words::putting_back_in("X")
    );
    assert_eq!(
        crate::gptk_putting_back_into(named("B")),
        words::putting_back_into("B")
    );
    assert_eq!(
        crate::gptk_reusing_kept(named("4.0")),
        words::reusing_kept("4.0")
    );
    assert_eq!(
        crate::gptk_licence_not_agreed_sentence(named("4.0")),
        core::Error::LicenceNotAgreed {
            version: "4.0".into()
        }
        .to_string()
    );
    assert_eq!(
        crate::gptk_crossover_line(named("X"), named("done")),
        words::crossover_line("X", "done")
    );
    assert_eq!(
        crate::gptk_bottle_line(named("B"), named("done")),
        words::bottle_line("B", "done")
    );
    assert_eq!(
        crate::gptk_left_alone(named("why")),
        words::left_alone("why")
    );
}

#[test]
fn dxmt_s_nvapi_as_shipped_is_said_with_the_engine_s_reason() {
    assert_eq!(crate::nvapi_as_shipped_why(), cuvee_core::NVAPI_AS_SHIPPED);
}

/// What the engine logs of a bottle its GPU identity job left alone.
#[test]
fn a_bottle_left_out_is_logged_in_the_engine_s_words() {
    assert_eq!(
        crate::bottle_left_alone("Games".into(), "DXVK has no GPU identity setting".into()),
        "Bottle Games: left alone: DXVK has no GPU identity setting"
    );
}

#[test]
fn a_backend_s_key_reads_as_the_engine_names_it() {
    assert_eq!(crate::backend_title("dxvk".into()), "DXVK");
    assert_eq!(crate::backend_title("made-up".into()), "made-up");
}

#[test]
fn the_sample_s_outside_world_speaks_the_engine_s_sentences() {
    assert_eq!(
        crate::needs_app_management_sentence("/A/CrossOver Preview.app".into()),
        "Cuvee needs App Management to change CrossOver Preview. Turn Cuvee on in System Settings › Privacy & Security › App Management, then check again."
    );
    assert_eq!(
        crate::io_failure_sentence("/A".into(), 1),
        "could not read or write /A: Operation not permitted (os error 1)"
    );
    assert_eq!(
        crate::apple_sentences(),
        crate::AppleSentences {
            not_entitled: cuvee_core::AppleError::NotEntitled.to_string(),
            none_listed: cuvee_core::AppleError::NoGptkListed.to_string(),
        }
    );
    assert_eq!(
        crate::apple_listing_not_json_sentence(200, Some("text/html".into())),
        cuvee_core::AppleError::listing_not_json(200, Some("text/html".into())).to_string()
    );
    assert_eq!(
        crate::apple_listing_with_file_sentence("N".into(), "/p.zip".into()),
        cuvee_core::AppleError::listing_with_file("N".into(), "/p.zip".into()).to_string()
    );
}

#[test]
fn hiding_wineloader_in_yaagl_is_refused_before_the_listener_hears_anything() {
    let world = World::new().with_yaagl();
    let heard = Arc::new(Heard::default());
    let result = world
        .engine()
        .set_wineloader_hidden(text(&world.yaagl()), true, heard.clone());
    assert!(
        matches!(&result, Err(EngineError::NotRunner { message, .. }) if message.contains("CrossOver only")),
        "{result:?}"
    );
    assert!(heard.steps.lock().unwrap().is_empty());
    assert!(heard.finished.lock().unwrap().is_empty());
}

#[test]
fn starting_launcher_apps_with_variables_in_yaagl_is_refused_before_the_listener_hears_anything() {
    let world = World::new().with_yaagl();
    let heard = Arc::new(Heard::default());
    let result = world
        .engine()
        .set_launcher_env(text(&world.yaagl()), true, heard.clone());
    assert!(
        matches!(&result, Err(EngineError::NotRunner { message, .. }) if message.contains("CrossOver only")),
        "{result:?}"
    );
    assert!(heard.steps.lock().unwrap().is_empty());
    assert!(heard.finished.lock().unwrap().is_empty());
}

#[test]
fn filling_in_cpu_features_in_yaagl_is_refused_before_the_listener_hears_anything() {
    let world = World::new().with_yaagl();
    let heard = Arc::new(Heard::default());
    let result = world
        .engine()
        .set_cpu_features(text(&world.yaagl()), true, heard.clone());
    assert!(
        matches!(&result, Err(EngineError::NotRunner { message, .. }) if message.contains("CrossOver only")),
        "{result:?}"
    );
    assert!(heard.steps.lock().unwrap().is_empty());
    assert!(heard.finished.lock().unwrap().is_empty());
}

#[test]
fn fixing_videos_in_yaagl_is_refused_before_the_listener_hears_anything() {
    let world = World::new().with_yaagl();
    let heard = Arc::new(Heard::default());
    let result = world
        .engine()
        .set_video_decoder(text(&world.yaagl()), true, heard.clone());
    assert!(
        matches!(&result, Err(EngineError::NotRunner { message, .. }) if message.contains("CrossOver only")),
        "{result:?}"
    );
    assert!(heard.steps.lock().unwrap().is_empty());
    assert!(heard.finished.lock().unwrap().is_empty());
}

#[test]
fn keeping_more_shaders_in_yaagl_is_refused_before_the_listener_hears_anything() {
    let world = World::new().with_yaagl();
    for size in [Some(crate::shader_cache_default_mib()), None] {
        let heard = Arc::new(Heard::default());
        let result = world
            .engine()
            .set_shader_cache(text(&world.yaagl()), size, heard.clone());
        assert!(
            matches!(&result, Err(EngineError::NotRunner { message, .. }) if message.contains("CrossOver only")),
            "{result:?}"
        );
        assert!(heard.steps.lock().unwrap().is_empty());
        assert!(heard.finished.lock().unwrap().is_empty());
    }
}

#[test]
fn the_sizes_offered_are_taken_and_any_other_is_refused_by_name() {
    assert_eq!(crate::shader_cache_sizes_mib(), [5120, 10240, 20480]);
    assert_eq!(crate::shader_cache_default_mib(), 10240);
    let world = World::new();
    let heard = Arc::new(Heard::default());
    let result = world
        .engine()
        .set_shader_cache(text(&world.app()), Some(7000), heard.clone());
    let message = result.unwrap_err().to_string();
    assert!(message.contains("7000"), "{message}");
    assert!(heard.steps.lock().unwrap().is_empty());
}

#[test]
fn whom_the_shader_switch_covers_crosses_as_it_is() {
    use ::cuvee_core::ShaderCacheLeftOut as Why;
    let reason = || "why".to_owned();
    let left_out = |why| ShaderCacheCover::LeftOut { why };
    let cases = [
        (core::ShaderCacheCover::Covered, ShaderCacheCover::Covered),
        (core::ShaderCacheCover::Absent, ShaderCacheCover::Absent),
        (
            core::ShaderCacheCover::LeftOut(Why::NoRoom),
            left_out(ShaderCacheLeftOut::NoRoom),
        ),
        (
            core::ShaderCacheCover::LeftOut(Why::UnknownFile {
                file: "cv".into(),
                reason: reason(),
            }),
            left_out(ShaderCacheLeftOut::UnknownFile {
                file: "cv".into(),
                reason: reason(),
            }),
        ),
        (
            core::ShaderCacheCover::LeftOut(Why::LimitNotFound { reason: reason() }),
            left_out(ShaderCacheLeftOut::LimitNotFound { reason: reason() }),
        ),
        (
            core::ShaderCacheCover::LeftOut(Why::NotChecked { reason: reason() }),
            left_out(ShaderCacheLeftOut::NotChecked { reason: reason() }),
        ),
    ];
    for (cover, crossed) in cases {
        let view = core::ShaderCacheView {
            report: core::Report {
                files: vec![],
                summary: core::Summary::Patched,
            },
            size: Some(core::ShaderCacheSize::Gb20),
            intel: cover,
            arm: core::ShaderCacheCover::Absent,
            free_bytes: Some(8),
        };
        let shaders = ShaderCache::from(view);
        assert_eq!(shaders.intel, crossed);
        assert_eq!(shaders.arm, ShaderCacheCover::Absent);
        assert_eq!(shaders.size_mib, Some(20480));
        assert_eq!(shaders.free_bytes, Some(8));
    }
}

#[test]
fn fixing_ray_tracing_in_yaagl_is_refused_before_the_listener_hears_anything() {
    let world = World::new().with_yaagl();
    for on in [true, false] {
        let heard = Arc::new(Heard::default());
        let result = world
            .engine()
            .set_ray_tracing(text(&world.yaagl()), on, heard.clone());
        assert!(
            matches!(&result, Err(EngineError::NotRunner { message, .. }) if message.contains("CrossOver only")),
            "{result:?}"
        );
        assert!(heard.steps.lock().unwrap().is_empty());
        assert!(heard.finished.lock().unwrap().is_empty());
    }
}

#[test]
fn whom_the_ray_tracing_switch_covers_crosses_as_it_is() {
    use ::cuvee_core::FrontLeftOut as Why;
    let file = || "D3DMetal".to_owned();
    let reason = || "why".to_owned();
    let left_out = |why| FrontCover::LeftOut { why };
    let cases = [
        (core::FrontCover::Covered, FrontCover::Covered),
        (core::FrontCover::Absent, FrontCover::Absent),
        (
            core::FrontCover::LeftOut(Why::NoRoom),
            left_out(FrontLeftOut::NoRoom),
        ),
        (
            core::FrontCover::LeftOut(Why::UnknownFile {
                file: file(),
                reason: reason(),
            }),
            left_out(FrontLeftOut::UnknownFile {
                file: file(),
                reason: reason(),
            }),
        ),
        (
            core::FrontCover::LeftOut(Why::NoD3dMetal),
            left_out(FrontLeftOut::NoD3dMetal),
        ),
        (
            core::FrontCover::LeftOut(Why::TooOld),
            left_out(FrontLeftOut::TooOld),
        ),
        (
            core::FrontCover::LeftOut(Why::UnknownD3dMetal {
                file: file(),
                reason: reason(),
            }),
            left_out(FrontLeftOut::UnknownD3dMetal {
                file: file(),
                reason: reason(),
            }),
        ),
    ];
    for (cover, crossed) in cases {
        let view = |intel, arm| core::FrontView {
            report: core::Report {
                files: vec![],
                summary: core::Summary::Patched,
            },
            intel,
            arm,
        };
        let absent = || core::FrontCover::Absent;
        let fix = RayTracing::from(view(cover.clone(), absent()));
        assert_eq!((fix.intel, fix.arm), (crossed.clone(), FrontCover::Absent));
        let fix = RayTracing::from(view(absent(), cover));
        assert_eq!((fix.intel, fix.arm), (FrontCover::Absent, crossed));
        assert_eq!(fix.report.summary, PatchSummary::Patched);
    }
}

#[test]
fn a_part_of_the_app_is_found_in_its_contents_only_when_there() {
    for place in [
        crate::INTEL_LIBRARY,
        crate::ARM_LIBRARY,
        crate::D3DMETAL_LIBRARY,
        crate::METAL_CHECK,
        crate::GST_PLUGIN,
    ] {
        let dir = tempdir();
        let exe = dir.path().join("Cuvee.app/Contents/MacOS/Cuvee");
        assert_eq!(crate::bundled(&exe, place), None);
        let part = dir.path().join("Cuvee.app/Contents").join(place);
        std::fs::create_dir_all(part.parent().unwrap()).unwrap();
        std::fs::write(&part, b"part").unwrap();
        assert_eq!(crate::bundled(&exe, place), Some(part));
        // A folder by that name is no part.
        let other = dir.path().join("Other.app/Contents").join(place);
        std::fs::create_dir_all(&other).unwrap();
        assert_eq!(
            crate::bundled(&dir.path().join("Other.app/Contents/MacOS/Other"), place),
            None
        );
    }
}

#[test]
fn each_way_a_build_stands_with_its_licence_crosses_as_it_is() {
    let rtf = b"{\\rtf1\\ansi A made-up licence.\\par}".to_vec();
    let cases = [
        (core::GptkLicence::NotKept, GptkLicence::NotKept),
        (core::GptkLicence::Unlicensed, GptkLicence::Unlicensed),
        (core::GptkLicence::Agreed, GptkLicence::Agreed),
        (
            core::GptkLicence::Asks {
                build: "0f".repeat(32),
                licence: core::Licence { rtf: rtf.clone() },
            },
            GptkLicence::Asks {
                build: "0f".repeat(32),
                rtf,
            },
        ),
    ];
    for (engine, app) in cases {
        assert_eq!(GptkLicence::from(engine), app);
    }
}

#[test]
fn a_licence_not_agreed_to_or_unreadable_reaches_the_app_as_its_own_case() {
    let not_agreed = core::Error::LicenceNotAgreed {
        version: "4.0 beta 4".into(),
    };
    let message = not_agreed.to_string();
    assert_eq!(
        EngineError::from(not_agreed),
        EngineError::GptkLicenceNotAgreed {
            version: "4.0 beta 4".into(),
            message,
        }
    );
    let path = PathBuf::from("/made/up/GPTK.dmg");
    let error = core::Error::Udif(core::UdifError::Licence {
        path: path.clone(),
        why: "made-up reason".into(),
    });
    let message = error.to_string();
    assert_eq!(
        EngineError::from(error),
        EngineError::GptkLicenceUnreadable { message }
    );
    // A file that is no disk image, or could not be read, is a failure
    // like any other: there is no licence to ask about.
    for failed in [
        core::UdifError::NotImage {
            path: path.clone(),
            why: "made-up reason".into(),
        },
        core::UdifError::Io {
            path,
            source: std::io::Error::other("made-up reason"),
        },
    ] {
        let error = core::Error::Udif(failed);
        let message = error.to_string();
        assert_eq!(EngineError::from(error), EngineError::Failed { message });
    }
}

#[test]
fn a_release_never_downloaded_has_no_licence_known_and_a_cancelled_fetch_asks_apple_nothing() {
    let world = World::new();
    let apple = unreachable_apple();
    let engine = world.gptk_engine(Arc::new(Keys::default()), &apple);
    assert_eq!(
        engine.gptk_licence(made_up_release()).unwrap(),
        GptkLicence::NotKept
    );
    let heard = Arc::new(Heard::default());
    let jar = CookieJar::new(made_up_cookies()).unwrap();
    let cancel = CancelToken::new();
    cancel.cancel();
    let result = engine.fetch_gptk(made_up_release(), jar.clone(), heard.clone(), cancel);
    assert!(
        matches!(result, Err(EngineError::Cancelled { .. })),
        "{result:?}"
    );
    assert!(heard.heard_nothing());
    assert_eq!(jar.cookies(), made_up_cookies());
    assert!(apple.seen().is_empty(), "{:?}", apple.seen());
}

#[test]
fn an_agreement_reaches_the_engine_s_record_of_agreed_builds() {
    let world = World::new();
    let apple = unreachable_apple();
    let engine = world.gptk_engine(Arc::new(Keys::default()), &apple);
    let build = "0f".repeat(32);
    engine
        .agree_gptk_licence(made_up_release(), build.clone())
        .unwrap();
    let record = world
        .home()
        .join("Library/Application Support/Cuvee/Licences/gptk.json");
    let record = fs::read_to_string(&record).unwrap();
    assert!(record.contains(&build), "{record}");
    assert!(apple.seen().is_empty(), "{:?}", apple.seen());
}

#[test]
fn a_reach_keeps_each_kind_and_its_layer() {
    let reach = |intel, arm, layer| core::Reach { intel, arm, layer };
    for (from, to) in [
        (
            reach(true, false, Some(core::GraphicsLayer::D3dMetal)),
            Reach {
                intel: true,
                arm: false,
                layer: Some(GraphicsLayer::D3dMetal),
            },
        ),
        (
            reach(false, true, Some(core::GraphicsLayer::Dxmt)),
            Reach {
                intel: false,
                arm: true,
                layer: Some(GraphicsLayer::Dxmt),
            },
        ),
    ] {
        assert_eq!(Reach::from(from), to);
        let nothing = Reach::from(core::Reach::NOTHING);
        let fields = |r: Reaches| {
            [
                r.wineloader,
                r.launcher_env,
                r.cpu_features,
                r.shader_cache,
                r.ray_tracing,
                r.video_decoder,
                r.frame_generation,
            ]
        };
        // Each switch keeps its own reach: put in each place in turn, it
        // comes out there and nowhere else.
        for i in 0..7 {
            let mut all = [core::Reach::NOTHING; 7];
            all[i] = from;
            let [
                wineloader,
                launcher_env,
                cpu_features,
                shader_cache,
                ray_tracing,
                video_decoder,
                frame_generation,
            ] = all;
            let mapped = fields(Reaches::from(core::Reaches {
                wineloader,
                launcher_env,
                cpu_features,
                shader_cache,
                ray_tracing,
                video_decoder,
                frame_generation,
            }));
            let mut want = [nothing; 7];
            want[i] = to;
            assert_eq!(mapped, want);
        }
    }
}

/// Each kind's cover, how the frames go out and why this Mac keeps it from
/// working cross as they are.
#[test]
fn the_frame_generation_switch_crosses_with_its_covers_and_pacing() {
    let report = |summary| core::Report {
        files: vec![],
        summary,
    };
    // Each told apart from the others, so a mix-up shows.
    let (on, unpaced) = (
        report(core::Summary::PatchedUnsigned),
        report(core::Summary::Patched),
    );
    for dlss_off in [None, Some("made-up reason".to_owned())] {
        let crossed = FrameGeneration::from(core::FrameGenerationView {
            front: core::FrontView {
                report: on.clone(),
                intel: core::FrontCover::LeftOut(core::FrontLeftOut::TooOld),
                arm: core::FrontCover::Absent,
            },
            unpaced: unpaced.clone(),
            dlss_off: dlss_off.clone(),
        });
        assert_eq!(
            crossed,
            FrameGeneration {
                report: on.clone().into(),
                unpaced: unpaced.clone().into(),
                intel: FrontCover::LeftOut {
                    why: FrontLeftOut::TooOld
                },
                arm: FrontCover::Absent,
                dlss_off,
            }
        );
    }
}

//! The bridge on a made-up home: a CrossOver bundle with no Wine in it and
//! one bottle, and where a test asks for it a Yaagl folder with an empty
//! Wine, so every call runs through the real engine and writes nothing but
//! the bottle's own settings file.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::*;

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

/// The made-up Yaagl folder's name for its Wine build.
const YAAGL_WINE_TAG: &str = "1.0-made-up";

/// A home folder with its own applications folder, so the engine never
/// sees what is installed on the machine running the tests.
struct World {
    dir: tempfile::TempDir,
}

impl World {
    fn new() -> World {
        let world = World {
            dir: tempfile::tempdir().unwrap(),
        };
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
        CuveeEngine::in_folders(text(&self.home()), vec![text(&self.applications())])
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
}

#[test]
fn the_version_is_the_engine_s() {
    assert_eq!(core_version(), core::version());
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
    assert_eq!(runner.render_backend, None);
    assert_eq!(runner.blockers, []);
    assert_eq!(
        world.engine().inspect_runner(text(&world.app())),
        Ok(runner.clone())
    );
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
    match world
        .engine()
        .apply_identity(yaagl.clone(), vec![bottle.clone()], heard.clone())
    {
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
    assert_eq!(
        world.engine().inspect_bottle(text(&world.bottle())),
        Ok(bottle.clone())
    );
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
    let result =
        world
            .engine()
            .apply_identity(text(&world.app()), vec![text(&world.home())], heard.clone());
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

#[test]
fn apple_s_answers_the_app_acts_on_get_their_own_case_with_the_engine_s_sentence() {
    type Case = fn(String) -> EngineError;
    let cases: [(core::Error, Case); 4] = [
        (
            core::Error::Apple(core::AppleError::SignInNeeded),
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
            summary: core::Summary::Original,
        },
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
    };
    let folder = GptkFolder::from(view);
    assert_eq!(folder.dir, text(&dir));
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
fn a_mirrored_file_something_replaced_crosses_as_reverted() {
    assert_eq!(
        FileState::from(core::FileState::Reverted),
        FileState::Reverted
    );
}

#[test]
fn a_bottle_carries_its_trust_in_cuvee_s_root_and_its_gptk_dlls() {
    let dir = PathBuf::from("/Bottles/Games");
    let dll = dir.join("drive_c/windows/system32/nvapi64.dll");
    let bottle = Bottle::from(core::Bottle {
        dir: dir.clone(),
        name: "Games".into(),
        backend: core::Backend::D3DMetal,
        nvidia_extension: false,
        identity: core::BottleIdentity::NotSet,
        family: core::RunnerKind::CrossOver,
        trusts_cuvee_ca: core::FileState::Patched,
        gptk_dlls: vec![core::FileReport {
            label: "nvapi64.dll".into(),
            path: dll.clone(),
            before: core::FileState::Reverted,
            after: core::FileState::Patched,
            outcome: core::Outcome::Patched,
        }],
    });
    assert_eq!(bottle.trusts_cuvee_ca, FileState::Patched);
    assert_eq!(
        bottle.gptk_dlls,
        vec![FileReport {
            label: "nvapi64.dll".into(),
            path: text(&dll),
            before: FileState::Reverted,
            after: FileState::Patched,
            outcome: FileOutcome::Patched,
        }]
    );
}

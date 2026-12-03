//! Yaagl discovery and identity on made-up folders.

use super::*;

#[test]
fn finds_yaagl_folders_with_a_wine_and_reads_their_settings() {
    let root = tempfile::tempdir().unwrap();
    let yaagl = root.path().join("Yaagl OS");
    fs::create_dir_all(yaagl.join("wine/lib/wine/x86_64-unix")).unwrap();
    fs::create_dir_all(yaagl.join("wineprefix")).unwrap();
    fs::create_dir_all(yaagl.join(".storage")).unwrap();
    fs::write(yaagl.join(WINE_TAG_FILE), "11.8-dxmt-signed-experimental").unwrap();
    fs::create_dir_all(root.path().join("Yaagl ZZZ OS")).unwrap(); // no wine
    fs::create_dir_all(root.path().join("Other/wine")).unwrap();
    let found = find(root.path());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].dir, yaagl);
    assert_eq!(
        found[0].wine_tag.as_deref(),
        Some("11.8-dxmt-signed-experimental")
    );
    assert_eq!(found[0].prefix, Some(yaagl.join("wineprefix")));
    assert_eq!(found[0].dxmt_dir, None);
    assert_eq!(found[0].dxmt_version, None);
}

mod identity {
    use super::*;
    use crate::crossover::ProcessProbe;
    use crate::jobs::{JobSink, NoSink, TargetOutcome};
    use crate::macho::testing::image;
    use crate::patch::testing::{FakeSigner, VENDOR};
    use crate::sites::testing::yaagl_winemac_text;
    use crate::{Backend, Engine, Error, RunnerKind, Summary};
    use std::cell::RefCell;
    use tempfile::TempDir;

    const ID: GpuIdentity = GpuIdentity::YAAGL;
    const TAG: &str = "11.8-dxmt-signed-experimental";
    const USER_REG_TEXT: &str = "WINE REGISTRY Version 2\n\n[Environment] 1781836210\n#time=1dcff938ce09c34\n\"TEMP\"=\"C:\\\\Temp\"\n\n[Software\\\\Wine] 1781836210\n";

    struct Processes(Vec<PathBuf>);

    impl ProcessProbe for Processes {
        fn executables(&self) -> std::result::Result<Vec<PathBuf>, String> {
            Ok(self.0.clone())
        }
        fn wine_processes(
            &self,
        ) -> std::result::Result<Vec<crate::crossover::WineProcess>, String> {
            Ok(Vec::new())
        }
        fn force_quit(&self, pid: u32) -> std::result::Result<(), String> {
            Err(format!("no test of this probe quits pid {pid}"))
        }
    }

    fn winemac() -> Vec<u8> {
        image(&yaagl_winemac_text(0x5A), VENDOR)
    }

    fn win32u() -> Vec<u8> {
        let mut text = vec![0u8; 32];
        text.extend(b"35.0.10.1000\0");
        text.extend(b"35.0.15.6094\0");
        text.extend([0u8; 16]);
        image(&text, VENDOR)
    }

    struct Yaagl {
        dir: TempDir,
        install: YaaglInstall,
        engine: Engine,
    }

    impl Yaagl {
        fn new() -> Yaagl {
            let dir = TempDir::new().unwrap();
            let data = dir.path().join("support/Yaagl OS");
            let unix = data.join("wine").join(WINE_UNIX);
            fs::create_dir_all(&unix).unwrap();
            fs::write(unix.join("winemac.so"), winemac()).unwrap();
            fs::write(unix.join("win32u.so"), win32u()).unwrap();
            fs::create_dir_all(data.join(PREFIX)).unwrap();
            fs::write(data.join(PREFIX).join(USER_REG), USER_REG_TEXT).unwrap();
            fs::create_dir_all(data.join(".storage")).unwrap();
            fs::write(data.join(WINE_TAG_FILE), TAG).unwrap();
            let mut paths = Paths::under_home(&dir.path().join("home"));
            paths.application_support = dir.path().join("support");
            paths.applications = vec![dir.path().join("Applications")];
            let engine = Engine::new(paths)
                .with_signer(Box::new(FakeSigner::default()))
                .with_process_probe(Box::new(Processes(vec![])));
            let install = engine.find_yaagl().remove(0);
            Yaagl {
                dir,
                install,
                engine,
            }
        }

        fn data(&self) -> PathBuf {
            self.install.dir.clone()
        }

        fn unix(&self, name: &str) -> PathBuf {
            self.data().join("wine").join(WINE_UNIX).join(name)
        }

        fn read(&self, path: &Path) -> Option<Vec<u8>> {
            fs::read(path).ok()
        }

        fn user_reg(&self) -> String {
            fs::read_to_string(self.data().join(PREFIX).join(USER_REG)).unwrap()
        }

        fn conf(&self) -> PathBuf {
            self.data().join(DXMT_CONF)
        }

        fn status(&self) -> Report {
            self.engine
                .yaagl_identity_status(&self.install, &ID)
                .unwrap()
        }

        fn apply(&self) -> Report {
            self.engine
                .apply_yaagl_identity(&self.install, &ID)
                .unwrap()
        }

        fn restore(&self) -> Report {
            self.engine
                .restore_yaagl_identity(&self.install, &ID)
                .unwrap()
        }
    }

    fn labels_and_states(report: &Report) -> Vec<(String, FileState)> {
        report
            .files
            .iter()
            .map(|f| (f.label.clone(), f.after.clone()))
            .collect()
    }

    #[test]
    fn an_untouched_yaagl_is_original_in_all_four_parts() {
        let y = Yaagl::new();
        let report = y.status();
        assert_eq!(
            labels_and_states(&report),
            vec![
                ("winemac.so".into(), FileState::Original),
                ("win32u.so".into(), FileState::Original),
                ("dxmt.conf".into(), FileState::Original),
                ("NVIDIA mode".into(), FileState::Original),
            ]
        );
        assert_eq!(report.summary, Summary::Original);
    }

    #[test]
    fn apply_sets_all_four_parts_and_keeps_wine_s_originals() {
        let y = Yaagl::new();
        let report = y.apply();
        assert!(
            report.files.iter().all(|f| f.outcome == Outcome::Patched),
            "{report:?}"
        );
        assert_eq!(report.summary, Summary::Patched);
        let kept = y
            .engine
            .paths()
            .originals("Yaagl OS", TAG)
            .join("wine")
            .join(WINE_UNIX);
        assert_eq!(y.read(&kept.join("winemac.so")), Some(winemac()));
        assert_eq!(y.read(&kept.join("win32u.so")), Some(win32u()));
        let conf = fs::read_to_string(y.conf()).unwrap();
        assert!(conf.contains("dxgi.customVendorId = 10DE\n"));
        assert!(conf.contains("dxgi.customDeviceId = 2684\n"));
        assert!(conf.contains("dxgi.customDeviceDesc = \"NVIDIA GeForce RTX 4090\"\n"));
        assert!(y.user_reg().contains("\"DXMT_ENABLE_NVEXT\"=\"1\"\n"));
        assert_eq!(y.status().summary, Summary::Patched);
        // The branch to the identity block is now always taken.
        let patched = y.read(&y.unix("winemac.so")).unwrap();
        let taken = [
            0x45, 0x85, 0xE4, 0x75, 0x0B, 0x83, 0xBB, 0x8C, 0, 0, 0, 0, 0xEB, 0x11,
        ];
        assert!(patched.windows(taken.len()).any(|w| w == taken));
    }

    #[test]
    fn settings_stay_untouched_when_wine_cannot_be_patched() {
        let y = Yaagl::new();
        let failing = FakeSigner {
            fail: true,
            ..FakeSigner::default()
        };
        let engine = Engine::new(y.engine.paths().clone())
            .with_signer(Box::new(failing))
            .with_process_probe(Box::new(Processes(vec![])));
        let report = engine.apply_yaagl_identity(&y.install, &ID).unwrap();
        assert!(
            matches!(report.files[0].outcome, Outcome::Failed { .. }),
            "{report:?}"
        );
        assert!(
            matches!(report.files[2].outcome, Outcome::Refused { .. }),
            "{report:?}"
        );
        assert!(
            matches!(report.files[3].outcome, Outcome::Refused { .. }),
            "{report:?}"
        );
        assert!(!y.conf().exists());
        assert_eq!(y.user_reg(), USER_REG_TEXT);
    }

    #[test]
    fn restore_puts_all_four_parts_back() {
        let y = Yaagl::new();
        y.apply();
        let report = y.restore();
        assert_eq!(report.summary, Summary::Original, "{report:?}");
        assert_eq!(y.read(&y.unix("winemac.so")), Some(winemac()));
        assert_eq!(y.read(&y.unix("win32u.so")), Some(win32u()));
        assert!(!y.conf().exists());
        assert_eq!(y.user_reg(), USER_REG_TEXT);
        let notes = y.engine.paths().keep_root.join("Settings/Yaagl OS");
        assert_eq!(fs::read_dir(&notes).unwrap().count(), 0, "notes left");
    }

    #[test]
    fn settings_the_user_had_before_survive_apply_and_restore() {
        let y = Yaagl::new();
        let own_reg = USER_REG_TEXT.replace("\"TEMP\"", "\"DXMT_ENABLE_NVEXT\"=\"1\"\n\"TEMP\"");
        fs::write(y.data().join(PREFIX).join(USER_REG), &own_reg).unwrap();
        let own_conf = "dxgi.customVendorId = 10DE\n";
        fs::write(y.conf(), own_conf).unwrap();
        assert_eq!(y.apply().summary, Summary::Patched);
        let report = y.restore();
        assert_eq!(y.user_reg(), own_reg, "{report:?}");
        assert_eq!(fs::read_to_string(y.conf()).unwrap(), own_conf);
        assert_eq!(y.read(&y.unix("winemac.so")), Some(winemac()));
    }

    #[test]
    fn wine_patched_with_settings_gone_is_partly_patched() {
        let y = Yaagl::new();
        y.apply();
        fs::remove_file(y.conf()).unwrap();
        assert_eq!(y.status().summary, Summary::PartlyPatched);
    }

    #[test]
    fn a_launcher_update_shows_wine_as_original_and_apply_repatches() {
        let y = Yaagl::new();
        y.apply();
        // The launcher replaces wine/ with a fresh copy of the same build.
        fs::write(y.unix("winemac.so"), winemac()).unwrap();
        fs::write(y.unix("win32u.so"), win32u()).unwrap();
        let report = y.status();
        assert_eq!(report.files[0].after, FileState::Original);
        assert_eq!(report.files[1].after, FileState::Original);
        assert_eq!(report.summary, Summary::PartlyPatched);
        assert_eq!(y.apply().summary, Summary::Patched);
    }

    #[test]
    fn an_unknown_wine_build_stops_every_part() {
        let y = Yaagl::new();
        let other = image(&[0x90; 256], VENDOR);
        fs::write(y.unix("winemac.so"), &other).unwrap();
        let report = y.apply();
        assert!(
            report
                .files
                .iter()
                .all(|f| matches!(f.outcome, Outcome::Refused { .. })),
            "{report:?}"
        );
        assert!(matches!(report.summary, Summary::Unsupported { .. }));
        assert_eq!(y.read(&y.unix("winemac.so")), Some(other));
        assert_eq!(y.read(&y.unix("win32u.so")), Some(win32u()));
        assert!(!y.conf().exists());
        assert_eq!(y.user_reg(), USER_REG_TEXT);
    }

    #[test]
    fn a_missing_prefix_stops_every_part() {
        let y = Yaagl::new();
        fs::remove_dir_all(y.data().join(PREFIX)).unwrap();
        let report = y.apply();
        assert!(
            report
                .files
                .iter()
                .all(|f| matches!(f.outcome, Outcome::Refused { .. }))
        );
        assert_eq!(y.read(&y.unix("winemac.so")), Some(winemac()));
        assert!(!y.conf().exists());
    }

    #[test]
    fn its_wine_running_blocks() {
        let y = Yaagl::new();
        let wineserver = y.data().join("wine/bin/wineserver");
        let engine = Engine::new(y.engine.paths().clone())
            .with_signer(Box::new(FakeSigner::default()))
            .with_process_probe(Box::new(Processes(vec![wineserver])));
        let Err(Error::Blocked { reasons }) = engine.apply_yaagl_identity(&y.install, &ID) else {
            panic!("applied while Yaagl's wine runs");
        };
        assert_eq!(reasons, vec![Blocker::Running { app: y.data() }]);
        assert!(matches!(
            engine.restore_yaagl_identity(&y.install, &ID),
            Err(Error::Blocked { .. })
        ));
        assert_eq!(y.user_reg(), USER_REG_TEXT);
    }

    #[test]
    fn a_windows_process_of_its_wine_blocks() {
        use crate::crossover::testing::{WineRunning, winedevice};
        let y = Yaagl::new();
        let dll = y.data().join("wine/lib/wine/x86_64-windows/a.dll");
        let engine = Engine::new(y.engine.paths().clone())
            .with_signer(Box::new(FakeSigner::default()))
            .with_process_probe(Box::new(WineRunning(Ok(vec![winedevice(7, &[&dll])]))));
        let Err(Error::Blocked { reasons }) = engine.apply_yaagl_identity(&y.install, &ID) else {
            panic!("applied while a process of Yaagl's Wine runs");
        };
        assert_eq!(
            reasons,
            vec![Blocker::InUse {
                app: y.data(),
                pid: 7,
                name: "winedevice.exe".into()
            }]
        );
        assert_eq!(y.user_reg(), USER_REG_TEXT);
    }

    #[test]
    fn processes_that_cannot_be_listed_block_once() {
        use crate::crossover::testing::WineRunning;
        struct Broken;
        impl ProcessProbe for Broken {
            fn executables(&self) -> std::result::Result<Vec<PathBuf>, String> {
                Err("ps failed".into())
            }
            fn wine_processes(
                &self,
            ) -> std::result::Result<Vec<crate::crossover::WineProcess>, String> {
                WineRunning(Err("ps failed".into())).wine_processes()
            }
            fn force_quit(&self, pid: u32) -> std::result::Result<(), String> {
                Err(format!("no test of this probe quits pid {pid}"))
            }
        }
        let y = Yaagl::new();
        let engine = Engine::new(y.engine.paths().clone())
            .with_signer(Box::new(FakeSigner::default()))
            .with_process_probe(Box::new(Broken));
        let Err(Error::Blocked { reasons }) = engine.apply_yaagl_identity(&y.install, &ID) else {
            panic!("applied while the processes could not be listed");
        };
        assert_eq!(
            reasons,
            vec![Blocker::CannotCheckRunning {
                app: y.data(),
                why: "ps failed".into()
            }]
        );
    }

    #[test]
    fn its_launcher_running_blocks() {
        let y = Yaagl::new();
        let launcher = y
            .dir
            .path()
            .join("Applications/Yaagl OS.app/Contents/MacOS/Yaagl OS");
        let engine = Engine::new(y.engine.paths().clone())
            .with_signer(Box::new(FakeSigner::default()))
            .with_process_probe(Box::new(Processes(vec![launcher])));
        assert_eq!(
            engine.yaagl_preflight(&y.install, &ID),
            vec![Blocker::Running { app: y.data() }]
        );
    }

    #[test]
    fn a_read_only_user_reg_blocks() {
        use std::os::unix::fs::PermissionsExt;
        let y = Yaagl::new();
        let user_reg = y.data().join(PREFIX).join(USER_REG);
        fs::set_permissions(&user_reg, fs::Permissions::from_mode(0o444)).unwrap();
        assert_eq!(
            y.engine.yaagl_preflight(&y.install, &ID),
            vec![Blocker::NotWritable { path: user_reg }]
        );
    }

    #[test]
    fn a_stale_temporary_copy_neither_stops_apply_nor_stays() {
        let y = Yaagl::new();
        let stale = crate::fsx::temp_path(&y.unix("winemac.so"));
        fs::write(&stale, b"left by a crash").unwrap();
        assert_eq!(y.apply().summary, Summary::Patched);
        assert!(!stale.exists());
    }

    /// What a job told its sink.
    #[derive(Default)]
    struct Heard {
        steps: RefCell<Vec<String>>,
        finished: RefCell<Vec<(PathBuf, TargetOutcome)>>,
    }

    impl JobSink for Heard {
        fn step(&self, text: &str) {
            self.steps.borrow_mut().push(text.into());
        }
        fn log(&self, _: &str) {}
        fn target_finished(&self, path: &Path, outcome: &TargetOutcome) {
            self.finished
                .borrow_mut()
                .push((path.to_path_buf(), outcome.clone()));
        }
    }

    /// The launcher's Wine build list, as its script holds it.
    const LAUNCHER_SCRIPT: &str = "var Rd=[{id:\"11.8-dxmt-signed-experimental\",displayName:\"Wine 11.8 DXMT\",attributes:{renderBackend:\"dxmt\",winePath:\"wine\"}}];";

    #[test]
    fn a_job_on_yaagl_applies_all_four_parts_as_one_target() {
        let y = Yaagl::new();
        let heard = Heard::default();
        let job = y
            .engine
            .apply_identity(&y.data(), &[], crate::Card::Rtx4090, &heard)
            .unwrap();
        assert_eq!(job.runner.outcome, TargetOutcome::Done, "{job:?}");
        assert_eq!(job.runner.path, y.data());
        assert_eq!(job.runner.name, "Yaagl OS");
        assert_eq!(job.runner.wine.files.len(), 4);
        assert_eq!(job.runner.wine.summary, Summary::Patched);
        assert!(job.runner.gptk.is_empty());
        assert!(job.bottles.is_empty());
        assert_eq!(
            *heard.finished.borrow(),
            vec![(y.data(), TargetOutcome::Done)]
        );
        assert_eq!(heard.steps.borrow().len(), 1);
        assert!(y.user_reg().contains("\"DXMT_ENABLE_NVEXT\"=\"1\"\n"));
        let again = y
            .engine
            .apply_identity(&y.data(), &[], crate::Card::Rtx4090, &heard)
            .unwrap();
        // Done again from scratch, and every part ends as it was.
        assert_eq!(again.runner.outcome, TargetOutcome::Unchanged, "{again:?}");
    }

    #[test]
    fn a_yaagl_moves_to_another_card_in_every_part() {
        let y = Yaagl::new();
        let heard = Heard::default();
        y.engine
            .apply_identity(&y.data(), &[], crate::Card::Rtx4090, &heard)
            .unwrap();
        let moved = y
            .engine
            .apply_identity(&y.data(), &[], crate::Card::Rtx5090, &heard)
            .unwrap();
        assert_eq!(moved.runner.outcome, TargetOutcome::Done, "{moved:?}");
        assert_eq!(moved.runner.wine.summary, Summary::Patched);
        let runner = y.engine.inspect_runner(&y.data()).unwrap();
        assert_eq!(runner.card, Some(crate::Card::Rtx5090));
        let conf = fs::read_to_string(y.conf()).unwrap();
        assert!(conf.contains("2B85"), "{conf}");
        assert!(conf.contains("NVIDIA GeForce RTX 5090"), "{conf}");
        assert!(!conf.contains("2684"), "{conf}");
        let job = y.engine.restore_identity(&y.data(), &[], &NoSink).unwrap();
        assert_eq!(job.runner.wine.summary, Summary::Original);
        assert!(!y.conf().exists());
    }

    #[test]
    fn a_restore_job_on_yaagl_puts_all_four_parts_back() {
        let y = Yaagl::new();
        y.apply();
        let job = y.engine.restore_identity(&y.data(), &[], &NoSink).unwrap();
        assert_eq!(job.runner.outcome, TargetOutcome::Done, "{job:?}");
        assert_eq!(job.runner.wine.summary, Summary::Original);
        assert_eq!(y.read(&y.unix("winemac.so")), Some(winemac()));
        assert!(!y.conf().exists());
        assert_eq!(y.user_reg(), USER_REG_TEXT);
    }

    #[test]
    fn a_yaagl_job_on_an_unknown_wine_is_refused_and_changes_nothing() {
        let y = Yaagl::new();
        let other = image(&[0x90; 256], VENDOR);
        fs::write(y.unix("winemac.so"), &other).unwrap();
        let job = y
            .engine
            .apply_identity(&y.data(), &[], crate::Card::Rtx4090, &NoSink)
            .unwrap();
        assert!(
            matches!(job.runner.outcome, TargetOutcome::Refused { .. }),
            "{job:?}"
        );
        assert_eq!(y.read(&y.unix("win32u.so")), Some(win32u()));
        assert!(!y.conf().exists());
        assert_eq!(y.user_reg(), USER_REG_TEXT);
    }

    #[test]
    fn a_yaagl_job_whose_signing_fails_is_failed() {
        let y = Yaagl::new();
        let failing = FakeSigner {
            fail: true,
            ..FakeSigner::default()
        };
        let engine = Engine::new(y.engine.paths().clone())
            .with_signer(Box::new(failing))
            .with_process_probe(Box::new(Processes(vec![])));
        let job = engine
            .apply_identity(&y.data(), &[], crate::Card::Rtx4090, &NoSink)
            .unwrap();
        assert!(
            matches!(job.runner.outcome, TargetOutcome::Failed { .. }),
            "{job:?}"
        );
        assert_eq!(y.user_reg(), USER_REG_TEXT);
    }

    #[test]
    fn a_yaagl_job_naming_a_bottle_is_an_error_naming_it() {
        let y = Yaagl::new();
        let bottle = y.dir.path().join("Bottles/Steam");
        fs::create_dir_all(&bottle).unwrap();
        let heard = Heard::default();
        for result in [
            y.engine.apply_identity(
                &y.data(),
                std::slice::from_ref(&bottle),
                crate::Card::Rtx4090,
                &heard,
            ),
            y.engine
                .restore_identity(&y.data(), std::slice::from_ref(&bottle), &heard),
        ] {
            let Err(Error::NoBottles { path, runner }) = result else {
                panic!("a Yaagl job took a bottle");
            };
            assert_eq!(path, bottle);
            assert_eq!(runner, y.data());
        }
        assert!(heard.steps.borrow().is_empty());
        assert!(heard.finished.borrow().is_empty());
        assert_eq!(y.read(&y.unix("winemac.so")), Some(winemac()));
        assert_eq!(y.user_reg(), USER_REG_TEXT);
    }

    #[test]
    fn a_yaagl_job_is_blocked_while_yaagl_runs() {
        let y = Yaagl::new();
        let wineserver = y.data().join("wine/bin/wineserver");
        let engine = Engine::new(y.engine.paths().clone())
            .with_signer(Box::new(FakeSigner::default()))
            .with_process_probe(Box::new(Processes(vec![wineserver])));
        let heard = Heard::default();
        let Err(Error::Blocked { reasons }) =
            engine.apply_identity(&y.data(), &[], crate::Card::Rtx4090, &heard)
        else {
            panic!("a job ran while Yaagl's wine runs");
        };
        assert_eq!(reasons, vec![Blocker::Running { app: y.data() }]);
        assert!(matches!(
            engine.restore_identity(&y.data(), &[], &heard),
            Err(Error::Blocked { .. })
        ));
        assert!(heard.finished.borrow().is_empty());
        assert_eq!(y.read(&y.unix("winemac.so")), Some(winemac()));
        assert_eq!(y.user_reg(), USER_REG_TEXT);
    }

    #[test]
    fn the_runner_view_shows_yaagl_s_four_parts_and_blockers() {
        let y = Yaagl::new();
        let view = y.engine.inspect_runner(&y.data()).unwrap();
        assert_eq!(view.kind, RunnerKind::Yaagl);
        assert_eq!(view.name, "Yaagl OS");
        assert_eq!(view.wine, y.status());
        assert_eq!(view.wine.summary, Summary::Original);
        assert!(view.blockers.is_empty());
        y.apply();
        let runners = y.engine.runners();
        assert_eq!(runners.len(), 1);
        assert_eq!(runners[0].wine.summary, Summary::Patched);
        let wineserver = y.data().join("wine/bin/wineserver");
        let engine = Engine::new(y.engine.paths().clone())
            .with_signer(Box::new(FakeSigner::default()))
            .with_process_probe(Box::new(Processes(vec![wineserver])));
        let view = engine.inspect_runner(&y.data()).unwrap();
        assert_eq!(view.blockers, vec![Blocker::Running { app: y.data() }]);
    }

    #[test]
    fn the_runner_view_shows_an_unknown_wine_as_unsupported() {
        let y = Yaagl::new();
        fs::write(y.unix("winemac.so"), image(&[0x90; 256], VENDOR)).unwrap();
        let view = y.engine.inspect_runner(&y.data()).unwrap();
        assert!(
            matches!(view.wine.summary, Summary::Unsupported { .. }),
            "{view:?}"
        );
    }

    #[test]
    fn the_runner_view_shows_the_launcher_s_backend_when_it_can_be_read() {
        let y = Yaagl::new();
        assert_eq!(
            y.engine.inspect_runner(&y.data()).unwrap().render_backend,
            None
        );
        let script = y
            .dir
            .path()
            .join("Applications/Yaagl OS.app")
            .join(launcher::RESOURCES);
        fs::create_dir_all(script.parent().unwrap()).unwrap();
        fs::write(&script, LAUNCHER_SCRIPT).unwrap();
        let view = y.engine.inspect_runner(&y.data()).unwrap();
        assert_eq!(view.render_backend, Some(Backend::Dxmt));
        fs::write(&script, LAUNCHER_SCRIPT.replace("\"dxmt\"", "\"d3dmetal\"")).unwrap();
        let view = y.engine.inspect_runner(&y.data()).unwrap();
        assert_eq!(view.render_backend, Some(Backend::D3DMetal));
        assert!(view.blockers.is_empty(), "the backend is no blocker");
    }
}

#[test]
fn a_refused_file_is_left_as_it_was_before() {
    let file = FileReport {
        label: "winemac.so".into(),
        path: PathBuf::from("winemac.so"),
        before: FileState::Patched,
        after: FileState::Original,
        outcome: Outcome::Unchanged,
        note: Some("Redone from the installed file.".into()),
    };
    let report = refuse_all(vec![file], "the runner is open");
    assert_eq!(report.files[0].after, FileState::Patched);
    assert_eq!(report.files[0].note, None, "nothing was redone");
    assert_eq!(
        report.files[0].outcome,
        Outcome::Refused {
            reason: "Nothing was changed, because the runner is open.".into()
        }
    );
}

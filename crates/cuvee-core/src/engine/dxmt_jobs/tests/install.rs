//! Whole DXMT jobs on a made-up CrossOver and a made-up Yaagl folder in a
//! temporary folder, with the release served from this Mac.

use super::*;
use crate::NvapiIdentity;
use crate::authenticode::testing::AMD64;
use crate::crossover::ProcessProbe;
use crate::dxmt::DxmtSource;
use crate::dxmt::nvapi::testing::Dll;
use crate::dxmt::payload::testing::{builtin_dll, write_arm64};
use crate::engine::gptk_jobs::{DLSS_NEEDS_MACOS, METALFX_MACOS, METALFX_RECORD, NVEXT_RECORD};
use crate::gptk::install::testing::signed_dll;
use crate::identity::Card;
use crate::report::Outcome;
use crate::signing::testing::foreign_identity;

const YAAGL_VERSION: &str = "654f547";

/// Processes said to be running.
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

fn write(path: &Path, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

/// A release archive whose 64-bit half has `d3d12.dll` when `d3d12`, and
/// DXMT's NVAPI.
fn release_archive(d3d12: bool) -> Vec<u8> {
    release_archive_with_nvapi(d3d12, &Dll::shipped().bytes())
}

/// The release, its x86_64 nvapi64.dll being `nvapi`.
fn release_archive_with_nvapi(d3d12: bool, nvapi: &[u8]) -> Vec<u8> {
    archive(|root| {
        let top = root.join(TAG);
        write_64(&top, d3d12);
        write_32(&top);
        fs::write(top.join("x86_64-windows/nvapi64.dll"), nvapi).unwrap();
    })
}

struct Runners {
    crossover: PathBuf,
    yaagl: PathBuf,
}

impl Setup {
    /// A CrossOver with its own DXMT and a Yaagl folder with the launcher's.
    fn runners(&self) -> Runners {
        let crossover = crate::testing::crossover_bundle(self.tmp.path(), "CrossOver", "27.0.0.1");
        let dxmt = crossover.join("Contents/SharedSupport/CrossOver/lib/dxmt");
        write(
            &dxmt.join("x86_64-windows/d3d11.dll"),
            &signed_dll(Some(foreign_identity()), 1),
        );
        write(
            &dxmt.join("x86_64-windows/nvapi64.dll"),
            &Dll::shipped().bytes(),
        );
        write(&dxmt.join("x86_64-unix/winemetal.so"), b"vendor winemetal");
        let yaagl = self.tmp.path().join("support/Yaagl OS");
        fs::create_dir_all(yaagl.join("wine")).unwrap();
        write(
            &yaagl.join(".storage/installed_dxmt_version.neustorage"),
            YAAGL_VERSION.as_bytes(),
        );
        write(&yaagl.join("dxmt/d3d11.dll"), &builtin_dll(AMD64));
        write(&yaagl.join("dxmt/nvapi64.dll"), &Dll::shipped().bytes());
        Runners { crossover, yaagl }
    }

    fn paths_here(&self) -> Paths {
        let mut paths = self.paths.clone();
        paths.applications = vec![self.tmp.path().join("Applications")];
        paths
    }

    fn job_engine(&self, running: Vec<PathBuf>) -> Engine {
        self.job_engine_on(self.server.port, running)
    }

    /// [`Setup::job_engine`] with GitHub served on `port`.
    fn job_engine_on(&self, port: u16, running: Vec<PathBuf>) -> Engine {
        let store = kept(&self.paths.signing(), identity());
        Engine::new(self.paths_here())
            .with_github(GithubClient::local(port, Duration::from_secs(2)))
            .with_signer(Box::new(FakeSigner::default()))
            .with_key_store(Box::new(store))
            .with_process_probe(Box::new(Running(running)))
            .with_macos_major(Some(METALFX_MACOS))
    }
}

fn outcomes(report: &DxmtJobReport) -> Vec<TargetOutcome> {
    report.runners.iter().map(|r| r.outcome.clone()).collect()
}

/// What both runners hold.
fn both(runners: &Runners) -> [std::collections::BTreeMap<String, String>; 2] {
    [snapshot(&runners.crossover), snapshot(&runners.yaagl)]
}

fn snapshot(dir: &Path) -> std::collections::BTreeMap<String, String> {
    crate::gptk::tree::Manifest::of_tree(dir, None)
        .unwrap()
        .files
}

#[test]
fn a_build_is_downloaded_once_and_goes_into_each_runner_with_its_own_nvapi() {
    let setup = Setup::new(release_archive(false));
    let runners = setup.runners();
    let engine = setup.job_engine(Vec::new());
    let sink = Recorder::new(None);
    let report = engine
        .install_dxmt(
            Some(&DxmtBuild::Release(release(&setup.archive))),
            &crate::identity::testing::legacy_cards(&[
                runners.crossover.clone(),
                runners.yaagl.clone(),
            ]),
            None,
            false,
            &sink,
            &sink.cancel,
        )
        .unwrap();
    assert_eq!(
        outcomes(&report),
        [TargetOutcome::Done, TargetOutcome::Done]
    );
    let [crossover, yaagl] = &report.runners[..] else {
        panic!("{report:?}");
    };
    assert_eq!(crossover.path, runners.crossover);
    assert_eq!(crossover.kind, RunnerKind::CrossOver);
    assert_eq!(yaagl.path, runners.yaagl);
    assert_eq!(yaagl.kind, RunnerKind::Yaagl);
    for (result, card) in report.runners.iter().zip([Card::Rtx5090, Card::Rtx4090]) {
        assert_eq!(result.view.source, DxmtSource::Cuvee { build: TAG.into() });
        assert_eq!(result.view.nvapi, NvapiIdentity::Patched { card });
        assert!(result.view.original_kept);
        assert!(result.notes.is_empty());
    }
    assert_eq!(engine.dxmt_view(&runners.yaagl).unwrap(), yaagl.view);
    let downloads = setup
        .server
        .seen()
        .iter()
        .filter(|seen| seen.target == PAGE)
        .count();
    assert_eq!(downloads, 1);
    assert!(!sink.progress.borrow().is_empty());
    // The prepared build has served and is gone.
    assert!(setup.left().is_empty(), "{:?}", setup.left());
}

#[test]
fn a_job_on_nothing_or_on_what_is_not_there_is_refused_before_anything_is_asked() {
    let setup = Setup::release();
    let runners = setup.runners();
    let engine = setup.job_engine(Vec::new());
    let build = DxmtBuild::Release(release(&setup.archive));
    let sink = Recorder::new(None);
    let error = engine
        .install_dxmt(
            Some(&build),
            &crate::identity::testing::legacy_cards(&[]),
            None,
            false,
            &sink,
            &sink.cancel,
        )
        .unwrap_err();
    assert!(matches!(error, Error::NothingNamed), "{error:?}");
    // A source with no bottles names nothing either, and is not read.
    let error = engine
        .install_dxmt(
            Some(&build),
            &crate::identity::testing::legacy_cards(&[]),
            Some(DxmtBottles {
                source: &setup.tmp.path().join("nothing here"),
                bottles: &[],
            }),
            false,
            &sink,
            &sink.cancel,
        )
        .unwrap_err();
    assert!(matches!(error, Error::NothingNamed), "{error:?}");
    let error = engine
        .install_dxmt(
            None,
            &crate::identity::testing::legacy_cards(std::slice::from_ref(&runners.crossover)),
            None,
            false,
            &sink,
            &sink.cancel,
        )
        .unwrap_err();
    assert!(
        matches!(error, Error::Dxmt(DxmtError::NoBuild)),
        "{error:?}"
    );
    let error = engine.restore_dxmt(&[], &[], &sink).unwrap_err();
    assert!(matches!(error, Error::NothingNamed), "{error:?}");
    for job in [true, false] {
        let not_a_bottle = [setup.tmp.path().join("Bottles/Steam")];
        let crossover = std::slice::from_ref(&runners.crossover);
        let error = if job {
            engine.install_dxmt(
                Some(&build),
                &crate::identity::testing::legacy_cards(crossover),
                Some(DxmtBottles {
                    source: &runners.crossover,
                    bottles: &not_a_bottle,
                }),
                false,
                &sink,
                &sink.cancel,
            )
        } else {
            engine.restore_dxmt(crossover, &not_a_bottle, &sink)
        }
        .unwrap_err();
        assert!(matches!(error, Error::NotBottle { .. }), "{error:?}");
    }
    let error = engine
        .install_dxmt(
            Some(&build),
            &crate::identity::testing::legacy_cards(&[]),
            None,
            false,
            &sink,
            &sink.cancel,
        )
        .unwrap_err();
    assert!(matches!(error, Error::NothingNamed), "{error:?}");
    let error = engine
        .install_dxmt(
            Some(&build),
            &crate::identity::testing::legacy_cards(&[setup.tmp.path().join("nothing here")]),
            None,
            false,
            &sink,
            &sink.cancel,
        )
        .unwrap_err();
    assert!(matches!(error, Error::NotRunner { .. }), "{error:?}");
    assert!(setup.server.seen().is_empty());
}

#[test]
fn a_running_runner_blocks_the_job_before_the_download() {
    let setup = Setup::release();
    let runners = setup.runners();
    for running in [
        runners.crossover.join("Contents/MacOS/CrossOver"),
        runners.yaagl.join("wine/bin/wine64"),
    ] {
        let before = both(&runners);
        let error = setup
            .job_engine(vec![running.clone()])
            .install_dxmt(
                Some(&DxmtBuild::Release(release(&setup.archive))),
                &crate::identity::testing::legacy_cards(&[
                    runners.crossover.clone(),
                    runners.yaagl.clone(),
                ]),
                None,
                false,
                &Recorder::new(None),
                &CancelToken::new(),
            )
            .unwrap_err();
        let Error::Blocked { reasons } = error else {
            panic!("{error:?}");
        };
        assert_eq!(reasons.len(), 1, "{reasons:?}");
        assert!(matches!(&reasons[0], Blocker::Running { .. }));
        assert!(setup.server.seen().is_empty());
        assert_eq!(both(&runners), before);
    }
}

#[test]
fn a_folder_that_cannot_be_written_blocks_the_job_before_the_download() {
    use std::os::unix::fs::PermissionsExt;
    let setup = Setup::release();
    let runners = setup.runners();
    let dxmt = runners.yaagl.join("dxmt");
    fs::set_permissions(&dxmt, fs::Permissions::from_mode(0o555)).unwrap();
    let error = setup
        .job_engine(Vec::new())
        .install_dxmt(
            Some(&DxmtBuild::Release(release(&setup.archive))),
            &crate::identity::testing::legacy_cards(std::slice::from_ref(&runners.yaagl)),
            None,
            false,
            &Recorder::new(None),
            &CancelToken::new(),
        )
        .unwrap_err();
    fs::set_permissions(&dxmt, fs::Permissions::from_mode(0o755)).unwrap();
    let Error::Blocked { reasons } = error else {
        panic!("{error:?}");
    };
    assert_eq!(reasons, [Blocker::NotWritable { path: dxmt }]);
    assert!(setup.server.seen().is_empty());
}

#[test]
fn without_a_key_store_the_job_asks_nothing() {
    let setup = Setup::release();
    let runners = setup.runners();
    let engine = Engine::new(setup.paths_here())
        .with_github(GithubClient::local(
            setup.server.port,
            Duration::from_secs(2),
        ))
        .with_process_probe(Box::new(Running(Vec::new())));
    let error = engine
        .install_dxmt(
            Some(&DxmtBuild::Release(release(&setup.archive))),
            &crate::identity::testing::legacy_cards(&[runners.crossover]),
            None,
            false,
            &Recorder::new(None),
            &CancelToken::new(),
        )
        .unwrap_err();
    assert!(
        matches!(error, Error::Signing(SigningError::KeyStore(_))),
        "{error:?}"
    );
    assert!(setup.server.seen().is_empty());
}

#[test]
fn direct3d_12_asked_of_a_build_without_it_changes_no_runner() {
    let setup = Setup::new(release_archive(false));
    let runners = setup.runners();
    let before = snapshot(&runners.crossover);
    let sink = Recorder::new(None);
    let error = setup
        .job_engine(Vec::new())
        .install_dxmt(
            Some(&DxmtBuild::Release(release(&setup.archive))),
            &crate::identity::testing::legacy_cards(std::slice::from_ref(&runners.crossover)),
            None,
            true,
            &sink,
            &sink.cancel,
        )
        .unwrap_err();
    assert!(
        matches!(&error, Error::Dxmt(DxmtError::NoD3d12 { build }) if build == TAG),
        "{error:?}"
    );
    assert_eq!(snapshot(&runners.crossover), before);
    assert!(setup.left().is_empty(), "{:?}", setup.left());
}

#[test]
fn direct3d_12_goes_into_crossover_and_yaagl_says_it_does_not_use_it() {
    let setup = Setup::new(release_archive(true));
    let runners = setup.runners();
    let sink = Recorder::new(None);
    let report = setup
        .job_engine(Vec::new())
        .install_dxmt(
            Some(&DxmtBuild::Release(release(&setup.archive))),
            &crate::identity::testing::legacy_cards(&[
                runners.crossover.clone(),
                runners.yaagl.clone(),
            ]),
            None,
            true,
            &sink,
            &sink.cancel,
        )
        .unwrap();
    let [crossover, yaagl] = &report.runners[..] else {
        panic!("{report:?}");
    };
    assert!(crossover.view.d3d12);
    assert!(crossover.notes.is_empty());
    assert!(!yaagl.view.d3d12);
    assert_eq!(yaagl.notes, [YAAGL_NO_D3D12]);
    assert!(
        sink.lines
            .borrow()
            .iter()
            .any(|line| line.ends_with(YAAGL_NO_D3D12))
    );
}

#[test]
fn a_cancel_during_the_download_changes_no_runner() {
    let setup = Setup::release();
    let runners = setup.runners();
    let before = both(&runners);
    let sink = Recorder::new(Some("Downloading"));
    let error = setup
        .job_engine(Vec::new())
        .install_dxmt(
            Some(&DxmtBuild::Release(release(&setup.archive))),
            &crate::identity::testing::legacy_cards(&[
                runners.crossover.clone(),
                runners.yaagl.clone(),
            ]),
            None,
            false,
            &sink,
            &sink.cancel,
        )
        .unwrap_err();
    assert!(matches!(error, Error::Cancelled), "{error:?}");
    assert_eq!(both(&runners), before);
    assert!(setup.nothing_kept());
}

#[test]
fn a_cancel_after_one_runner_reports_it_and_leaves_the_rest() {
    let setup = Setup::new(release_archive(false));
    let runners = setup.runners();
    let yaagl_before = snapshot(&runners.yaagl);
    let sink = Recorder::new(Some("Installing DXMT"));
    let report = setup
        .job_engine(Vec::new())
        .install_dxmt(
            Some(&DxmtBuild::Release(release(&setup.archive))),
            &crate::identity::testing::legacy_cards(&[runners.crossover, runners.yaagl.clone()]),
            None,
            false,
            &sink,
            &sink.cancel,
        )
        .unwrap();
    assert_eq!(
        outcomes(&report),
        [
            TargetOutcome::Done,
            TargetOutcome::Cancelled {
                reason: CANCELLED_BEFORE.into()
            }
        ]
    );
    assert_eq!(snapshot(&runners.yaagl), yaagl_before);
    // The build was whole and checked before the cancel, so it is kept.
    assert_eq!(setup.kept().len(), 1);
}

/// A release whose NVAPI holds CrossOver's branch twice, so Cuvee cannot
/// patch it for CrossOver, while Yaagl keeps DXMT's own branch.
fn untold_nvapi_release() -> Setup {
    let mut dll = Dll::shipped();
    dll.put(crate::dxmt::nvapi::testing::RDATA, 32, b"r999_99\0");
    Setup::new(release_archive_with_nvapi(false, &dll.bytes()))
}

/// Why CrossOver's DXMT does not tell games its picked RTX 5090 then, and
/// the log's line with the engine's reason.
const UNTOLD: &str = "DXMT is in, but its NVAPI could not be made to tell games RTX 5090, so it is as DXMT ships it.";
const UNTOLD_LOG: &str = "CrossOver: DXMT is in, but its NVAPI could not be made to tell games RTX 5090, so it is as DXMT ships it. Cuvee cannot patch it: its branch is found 2 times.";

#[test]
fn a_picked_card_dxmt_s_nvapi_cannot_tell_is_partly_done_with_why() {
    let setup = untold_nvapi_release();
    let runners = setup.runners();
    let sink = Recorder::new(None);
    let report = setup
        .job_engine(Vec::new())
        .install_dxmt(
            Some(&DxmtBuild::Release(release(&setup.archive))),
            &crate::identity::testing::legacy_cards(&[
                runners.crossover.clone(),
                runners.yaagl.clone(),
            ]),
            None,
            false,
            &sink,
            &sink.cancel,
        )
        .unwrap();
    // Yaagl's RTX 4090 is what DXMT already answers.
    assert_eq!(
        outcomes(&report),
        [
            TargetOutcome::PartlyDone {
                reason: UNTOLD.into()
            },
            TargetOutcome::Done
        ]
    );
    assert_eq!(
        report.runners[0].view.source,
        DxmtSource::Cuvee { build: TAG.into() }
    );
    assert!(matches!(
        report.runners[0].view.nvapi,
        NvapiIdentity::AsShipped { .. }
    ));
    assert_eq!(
        report.runners[1].view.nvapi,
        NvapiIdentity::Patched {
            card: Card::Rtx4090
        }
    );
    assert!(
        sink.lines.borrow().contains(&UNTOLD_LOG.to_owned()),
        "{:?}",
        sink.lines.borrow()
    );
}

#[test]
fn a_cancel_after_a_partly_done_runner_reports_it() {
    let setup = untold_nvapi_release();
    let runners = setup.runners();
    let sink = Recorder::new(Some("Installing DXMT"));
    let report = setup
        .job_engine(Vec::new())
        .install_dxmt(
            Some(&DxmtBuild::Release(release(&setup.archive))),
            &crate::identity::testing::legacy_cards(&[runners.crossover, runners.yaagl]),
            None,
            false,
            &sink,
            &sink.cancel,
        )
        .unwrap();
    assert_eq!(
        outcomes(&report),
        [
            TargetOutcome::PartlyDone {
                reason: UNTOLD.into()
            },
            TargetOutcome::Cancelled {
                reason: CANCELLED_BEFORE.into()
            }
        ]
    );
}

#[test]
fn a_cancel_that_left_every_runner_as_it_was_is_reported_as_cancelled() {
    let setup = Setup::release();
    let runners = setup.runners();
    // A folder Cuvee cannot tell, so its install is refused.
    write(
        &runners.yaagl.join("dxmt/d3d11.dll"),
        &signed_dll(Some(identity()), 7),
    );
    let sink = Recorder::new(Some("Installing DXMT"));
    let error = setup
        .job_engine(Vec::new())
        .install_dxmt(
            Some(&DxmtBuild::Release(release(&setup.archive))),
            &crate::identity::testing::legacy_cards(std::slice::from_ref(&runners.yaagl)),
            None,
            false,
            &sink,
            &sink.cancel,
        )
        .unwrap_err();
    assert!(matches!(error, Error::Cancelled), "{error:?}");
}

#[test]
fn restore_puts_each_runner_s_own_dxmt_back() {
    let setup = Setup::release();
    let runners = setup.runners();
    let crossover_before = snapshot(&runners.crossover);
    let yaagl_before = snapshot(&runners.yaagl);
    let engine = setup.job_engine(Vec::new());
    let named = [runners.crossover.clone(), runners.yaagl.clone()];
    engine
        .install_dxmt(
            Some(&DxmtBuild::Release(release(&setup.archive))),
            &crate::identity::testing::legacy_cards(&named),
            None,
            false,
            &Recorder::new(None),
            &CancelToken::new(),
        )
        .unwrap();
    let report = engine
        .restore_dxmt(&named, &[], &Recorder::new(None))
        .unwrap();
    assert_eq!(
        outcomes(&report),
        [TargetOutcome::Done, TargetOutcome::Done]
    );
    assert!(
        report
            .runners
            .iter()
            .all(|r| r.view.source == DxmtSource::Vendor)
    );
    assert_eq!(snapshot(&runners.crossover), crossover_before);
    assert_eq!(snapshot(&runners.yaagl), yaagl_before);
}

#[test]
fn a_running_runner_blocks_restore() {
    let setup = Setup::release();
    let runners = setup.runners();
    let error = setup
        .job_engine(vec![runners.yaagl.join("wine/bin/wine64")])
        .restore_dxmt(
            std::slice::from_ref(&runners.yaagl),
            &[],
            &Recorder::new(None),
        )
        .unwrap_err();
    assert!(matches!(error, Error::Blocked { .. }), "{error:?}");
}

#[test]
fn a_job_needs_room_for_the_build_each_new_folder_and_each_first_kept_folder() {
    let setup = Setup::release();
    let runners = setup.runners();
    let engine = setup.job_engine(Vec::new());
    let (_, crossover) = engine.dxmt_runner(&runners.crossover).unwrap();
    let (_, yaagl) = engine.dxmt_runner(&runners.yaagl).unwrap();
    fs::create_dir_all(&yaagl.kept).unwrap();
    let places = [&crossover, &yaagl];
    assert_eq!(
        space_needs(&setup.paths, &places, true),
        [
            (setup.paths.downloads(), BUILD_BYTES),
            (crossover.dir.clone(), FOLDER_BYTES),
            (crossover.kept.clone(), FOLDER_BYTES),
            (yaagl.dir.clone(), FOLDER_BYTES),
        ]
    );
    assert_eq!(
        space_needs(&setup.paths, &places, false),
        [
            (crossover.dir.clone(), FOLDER_BYTES),
            (yaagl.dir.clone(), FOLDER_BYTES),
        ]
    );
}

// Bottles.

const DXMT_ENV: &str = "\"CX_GRAPHICS_BACKEND\" = \"dxmt\"\n";
const NVEXT_LINE: &str = "\"DXMT_ENABLE_NVEXT\" = \"1\"";
const METALFX_LINE: &str = "\"D3DM_ENABLE_METALFX\" = \"1\"";
const BOTTLE_USER_REG: &str = "WINE REGISTRY Version 2
;; All keys relative to REGISTRY\\\\User\\\\S-1-5-21-0-0-0-1000

#arch=win64

[Environment] 1794223111
\"TEMP\"=\"C:\\\\temp\"
";

impl Setup {
    /// A made-up bottle named `name` with `env` in its environment, and
    /// CrossOver's placeholders in system32.
    fn bottle(&self, name: &str, env: &str) -> PathBuf {
        let dir = self.paths.bottle_dir.join(name);
        fs::create_dir_all(dir.join("drive_c/windows/system32")).unwrap();
        fs::write(
            dir.join("cxbottle.conf"),
            format!("[EnvironmentVariables]\n{env}"),
        )
        .unwrap();
        fs::write(dir.join("user.reg"), BOTTLE_USER_REG).unwrap();
        for dll in MIRRORED {
            fs::write(system32(&dir, dll), format!("placeholder for {dll}")).unwrap();
        }
        dir
    }

    fn install_with(
        &self,
        engine: &Engine,
        runners: &[PathBuf],
        bottles: &[PathBuf],
        sink: &Recorder,
    ) -> Result<DxmtJobReport> {
        let own = self.crossover_app();
        engine.install_dxmt(
            Some(&DxmtBuild::Release(release(&self.archive))),
            &crate::identity::testing::legacy_cards(runners),
            // The bottles take the first CrossOver named, else this setup's.
            (!bottles.is_empty()).then_some(DxmtBottles {
                source: runners
                    .iter()
                    .find(|runner| runner.extension().is_some_and(|e| e == "app"))
                    .map_or(own.as_path(), PathBuf::as_path),
                bottles,
            }),
            false,
            sink,
            &sink.cancel,
        )
    }
}

fn system32(bottle: &Path, dll: &str) -> PathBuf {
    bottle.join("drive_c/windows/system32").join(dll)
}

fn files(result: &DxmtBottleResult) -> Vec<(String, Outcome)> {
    result
        .files
        .iter()
        .map(|f| (f.label.clone(), f.outcome.clone()))
        .collect()
}

#[test]
fn a_dxmt_bottle_gets_the_root_the_switch_and_dxmt_s_nvidia_dlls() {
    let setup = Setup::release();
    let runners = setup.runners();
    let games = setup.bottle("Games", DXMT_ENV);
    let sink = Recorder::new(None);
    let report = setup
        .install_with(
            &setup.job_engine(Vec::new()),
            std::slice::from_ref(&runners.crossover),
            std::slice::from_ref(&games),
            &sink,
        )
        .unwrap();
    // Named as a bottle, so one named like a component reads as one.
    assert!(
        sink.steps
            .borrow()
            .contains(&"Putting DXMT into the bottle “Games”".to_owned())
    );
    assert!(
        sink.lines
            .borrow()
            .contains(&"Bottle Games: nvapi64.dll: patched".to_owned())
    );
    let [bottle] = &report.bottles[..] else {
        panic!("{report:?}");
    };
    assert_eq!(bottle.path, games);
    assert_eq!(bottle.name, "Games");
    assert_eq!(bottle.outcome, TargetOutcome::Done);
    assert_eq!(
        files(bottle),
        [
            (crate::certstore::TRUSTED_ROOT.to_owned(), Outcome::Patched),
            ("D3DM_ENABLE_METALFX".to_owned(), Outcome::Patched),
            ("DXMT_ENABLE_NVEXT".to_owned(), Outcome::Patched),
            ("nvapi64.dll".to_owned(), Outcome::Patched),
            ("nvngx.dll".to_owned(), Outcome::Patched),
        ]
    );
    assert!(bottle.files.iter().all(|f| f.after == FileState::Patched));
    let dxmt = runners
        .crossover
        .join("Contents/SharedSupport/CrossOver/lib/dxmt/x86_64-windows");
    for dll in MIRRORED {
        assert_eq!(
            fs::read(system32(&games, dll)).unwrap(),
            fs::read(dxmt.join(dll)).unwrap(),
            "{dll}"
        );
    }
    let conf = fs::read_to_string(games.join("cxbottle.conf")).unwrap();
    assert!(conf.contains(NVEXT_LINE), "{conf}");
    assert!(conf.contains(METALFX_LINE), "{conf}");
}

#[test]
fn a_bottle_s_own_switch_is_kept_and_its_dlls_still_go_in() {
    let setup = Setup::release();
    let runners = setup.runners();
    let off = format!("{DXMT_ENV}\"DXMT_ENABLE_NVEXT\" = \"0\"\n");
    let games = setup.bottle("Games", &off);
    let report = setup
        .install_with(
            &setup.job_engine(Vec::new()),
            std::slice::from_ref(&runners.crossover),
            std::slice::from_ref(&games),
            &Recorder::new(None),
        )
        .unwrap();
    let [_, metalfx, nvext, nvapi, ..] = &report.bottles[0].files[..] else {
        panic!("{report:?}");
    };
    assert_eq!(nvext.outcome, Outcome::Unchanged);
    assert_eq!(
        nvext.note.as_deref(),
        Some("NVIDIA extension turned off in this bottle's settings")
    );
    // CrossOver would sync the bottle's "0" back on to match METALFX.
    assert_eq!(
        (metalfx.after.clone(), metalfx.outcome.clone()),
        (FileState::Original, Outcome::Unchanged)
    );
    assert_eq!(
        metalfx.note.as_deref(),
        Some(
            "Left alone, since this bottle turns DXMT_ENABLE_NVEXT off and CrossOver keeps the pair alike"
        )
    );
    assert_eq!(nvapi.outcome, Outcome::Patched);
    assert_eq!(
        fs::read_to_string(games.join("cxbottle.conf")).unwrap(),
        format!("[EnvironmentVariables]\n{off}")
    );
}

#[test]
fn below_macos_26_a_bottle_gets_the_nvidia_extension_alone() {
    let setup = Setup::release();
    let runners = setup.runners();
    let games = setup.bottle("Games", DXMT_ENV);
    let engine = setup
        .job_engine(Vec::new())
        .with_macos_major(Some(METALFX_MACOS - 1));
    let report = setup
        .install_with(
            &engine,
            std::slice::from_ref(&runners.crossover),
            std::slice::from_ref(&games),
            &Recorder::new(None),
        )
        .unwrap();
    let [_, metalfx, nvext, ..] = &report.bottles[0].files[..] else {
        panic!("{report:?}");
    };
    assert_eq!(
        (metalfx.after.clone(), metalfx.outcome.clone()),
        (FileState::Original, Outcome::Unchanged)
    );
    assert_eq!(metalfx.note.as_deref(), Some(DLSS_NEEDS_MACOS));
    assert_eq!(nvext.outcome, Outcome::Patched);
    assert_eq!(
        fs::read_to_string(games.join("cxbottle.conf")).unwrap(),
        format!("[EnvironmentVariables]\n{NVEXT_LINE}\n{DXMT_ENV}")
    );
}

#[test]
fn restore_after_a_synced_pair_removes_only_the_keys_cuvee_added() {
    // The pair as CrossOver's DLSS setting leaves it, and METALFX alone,
    // which CrossOver completes when it next loads the bottle.
    for own in [
        format!("{METALFX_LINE}\n{NVEXT_LINE}\n"),
        format!("{METALFX_LINE}\n"),
    ] {
        let setup = Setup::release();
        let runners = setup.runners();
        let games = setup.bottle("Games", &format!("{own}{DXMT_ENV}"));
        let before = fs::read_to_string(games.join("cxbottle.conf")).unwrap();
        let engine = setup.job_engine(Vec::new());
        let report = setup
            .install_with(
                &engine,
                std::slice::from_ref(&runners.crossover),
                std::slice::from_ref(&games),
                &Recorder::new(None),
            )
            .unwrap();
        let added = own.lines().count() == 1;
        assert_eq!(
            report.bottles[0].files[2].outcome,
            if added {
                Outcome::Patched
            } else {
                Outcome::Unchanged
            },
            "{own}"
        );
        let report = engine
            .restore_dxmt(&[], std::slice::from_ref(&games), &Recorder::new(None))
            .unwrap();
        let [_, metalfx, nvext, ..] = &report.bottles[0].files[..] else {
            panic!("{report:?}");
        };
        assert_eq!(
            (metalfx.after.clone(), metalfx.outcome.clone()),
            (FileState::Patched, Outcome::Unchanged),
            "{own}"
        );
        assert_eq!(
            nvext.outcome,
            if added {
                Outcome::Removed
            } else {
                Outcome::Unchanged
            },
            "{own}"
        );
        assert_eq!(
            fs::read_to_string(games.join("cxbottle.conf")).unwrap(),
            before,
            "{own}"
        );
    }
}

#[test]
fn restore_keeps_a_key_the_gptk_step_still_relies_on() {
    let setup = Setup::release();
    let runners = setup.runners();
    let games = setup.bottle("Games", DXMT_ENV);
    let engine = setup.job_engine(Vec::new());
    // The bottle's GPTK step ran first, while it used D3DMetal.
    engine.dlss_on(&games, SwitchStep::Gptk);
    let gptk = fs::read_to_string(games.join("cxbottle.conf")).unwrap();
    setup
        .install_with(
            &engine,
            std::slice::from_ref(&runners.crossover),
            std::slice::from_ref(&games),
            &Recorder::new(None),
        )
        .unwrap();
    let keep = setup.paths.bottle(&games);
    for record in [METALFX_RECORD, NVEXT_RECORD] {
        assert_eq!(
            fs::read_to_string(keep.join(record)).unwrap(),
            "gptk\ndxmt\n",
            "{record}"
        );
    }
    let report = engine
        .restore_dxmt(&[], std::slice::from_ref(&games), &Recorder::new(None))
        .unwrap();
    for switch in &report.bottles[0].files[1..3] {
        assert_eq!(
            (switch.after.clone(), switch.outcome.clone()),
            (FileState::Patched, Outcome::Unchanged),
            "{}",
            switch.label
        );
        assert_eq!(
            switch.note.as_deref(),
            Some("Kept, since Cuvee's GPTK step still needs it")
        );
    }
    for record in [METALFX_RECORD, NVEXT_RECORD] {
        assert_eq!(fs::read_to_string(keep.join(record)).unwrap(), "gptk\n");
    }
    assert_eq!(
        fs::read_to_string(games.join("cxbottle.conf")).unwrap(),
        gptk
    );
}

#[test]
fn a_bottle_of_another_backend_is_left_alone_saying_why() {
    let setup = Setup::release();
    let runners = setup.runners();
    let named = [
        (
            setup.bottle("D3DMetal", "\"CX_GRAPHICS_BACKEND\" = \"d3dmetal\"\n"),
            "This bottle runs games with D3DMetal, which does not load DXMT's DLLs. Its NVAPI comes from GPTK.",
        ),
        (
            setup.bottle("Dxvk", "\"CX_GRAPHICS_BACKEND\" = \"dxvk\"\n"),
            "This bottle does not use DXMT (CX_GRAPHICS_BACKEND is dxvk).",
        ),
        (
            setup.bottle("None", ""),
            "This bottle does not use DXMT (CX_GRAPHICS_BACKEND is not set).",
        ),
    ];
    let before: Vec<_> = named.iter().map(|(dir, _)| snapshot(dir)).collect();
    let bottles: Vec<PathBuf> = named.iter().map(|(dir, _)| dir.clone()).collect();
    let sink = Recorder::new(None);
    let report = setup
        .install_with(
            &setup.job_engine(Vec::new()),
            std::slice::from_ref(&runners.crossover),
            &bottles,
            &sink,
        )
        .unwrap();
    assert!(
        sink.lines
            .borrow()
            .contains(&format!("Bottle D3DMetal: {}", named[0].1)),
        "{:?}",
        sink.lines.borrow()
    );
    for (((dir, why), result), before) in named.iter().zip(&report.bottles).zip(&before) {
        assert_eq!(
            result.outcome,
            TargetOutcome::Refused {
                reason: (*why).to_owned()
            }
        );
        assert_eq!(result.files.len(), 5);
        assert!(result.files.iter().all(|f| f.outcome == Outcome::Unchanged));
        assert_eq!(&snapshot(dir), before);
    }
}

#[test]
fn a_bottle_waits_for_a_crossover_of_the_job_with_cuvee_s_dxmt() {
    let setup = Setup::release();
    let runners = setup.runners();
    let games = setup.bottle("Games", DXMT_ENV);
    let before = snapshot(&games);
    let engine = setup.job_engine(Vec::new());
    let report = setup
        .install_with(
            &engine,
            std::slice::from_ref(&runners.yaagl),
            std::slice::from_ref(&games),
            &Recorder::new(None),
        )
        .unwrap();
    assert_eq!(
        report.bottles[0].outcome,
        TargetOutcome::Refused {
            reason: "Install DXMT into CrossOver first.".into()
        }
    );
    // A folder Cuvee cannot tell, so CrossOver's install is refused.
    write(
        &runners
            .crossover
            .join("Contents/SharedSupport/CrossOver/lib/dxmt/x86_64-windows/d3d11.dll"),
        &signed_dll(Some(identity()), 7),
    );
    let report = setup
        .install_with(
            &engine,
            &[runners.crossover.clone(), runners.yaagl.clone()],
            std::slice::from_ref(&games),
            &Recorder::new(None),
        )
        .unwrap();
    assert_eq!(
        report.bottles[0].outcome,
        TargetOutcome::Refused {
            reason: "Install DXMT into CrossOver first.".into()
        }
    );
    assert_eq!(snapshot(&games), before);
}

#[test]
fn a_cancel_before_a_bottle_leaves_it() {
    let setup = Setup::new(release_archive(false));
    let runners = setup.runners();
    let games = setup.bottle("Games", DXMT_ENV);
    let before = snapshot(&games);
    let report = setup
        .install_with(
            &setup.job_engine(Vec::new()),
            std::slice::from_ref(&runners.crossover),
            std::slice::from_ref(&games),
            &Recorder::new(Some("Installing DXMT")),
        )
        .unwrap();
    assert_eq!(outcomes(&report), [TargetOutcome::Done]);
    assert_eq!(
        report.bottles[0].outcome,
        TargetOutcome::Cancelled {
            reason: CANCELLED_BEFORE_BOTTLE.into()
        }
    );
    assert_eq!(snapshot(&games), before);
}

#[test]
fn a_bottle_in_use_or_another_crossover_running_blocks_before_the_download() {
    use crate::crossover::testing::{WineRunning, winedevice};
    let setup = Setup::release();
    let runners = setup.runners();
    let games = setup.bottle("Games", DXMT_ENV);
    let in_use = setup
        .job_engine(Vec::new())
        .with_process_probe(Box::new(WineRunning(Ok(vec![winedevice(
            7,
            &[&games.join("drive_c/windows/system32")],
        )]))));
    let other = crate::testing::crossover_bundle(setup.tmp.path(), "CrossOver Preview", "27.0.0.2");
    let running = setup.job_engine(vec![other.join("Contents/MacOS/CrossOver")]);
    for (engine, blocker) in [
        (
            in_use,
            Blocker::InUse {
                app: games.clone(),
                pid: 7,
                name: "winedevice.exe".into(),
            },
        ),
        (running, Blocker::Running { app: other.clone() }),
    ] {
        let error = setup
            .install_with(
                &engine,
                std::slice::from_ref(&runners.crossover),
                std::slice::from_ref(&games),
                &Recorder::new(None),
            )
            .unwrap_err();
        assert!(
            matches!(&error, Error::Blocked { reasons } if reasons == std::slice::from_ref(&blocker)),
            "{error:?}"
        );
    }
    assert!(setup.server.seen().is_empty());
}

#[test]
fn another_crossover_running_does_not_block_a_bottle_left_alone() {
    let setup = Setup::release();
    let runners = setup.runners();
    let d3dmetal = setup.bottle("D3DMetal", "\"CX_GRAPHICS_BACKEND\" = \"d3dmetal\"\n");
    let other = crate::testing::crossover_bundle(setup.tmp.path(), "CrossOver Preview", "27.0.0.2");
    let report = setup
        .install_with(
            &setup.job_engine(vec![other.join("Contents/MacOS/CrossOver")]),
            std::slice::from_ref(&runners.crossover),
            std::slice::from_ref(&d3dmetal),
            &Recorder::new(None),
        )
        .unwrap();
    assert!(matches!(
        report.bottles[0].outcome,
        TargetOutcome::Refused { .. }
    ));
}

#[test]
fn a_bottle_that_cannot_be_written_blocks_the_job() {
    use std::os::unix::fs::PermissionsExt;
    let setup = Setup::release();
    let runners = setup.runners();
    let games = setup.bottle("Games", DXMT_ENV);
    let locked = games.join("drive_c/windows/system32");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    let error = setup
        .install_with(
            &setup.job_engine(Vec::new()),
            std::slice::from_ref(&runners.crossover),
            std::slice::from_ref(&games),
            &Recorder::new(None),
        )
        .unwrap_err();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        matches!(&error, Error::Blocked { reasons } if reasons == &[Blocker::NotWritable { path: locked.clone() }]),
        "{error:?}"
    );
}

#[test]
fn restore_puts_back_what_a_bottle_had_before_dxmt() {
    let setup = Setup::release();
    let runners = setup.runners();
    let games = setup.bottle("Games", DXMT_ENV);
    let before = snapshot(&games);
    let engine = setup.job_engine(Vec::new());
    setup
        .install_with(
            &engine,
            std::slice::from_ref(&runners.crossover),
            std::slice::from_ref(&games),
            &Recorder::new(None),
        )
        .unwrap();
    // The bottle alone: its CrossOver need not be named.
    let report = engine
        .restore_dxmt(&[], std::slice::from_ref(&games), &Recorder::new(None))
        .unwrap();
    let [bottle] = &report.bottles[..] else {
        panic!("{report:?}");
    };
    assert_eq!(bottle.outcome, TargetOutcome::Done);
    assert_eq!(
        files(bottle),
        [
            (crate::certstore::TRUSTED_ROOT.to_owned(), Outcome::Removed),
            ("D3DM_ENABLE_METALFX".to_owned(), Outcome::Removed),
            ("DXMT_ENABLE_NVEXT".to_owned(), Outcome::Removed),
            (
                "nvapi64.dll".to_owned(),
                Outcome::Restored {
                    signature_verified: true
                }
            ),
            (
                "nvngx.dll".to_owned(),
                Outcome::Restored {
                    signature_verified: true
                }
            ),
        ]
    );
    assert_eq!(snapshot(&games), before);
    for record in [NVEXT_RECORD, METALFX_RECORD] {
        assert!(
            !setup.paths.bottle(&games).join(record).exists(),
            "{record}"
        );
    }
}

#[test]
fn restore_leaves_gptk_s_copy_and_the_root_it_needs() {
    let setup = Setup::release();
    let runners = setup.runners();
    let games = setup.bottle("Games", DXMT_ENV);
    let engine = setup.job_engine(Vec::new());
    setup
        .install_with(
            &engine,
            std::slice::from_ref(&runners.crossover),
            std::slice::from_ref(&games),
            &Recorder::new(None),
        )
        .unwrap();
    // GPTK's copy of nvngx.dll replaces DXMT's since.
    let gptk = setup.tmp.path().join("gptk-nvngx.dll");
    fs::write(&gptk, signed_dll(Some(identity()), 3)).unwrap();
    let root = crate::signing::kept_root(&setup.paths.signing()).unwrap();
    let (_, mirror) = engine.bottle_mirror(&games);
    mirror.mirror("nvngx.dll", &gptk, &root, Copier::Gptk);
    let report = engine
        .restore_dxmt(&[], std::slice::from_ref(&games), &Recorder::new(None))
        .unwrap();
    let files = files(&report.bottles[0]);
    assert_eq!(
        files[0],
        (
            crate::certstore::TRUSTED_ROOT.to_owned(),
            Outcome::Refused {
                reason: KEPT_FOR_DLLS.into()
            }
        )
    );
    assert_eq!(files[4], ("nvngx.dll".to_owned(), Outcome::Unchanged));
    assert_eq!(
        fs::read(system32(&games, "nvngx.dll")).unwrap(),
        signed_dll(Some(identity()), 3)
    );
    assert_eq!(
        fs::read(system32(&games, "nvapi64.dll")).unwrap(),
        b"placeholder for nvapi64.dll"
    );
}

#[test]
fn a_bottle_s_settings_that_cannot_be_written_block_the_job() {
    use std::os::unix::fs::PermissionsExt;
    let setup = Setup::release();
    let runners = setup.runners();
    let games = setup.bottle("Games", DXMT_ENV);
    let conf = games.join("cxbottle.conf");
    fs::set_permissions(&conf, fs::Permissions::from_mode(0o444)).unwrap();
    let error = setup
        .install_with(
            &setup.job_engine(Vec::new()),
            std::slice::from_ref(&runners.crossover),
            std::slice::from_ref(&games),
            &Recorder::new(None),
        )
        .unwrap_err();
    fs::set_permissions(&conf, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(
        matches!(&error, Error::Blocked { reasons } if reasons == &[Blocker::NotWritable { path: conf.clone() }]),
        "{error:?}"
    );
    assert!(setup.server.seen().is_empty());
}

#[test]
fn a_bottle_s_originals_and_record_are_kept_under_mirror() {
    let setup = Setup::release();
    let runners = setup.runners();
    let games = setup.bottle("Games", DXMT_ENV);
    setup
        .install_with(
            &setup.job_engine(Vec::new()),
            std::slice::from_ref(&runners.crossover),
            std::slice::from_ref(&games),
            &Recorder::new(None),
        )
        .unwrap();
    let keep = setup.paths.bottle(&games);
    let mut kept: Vec<String> = crate::gptk::tree::Manifest::of_tree(&keep, None)
        .unwrap()
        .files
        .into_keys()
        .collect();
    kept.sort();
    assert_eq!(
        kept,
        [
            "ca.added",
            "metalfx.added",
            "mirror/mirrored",
            "mirror/system32/nvapi64.dll",
            "mirror/system32/nvngx.dll",
            "nvext.added",
        ]
    );
    assert_eq!(
        fs::read(keep.join("mirror/system32/nvapi64.dll")).unwrap(),
        b"placeholder for nvapi64.dll"
    );
}

#[test]
fn a_bottle_s_view_tells_dxmt_s_copies_and_the_switch_cuvee_added() {
    let setup = Setup::release();
    let runners = setup.runners();
    let games = setup.bottle("Games", DXMT_ENV);
    let engine = setup.job_engine(Vec::new());
    let seen = |engine: &Engine| {
        let bottle = engine.bottle_at(&games).unwrap();
        let copiers: Vec<Option<Copier>> = bottle.mirrored_dlls.iter().map(|d| d.copier).collect();
        (
            copiers,
            bottle.nvidia_extension,
            bottle.nvidia_extension_added,
            bottle.restorable,
        )
    };
    assert_eq!(seen(&engine), (vec![None, None], false, false, vec![]));
    setup
        .install_with(
            &engine,
            std::slice::from_ref(&runners.crossover),
            std::slice::from_ref(&games),
            &Recorder::new(None),
        )
        .unwrap();
    assert_eq!(
        seen(&engine),
        (
            vec![Some(Copier::Dxmt), Some(Copier::Dxmt)],
            true,
            true,
            vec![Copier::Dxmt]
        )
    );
    engine
        .restore_dxmt(&[], std::slice::from_ref(&games), &Recorder::new(None))
        .unwrap();
    assert_eq!(seen(&engine), (vec![None, None], false, false, vec![]));
}

#[test]
fn a_bottle_with_only_the_switch_cuvee_added_has_dxmt_s_restore() {
    let setup = Setup::release();
    let games = setup.bottle("Games", &format!("{DXMT_ENV}{NVEXT_LINE}\n"));
    let keep = setup.paths.bottle(&games);
    fs::create_dir_all(&keep).unwrap();
    let engine = setup.job_engine(Vec::new());
    assert!(engine.bottle_at(&games).unwrap().restorable.is_empty());
    fs::write(keep.join(NVEXT_RECORD), b"").unwrap();
    let bottle = engine.bottle_at(&games).unwrap();
    assert_eq!(
        (bottle.trusts_cuvee_ca, bottle.restorable),
        (FileState::Original, vec![Copier::Dxmt])
    );
}

#[test]
fn a_bottle_whose_dxmt_copies_were_replaced_still_has_dxmt_s_restore() {
    // The DLLs are someone else's now, but the root they needed is still
    // trusted, and either Restore takes it out.
    let setup = Setup::release();
    let runners = setup.runners();
    let games = setup.bottle("Games", DXMT_ENV);
    let engine = setup.job_engine(Vec::new());
    setup
        .install_with(
            &engine,
            std::slice::from_ref(&runners.crossover),
            std::slice::from_ref(&games),
            &Recorder::new(None),
        )
        .unwrap();
    for dll in MIRRORED {
        write(
            &crate::gptk::mirror::in_bottle(&games, dll),
            b"replaced by hand",
        );
    }
    let mut config = fs::read_to_string(games.join("cxbottle.conf")).unwrap();
    config = config.replace(&format!("{NVEXT_LINE}\n"), "");
    fs::write(games.join("cxbottle.conf"), config).unwrap();
    let bottle = engine.bottle_at(&games).unwrap();
    assert_eq!(
        (
            bottle.nvidia_extension_added,
            bottle.trusts_cuvee_ca,
            bottle.restorable
        ),
        (false, FileState::Patched, vec![Copier::Gptk, Copier::Dxmt])
    );
    let report = engine
        .restore_dxmt(&[], std::slice::from_ref(&games), &Recorder::new(None))
        .unwrap();
    assert_eq!(report.bottles[0].files[0].after, FileState::Original);
}

#[test]
fn a_bottle_s_view_tells_the_card_its_dxmt_nvapi_copy_holds() {
    // A build whose NVAPI Cuvee patches.
    let setup = Setup::new(release_archive(false));
    let runners = setup.runners();
    let games = setup.bottle("Games", DXMT_ENV);
    let engine = setup.job_engine(Vec::new());
    let card = |engine: &Engine| engine.bottle_at(&games).unwrap().dxmt_card;
    assert_eq!(card(&engine), None);
    setup
        .install_with(
            &engine,
            std::slice::from_ref(&runners.crossover),
            std::slice::from_ref(&games),
            &Recorder::new(None),
        )
        .unwrap();
    // The job gives CrossOver its legacy card, the RTX 5090.
    assert_eq!(card(&engine), Some(Card::Rtx5090));
    // A copy someone else put there, even one telling a card, is not read.
    write(
        &system32(&games, "nvapi64.dll"),
        &fs::read(
            runners
                .crossover
                .join("Contents/SharedSupport/CrossOver/lib/dxmt/x86_64-windows/nvapi64.dll"),
        )
        .unwrap()
        .into_iter()
        .chain([0])
        .collect::<Vec<u8>>(),
    );
    assert_eq!(card(&engine), None);
}

#[test]
fn a_bottle_s_copy_of_an_nvapi_that_names_no_card_tells_no_card() {
    // A build whose NVAPI names no card, as DXMT's before GetFullName.
    let dll = Dll::names_no_card();
    let setup = Setup::new(release_archive_with_nvapi(false, &dll.bytes()));
    let runners = setup.runners();
    let games = setup.bottle("Games", DXMT_ENV);
    let engine = setup.job_engine(Vec::new());
    setup
        .install_with(
            &engine,
            std::slice::from_ref(&runners.crossover),
            std::slice::from_ref(&games),
            &Recorder::new(None),
        )
        .unwrap();
    let bottle = engine.bottle_at(&games).unwrap();
    // The copy is DXMT's and still there, so only what it tells decides.
    let nvapi = bottle
        .mirrored_dlls
        .iter()
        .find(|dll| dll.file.label == "nvapi64.dll")
        .unwrap();
    assert_eq!(nvapi.copier, Some(crate::gptk::mirror::Copier::Dxmt));
    assert_eq!(nvapi.file.after, FileState::Patched);
    assert_eq!(bottle.dxmt_card, None);
}

// Bottles alone.

impl Setup {
    /// Another CrossOver named `name`, with its own DXMT.
    fn another_crossover(&self, name: &str) -> PathBuf {
        let app = crate::testing::crossover_bundle(self.tmp.path(), name, "27.0.0.2");
        let dxmt = app.join("Contents/SharedSupport/CrossOver/lib/dxmt");
        write(
            &dxmt.join("x86_64-windows/d3d11.dll"),
            &signed_dll(Some(foreign_identity()), 1),
        );
        write(
            &dxmt.join("x86_64-windows/nvapi64.dll"),
            &Dll::shipped().bytes(),
        );
        write(&dxmt.join("x86_64-unix/winemetal.so"), b"vendor winemetal");
        app
    }

    /// An engine without a key store, which bottles alone do not need.
    fn keyless_engine(&self) -> Engine {
        Engine::new(self.paths_here())
            .with_github(GithubClient::local(
                self.server.port,
                Duration::from_secs(2),
            ))
            .with_signer(Box::new(FakeSigner::default()))
            .with_process_probe(Box::new(Running(Vec::new())))
    }

    /// Where [`Setup::runners`] puts its CrossOver.
    fn crossover_app(&self) -> PathBuf {
        self.tmp.path().join("Applications/CrossOver.app")
    }

    /// Installs `bottles` alone, with no build, from the CrossOver at
    /// [`Setup::crossover_app`].
    fn bottles_alone(&self, engine: &Engine, bottles: &[PathBuf]) -> Result<DxmtJobReport> {
        let sink = Recorder::new(None);
        engine.install_dxmt(
            None,
            &crate::identity::testing::legacy_cards(&[]),
            Some(DxmtBottles {
                source: &self.crossover_app(),
                bottles,
            }),
            false,
            &sink,
            &sink.cancel,
        )
    }
}

#[test]
fn bottles_alone_take_cuvee_s_dxmt_from_a_crossover_found_without_a_download() {
    let setup = Setup::release();
    let runners = setup.runners();
    setup
        .install_with(
            &setup.job_engine(Vec::new()),
            std::slice::from_ref(&runners.crossover),
            &[],
            &Recorder::new(None),
        )
        .unwrap();
    let asked = setup.server.seen().len();
    let games = setup.bottle("Games", DXMT_ENV);
    let report = setup
        .bottles_alone(&setup.keyless_engine(), std::slice::from_ref(&games))
        .unwrap();
    assert!(report.runners.is_empty());
    let [bottle] = &report.bottles[..] else {
        panic!("{report:?}");
    };
    assert_eq!(bottle.outcome, TargetOutcome::Done);
    assert!(bottle.notes.is_empty());
    let dxmt = runners
        .crossover
        .join("Contents/SharedSupport/CrossOver/lib/dxmt/x86_64-windows");
    for dll in MIRRORED {
        assert_eq!(
            fs::read(system32(&games, dll)).unwrap(),
            fs::read(dxmt.join(dll)).unwrap(),
            "{dll}"
        );
    }
    assert_eq!(setup.server.seen().len(), asked, "no download");
}

#[test]
fn bottles_alone_are_blocked_as_any_bottle_job_is() {
    use crate::crossover::testing::{WineRunning, winedevice};
    let setup = Setup::release();
    let runners = setup.runners();
    let games = setup.bottle("Games", DXMT_ENV);
    let in_use = setup
        .keyless_engine()
        .with_process_probe(Box::new(WineRunning(Ok(vec![winedevice(
            7,
            &[&games.join("drive_c/windows/system32")],
        )]))));
    let running = setup
        .keyless_engine()
        .with_process_probe(Box::new(Running(vec![
            runners.crossover.join("Contents/MacOS/CrossOver"),
        ])));
    for (engine, blocker) in [
        (
            in_use,
            Blocker::InUse {
                app: games.clone(),
                pid: 7,
                name: "winedevice.exe".into(),
            },
        ),
        (
            running,
            Blocker::Running {
                app: runners.crossover.clone(),
            },
        ),
    ] {
        let error = setup
            .bottles_alone(&engine, std::slice::from_ref(&games))
            .unwrap_err();
        assert!(
            matches!(&error, Error::Blocked { reasons } if reasons == std::slice::from_ref(&blocker)),
            "{error:?}"
        );
    }
}

#[test]
fn bottles_alone_cancelled_before_they_start_change_nothing() {
    let setup = Setup::release();
    setup.runners();
    let games = setup.bottle("Games", DXMT_ENV);
    let sink = Recorder::new(None);
    sink.cancel.cancel();
    let error = setup
        .keyless_engine()
        .install_dxmt(
            None,
            &crate::identity::testing::legacy_cards(&[]),
            Some(DxmtBottles {
                source: &setup.crossover_app(),
                bottles: std::slice::from_ref(&games),
            }),
            false,
            &sink,
            &sink.cancel,
        )
        .unwrap_err();
    assert!(matches!(error, Error::Cancelled), "{error:?}");
}

/// Stands in for macOS refusing a write for want of App Management.
fn refused(_: &Path) -> std::io::Result<()> {
    Err(std::io::Error::from_raw_os_error(
        rustix::io::Errno::PERM.raw_os_error(),
    ))
}

#[test]
fn a_bundle_refusing_the_write_stops_dxmt_before_it_starts() {
    let setup = Setup::release();
    let runners = setup.runners();
    let before = snapshot(&runners.crossover);
    let engine = setup.job_engine(Vec::new()).with_bundle_write(refused);
    let installed = setup.install_with(
        &engine,
        std::slice::from_ref(&runners.crossover),
        &[],
        &Recorder::new(None),
    );
    let restored = engine.restore_dxmt(
        std::slice::from_ref(&runners.crossover),
        &[],
        &Recorder::new(None),
    );
    for result in [installed.map(|_| ()), restored.map(|_| ())] {
        assert!(
            matches!(&result, Err(Error::Blocked { reasons }) if reasons == &[Blocker::NeedsAppManagement { app: runners.crossover.clone() }]),
            "{result:?}"
        );
    }
    assert_eq!(snapshot(&runners.crossover), before);
}

/// A release with an arm64 half whose nvapi64.dll is `arm64_nvapi`.
fn arm64_release(arm64_nvapi: &[u8]) -> Setup {
    Setup::new(archive(|root| {
        let top = root.join(TAG);
        write_64(&top, false);
        write_32(&top);
        write_arm64(&top);
        fs::write(
            top.join("x86_64-windows/nvapi64.dll"),
            Dll::shipped().bytes(),
        )
        .unwrap();
        fs::write(top.join("aarch64-windows/nvapi64.dll"), arm64_nvapi).unwrap();
    }))
}

/// Gives the CrossOver of `runners` arm64 Wine, so it runs Arm bottles.
fn runs_arm_bottles(runners: &Runners) {
    fs::create_dir_all(
        runners
            .crossover
            .join("Contents/SharedSupport/CrossOver/lib/wine/aarch64-unix"),
    )
    .unwrap();
}

fn install_into_crossover(setup: &Setup, runners: &Runners, sink: &Recorder) -> DxmtJobReport {
    setup
        .job_engine(Vec::new())
        .install_dxmt(
            Some(&DxmtBuild::Release(release(&setup.archive))),
            &crate::identity::testing::legacy_cards(std::slice::from_ref(&runners.crossover)),
            None,
            false,
            sink,
            &sink.cancel,
        )
        .unwrap()
}

#[test]
fn a_build_with_arm_files_goes_into_a_crossover_s_arm_bottles_too() {
    let setup = arm64_release(&Dll::arm64x().bytes());
    let runners = setup.runners();
    runs_arm_bottles(&runners);
    let sink = Recorder::new(None);
    let report = install_into_crossover(&setup, &runners, &sink);
    assert_eq!(outcomes(&report), [TargetOutcome::Done]);
    let crossover = &report.runners[0];
    assert!(crossover.notes.is_empty());
    assert_eq!(
        crossover.view.arm64.as_ref().map(|arm| arm.nvapi.clone()),
        Some(NvapiIdentity::Patched {
            card: Card::Rtx5090
        })
    );
}

#[test]
fn a_build_without_arm_files_tells_a_crossover_with_arm_bottles_so() {
    let setup = Setup::new(release_archive(false));
    let runners = setup.runners();
    runs_arm_bottles(&runners);
    let sink = Recorder::new(None);
    let report = install_into_crossover(&setup, &runners, &sink);
    assert_eq!(outcomes(&report), [TargetOutcome::Done]);
    assert_eq!(report.runners[0].notes, [NO_ARM_FILES]);
    assert!(
        sink.lines
            .borrow()
            .contains(&format!("CrossOver: {NO_ARM_FILES}"))
    );
    // A CrossOver without Arm bottles is told nothing of them.
    let setup = Setup::new(release_archive(false));
    let runners = setup.runners();
    let report = install_into_crossover(&setup, &runners, &Recorder::new(None));
    assert!(report.runners[0].notes.is_empty());
}

#[test]
fn an_arm64_nvapi_that_cannot_tell_the_card_is_partly_done_with_why() {
    use crate::dxmt::nvapi::testing::{ARM64_BRANCH_AT, ARM64_VIEW_DATA, RDATA};
    let mut dll = Dll::arm64x();
    dll.put(RDATA, ARM64_VIEW_DATA[1] + ARM64_BRANCH_AT, b"r{}_001\0");
    let setup = arm64_release(&dll.bytes());
    let runners = setup.runners();
    runs_arm_bottles(&runners);
    let sink = Recorder::new(None);
    let report = install_into_crossover(&setup, &runners, &sink);
    let reason = "DXMT is in, but its NVAPI for Arm bottles could not be made to tell games RTX 5090, so it is as DXMT ships it.";
    assert_eq!(
        outcomes(&report),
        [TargetOutcome::PartlyDone {
            reason: reason.into()
        }]
    );
    assert!(
        sink.lines.borrow().contains(&format!(
            "CrossOver: {reason} Cuvee cannot patch it: its branch is found 1 times where an ARM64X image holds it twice."
        )),
        "{:?}",
        sink.lines.borrow()
    );
    // Its x86_64 NVAPI tells the card all the same.
    assert_eq!(
        report.runners[0].view.nvapi,
        NvapiIdentity::Patched {
            card: Card::Rtx5090
        }
    );
}

impl Setup {
    /// An Arm bottle using DXMT, as CrossOver 27 makes one.
    fn arm_bottle(&self, name: &str) -> PathBuf {
        let dir = self.bottle(name, DXMT_ENV);
        let conf = dir.join("cxbottle.conf");
        let text = fs::read_to_string(&conf).unwrap();
        fs::write(&conf, format!("[Bottle]\n\"WineArch\" = \"arm64\"\n{text}")).unwrap();
        dir
    }
}

#[test]
fn an_arm_bottle_gets_dxmt_s_arm64_nvidia_dlls() {
    let setup = arm64_release(&Dll::arm64x().bytes());
    let runners = setup.runners();
    runs_arm_bottles(&runners);
    let arm = setup.arm_bottle("Arm");
    let intel = setup.bottle("Intel", DXMT_ENV);
    let sink = Recorder::new(None);
    let report = setup
        .install_with(
            &setup.job_engine(Vec::new()),
            std::slice::from_ref(&runners.crossover),
            &[arm.clone(), intel.clone()],
            &sink,
        )
        .unwrap();
    assert!(
        report
            .bottles
            .iter()
            .all(|b| b.outcome == TargetOutcome::Done),
        "{report:?}"
    );
    let dxmt = runners
        .crossover
        .join("Contents/SharedSupport/CrossOver/lib/dxmt");
    for (bottle, folder) in [(&arm, "aarch64-windows"), (&intel, "x86_64-windows")] {
        for dll in MIRRORED {
            assert_eq!(
                fs::read(system32(bottle, dll)).unwrap(),
                fs::read(dxmt.join(folder).join(dll)).unwrap(),
                "{} {dll}",
                bottle.display()
            );
        }
    }
}

#[test]
fn an_arm_bottle_is_left_alone_when_the_crossover_has_no_arm_dxmt() {
    let setup = Setup::release();
    let runners = setup.runners();
    let arm = setup.arm_bottle("Arm");
    let before = snapshot(&arm);
    let sink = Recorder::new(None);
    let report = setup
        .install_with(
            &setup.job_engine(Vec::new()),
            std::slice::from_ref(&runners.crossover),
            std::slice::from_ref(&arm),
            &sink,
        )
        .unwrap();
    assert_eq!(
        report.bottles[0].outcome,
        TargetOutcome::Refused {
            reason: "This is an Arm bottle, and CrossOver's DXMT has no Arm files.".into()
        }
    );
    assert_eq!(snapshot(&arm), before);
}

/// CrossOver 27 after Cuvee put in an x86-only build: its Arm side is
/// still CrossOver's own, whose NVAPI is signed and tells the RTX 4090.
#[test]
fn an_arm_bottle_beside_crossover_s_own_arm_dxmt_keeps_it_and_is_told_so() {
    let setup = Setup::new(release_archive(false));
    let runners = setup.runners();
    runs_arm_bottles(&runners);
    let dxmt = runners
        .crossover
        .join("Contents/SharedSupport/CrossOver/lib/dxmt");
    let vendor = crate::authenticode::sign_pe(&Dll::arm64x().bytes(), foreign_identity()).unwrap();
    write(&dxmt.join("aarch64-windows/nvapi64.dll"), &vendor);
    write(
        &dxmt.join("aarch64-unix/winemetal.so"),
        b"vendor arm winemetal",
    );
    let arm = setup.arm_bottle("Arm");
    // Its NVIDIA mode on by its own setting, so its NVAPI answers.
    let conf = arm.join("cxbottle.conf");
    let text = fs::read_to_string(&conf).unwrap();
    fs::write(&conf, format!("{text}\"DXMT_ENABLE_NVEXT\" = \"1\"\n")).unwrap();
    // As CrossOver makes it: Wine's placeholder loads DXMT's own NVAPI.
    fs::write(
        system32(&arm, "nvapi64.dll"),
        crate::games_see::testing::placeholder(),
    )
    .unwrap();
    let before = snapshot(&arm);
    let engine = setup.job_engine(Vec::new());
    let sink = Recorder::new(None);
    let report = setup
        .install_with(
            &engine,
            std::slice::from_ref(&runners.crossover),
            std::slice::from_ref(&arm),
            &sink,
        )
        .unwrap();
    assert_eq!(report.runners[0].notes, [NO_ARM_FILES]);
    // A working setup, left as it is rather than refused.
    assert_eq!(report.bottles[0].outcome, TargetOutcome::Unchanged);
    let keeps = "This Arm bottle keeps CrossOver's own DXMT, since the DXMT build Cuvee put in CrossOver has no Arm files.";
    assert_eq!(report.bottles[0].notes, [keeps]);
    assert!(
        sink.lines
            .borrow()
            .contains(&format!("Bottle Arm: {keeps}"))
    );
    assert_eq!(snapshot(&arm), before);
    assert_eq!(
        fs::read(dxmt.join("aarch64-windows/nvapi64.dll")).unwrap(),
        vendor
    );
    let see = engine
        .games_see_bottle(&arm, &runners.crossover, Card::Rtx5090)
        .unwrap();
    let nvapi = see
        .layers
        .iter()
        .find(|r| r.layer == crate::Layer::Nvapi)
        .unwrap();
    assert_eq!(nvapi.source, Some(dxmt.join("aarch64-windows/nvapi64.dll")));
    assert_eq!(nvapi.card.as_deref(), Some("RTX 4090"));
    assert_eq!(
        nvapi.short_of_card.as_deref(),
        Some("CrossOver's own DXMT's NVAPI reports RTX 4090, not the RTX 5090.")
    );
    assert_eq!(
        nvapi.left_as_is.as_deref(),
        Some(
            "Cuvee leaves this nvapi64.dll as CrossOver ships it, because the DXMT build in this CrossOver has no Arm files."
        )
    );
    assert_eq!(
        nvapi.remedies,
        [
            crate::Remedy::Card {
                card: Card::Rtx4090
            },
            crate::Remedy::OtherDxmtBuild
        ]
    );
}

/// A release with Direct3D 12 in its x86_64 half and an arm64 half, which
/// has it too when `arm_d3d12`.
fn d3d12_arm64_release(arm_d3d12: bool) -> Setup {
    Setup::new(archive(|root| {
        let top = root.join(TAG);
        write_64(&top, true);
        write_32(&top);
        write_arm64(&top);
        fs::write(
            top.join("x86_64-windows/nvapi64.dll"),
            Dll::shipped().bytes(),
        )
        .unwrap();
        fs::write(
            top.join("aarch64-windows/nvapi64.dll"),
            Dll::arm64x().bytes(),
        )
        .unwrap();
        if arm_d3d12 {
            fs::write(
                top.join("aarch64-windows/d3d12.dll"),
                builtin_dll(crate::dxmt::nvapi::testing::ARM64),
            )
            .unwrap();
        }
    }))
}

fn install_d3d12_into_crossover(
    setup: &Setup,
    runners: &Runners,
    sink: &Recorder,
) -> DxmtJobReport {
    setup
        .job_engine(Vec::new())
        .install_dxmt(
            Some(&DxmtBuild::Release(release(&setup.archive))),
            &crate::identity::testing::legacy_cards(std::slice::from_ref(&runners.crossover)),
            None,
            true,
            sink,
            &sink.cancel,
        )
        .unwrap()
}

#[test]
fn direct3d_12_for_a_crossover_with_arm_bottles_says_its_arm_bottles_get_none() {
    let setup = d3d12_arm64_release(false);
    let runners = setup.runners();
    runs_arm_bottles(&runners);
    let sink = Recorder::new(None);
    let report = install_d3d12_into_crossover(&setup, &runners, &sink);
    assert_eq!(outcomes(&report), [TargetOutcome::Done]);
    assert!(report.runners[0].view.d3d12);
    assert_eq!(report.runners[0].notes, [NO_D3D12_FOR_ARM]);
    assert!(
        sink.lines
            .borrow()
            .contains(&format!("CrossOver: {NO_D3D12_FOR_ARM}"))
    );
}

#[test]
fn no_arm_direct3d_12_note_when_it_does_not_apply() {
    // Direct3D 12 not asked for.
    let setup = d3d12_arm64_release(false);
    let runners = setup.runners();
    runs_arm_bottles(&runners);
    let report = install_into_crossover(&setup, &runners, &Recorder::new(None));
    assert!(report.runners[0].notes.is_empty(), "{report:?}");
    // A CrossOver without Arm bottles.
    let setup = d3d12_arm64_release(false);
    let runners = setup.runners();
    let report = install_d3d12_into_crossover(&setup, &runners, &Recorder::new(None));
    assert!(report.runners[0].notes.is_empty(), "{report:?}");
    // A build whose Arm half has Direct3D 12.
    let setup = d3d12_arm64_release(true);
    let runners = setup.runners();
    runs_arm_bottles(&runners);
    let report = install_d3d12_into_crossover(&setup, &runners, &Recorder::new(None));
    assert!(report.runners[0].notes.is_empty(), "{report:?}");
    // A build with no Arm half says that instead.
    let setup = Setup::new(release_archive(true));
    let runners = setup.runners();
    runs_arm_bottles(&runners);
    let report = install_d3d12_into_crossover(&setup, &runners, &Recorder::new(None));
    assert_eq!(report.runners[0].notes, [NO_ARM_FILES]);
}

/// Names a folder holding DXMT's own CI artifacts of one run, as GitHub
/// serves them: `clang-release-x86_64-windows-cross.zip`,
/// `clang-release-x86-windows-cross.zip` and
/// `clang-release-arm64ec-windows-cross.zip`. They stay out of the
/// repository.
const COMMIT_ZIPS: &str = "CUVEE_DXMT_COMMIT_ZIPS";

#[test]
fn dxmt_s_own_commit_build_goes_into_a_crossover_s_arm_bottles_when_it_is_given() {
    let Some(dir) = std::env::var_os(COMMIT_ZIPS).map(PathBuf::from) else {
        eprintln!("{COMMIT_ZIPS} is not set; DXMT's own commit build is not tried");
        return;
    };
    let read = |artifact: &str| {
        let zip = dir.join(format!("{artifact}.zip"));
        fs::read(&zip).unwrap_or_else(|error| panic!("{}: {error}", zip.display()))
    };
    let mirror = Mirror::serving(
        read(crate::github::testing::ARTIFACT_X86_64),
        read(crate::github::testing::ARTIFACT_X86),
        Some(read(crate::github::testing::ARTIFACT_ARM64)),
    );
    let setup = Setup::new(Vec::new());
    let runners = setup.runners();
    runs_arm_bottles(&runners);
    let sink = Recorder::new(None);
    let report = setup
        .job_engine_on(mirror.server.port, Vec::new())
        .install_dxmt(
            Some(&DxmtBuild::Commit(mirror.build())),
            &crate::identity::testing::legacy_cards(std::slice::from_ref(&runners.crossover)),
            None,
            true,
            &sink,
            &sink.cancel,
        )
        .unwrap();
    let crossover = &report.runners[0];
    assert!(
        matches!(
            crossover.outcome,
            TargetOutcome::Done | TargetOutcome::PartlyDone { .. }
        ),
        "{:?}\n{:#?}",
        crossover.outcome,
        sink.lines.borrow()
    );
    assert!(crossover.view.d3d12);
    assert!(crossover.view.arm64.is_some(), "{:?}", crossover.view);
    // DXMT's CI builds Direct3D 12 for x86_64 only.
    assert_eq!(crossover.notes, [NO_D3D12_FOR_ARM]);
    let dxmt = runners
        .crossover
        .join("Contents/SharedSupport/CrossOver/lib/dxmt");
    for file in [
        "aarch64-windows/d3d11.dll",
        "aarch64-windows/dxgi.dll",
        "aarch64-windows/winemetal.dll",
        "aarch64-unix/winemetal.so",
        "x86_64-windows/d3d12.dll",
    ] {
        assert!(dxmt.join(file).is_file(), "{file}");
    }
    assert!(!dxmt.join("aarch64-windows/d3d11.dll.a").exists());
    eprintln!("{:?}: {:#?}", crossover.outcome, crossover.view.arm64);
}

// Bottles every CrossOver runs, each taking DXMT from the CrossOver named.

/// Two CrossOvers sharing the bottles, both with Cuvee's DXMT: CrossOver,
/// which runs no Arm bottles, so its DXMT has no Arm files, and CrossOver
/// Preview, which runs them and holds the build's Arm files.
fn two_crossovers() -> (Setup, Runners, PathBuf) {
    let setup = arm64_release(&Dll::arm64x().bytes());
    let runners = setup.runners();
    let preview = setup.another_crossover("CrossOver Preview");
    fs::create_dir_all(preview.join("Contents/SharedSupport/CrossOver/lib/wine/aarch64-unix"))
        .unwrap();
    let report = setup
        .install_with(
            &setup.job_engine(Vec::new()),
            &[runners.crossover.clone(), preview.clone()],
            &[],
            &Recorder::new(None),
        )
        .unwrap();
    assert!(
        report
            .runners
            .iter()
            .all(|r| r.outcome == TargetOutcome::Done),
        "{report:?}"
    );
    (setup, runners, preview)
}

impl Setup {
    /// Installs `bottles` alone from the CrossOver at `source`.
    fn bottles_from(&self, bottles: &[PathBuf], source: &Path) -> Result<DxmtJobReport> {
        let sink = Recorder::new(None);
        self.keyless_engine().install_dxmt(
            None,
            &crate::identity::testing::legacy_cards(&[]),
            Some(DxmtBottles { source, bottles }),
            false,
            &sink,
            &sink.cancel,
        )
    }
}

/// The DXMT folder of the CrossOver at `app`.
fn dxmt_of(app: &Path) -> PathBuf {
    app.join("Contents/SharedSupport/CrossOver/lib/dxmt")
}

#[test]
fn a_shared_arm_bottle_takes_dxmt_from_the_crossover_named_in_either_order() {
    let (setup, runners, preview) = two_crossovers();
    let no_arm = format!(
        "This is an Arm bottle, and {}'s DXMT has no Arm files.",
        "CrossOver"
    );
    for order in [
        [&preview, &runners.crossover],
        [&runners.crossover, &preview],
    ] {
        let arm = setup.arm_bottle(&format!("Arm {}", order[0].display().to_string().len()));
        for source in order {
            let before = snapshot(&arm);
            let report = setup
                .bottles_from(std::slice::from_ref(&arm), source)
                .unwrap();
            if source == &preview {
                assert!(
                    matches!(
                        report.bottles[0].outcome,
                        TargetOutcome::Done | TargetOutcome::Unchanged
                    ),
                    "{report:?}"
                );
                for dll in MIRRORED {
                    assert_eq!(
                        fs::read(system32(&arm, dll)).unwrap(),
                        fs::read(dxmt_of(&preview).join("aarch64-windows").join(dll)).unwrap(),
                        "{dll}"
                    );
                }
            } else {
                assert_eq!(
                    report.bottles[0].outcome,
                    TargetOutcome::Refused {
                        reason: no_arm.clone()
                    },
                    "{report:?}"
                );
                assert_eq!(snapshot(&arm), before, "a refused bottle is left as it was");
            }
        }
    }
}

#[test]
fn a_bottle_s_source_without_cuvee_s_dxmt_is_refused_by_name_and_no_other_serves() {
    let setup = Setup::release();
    let runners = setup.runners();
    install_into_crossover(&setup, &runners, &Recorder::new(None));
    // CrossOver Preview keeps the vendor's DXMT; CrossOver holds Cuvee's.
    let preview = setup.another_crossover("CrossOver Preview");
    let games = setup.bottle("Games", DXMT_ENV);
    let before = snapshot(&games);
    let report = setup
        .bottles_from(std::slice::from_ref(&games), &preview)
        .unwrap();
    assert_eq!(
        report.bottles[0].outcome,
        TargetOutcome::Refused {
            reason: "Install DXMT into CrossOver Preview first.".into()
        }
    );
    assert_eq!(snapshot(&games), before);
}

#[test]
fn a_bottle_takes_dxmt_from_the_crossover_named_even_when_another_is_installed_into() {
    let (setup, runners, preview) = two_crossovers();
    let arm = setup.arm_bottle("Arm");
    let sink = Recorder::new(None);
    let report = setup
        .job_engine(Vec::new())
        .install_dxmt(
            Some(&DxmtBuild::Release(release(&setup.archive))),
            &crate::identity::testing::legacy_cards(std::slice::from_ref(&runners.crossover)),
            Some(DxmtBottles {
                source: &preview,
                bottles: std::slice::from_ref(&arm),
            }),
            false,
            &sink,
            &sink.cancel,
        )
        .unwrap();
    assert!(
        matches!(
            report.bottles[0].outcome,
            TargetOutcome::Done | TargetOutcome::Unchanged
        ),
        "{report:?}"
    );
    assert_eq!(
        fs::read(system32(&arm, MIRRORED[0])).unwrap(),
        fs::read(dxmt_of(&preview).join("aarch64-windows").join(MIRRORED[0])).unwrap()
    );
}

#[test]
fn a_bottle_s_source_must_be_a_crossover() {
    let (setup, runners, _) = two_crossovers();
    let games = setup.bottle("Games", DXMT_ENV);
    let before = snapshot(&games);
    // Yaagl runs no bottle, and a folder that is no runner gives none.
    for source in [runners.yaagl.clone(), setup.tmp.path().join("nothing here")] {
        let error = setup
            .bottles_from(std::slice::from_ref(&games), &source)
            .unwrap_err();
        assert!(matches!(error, Error::NotRunner { .. }), "{error:?}");
    }
    assert_eq!(snapshot(&games), before);
}

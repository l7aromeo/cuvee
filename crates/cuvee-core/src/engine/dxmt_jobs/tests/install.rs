//! Whole DXMT jobs on a made-up CrossOver and a made-up Yaagl folder in a
//! temporary folder, with the release served from this Mac.

use super::*;
use crate::NvapiIdentity;
use crate::authenticode::testing::AMD64;
use crate::crossover::ProcessProbe;
use crate::dxmt::DxmtSource;
use crate::dxmt::nvapi::tests::pe::Dll;
use crate::dxmt::payload::tests::builtin_dll;
use crate::gptk::install::testing::signed_dll;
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
}

fn write(path: &Path, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

/// A release archive whose 64-bit half has `d3d12.dll` when `d3d12`, and
/// DXMT's NVAPI.
fn release_archive(d3d12: bool) -> Vec<u8> {
    archive(|root| {
        let top = root.join(TAG);
        write_64(&top, d3d12);
        write_32(&top);
        fs::write(
            top.join("x86_64-windows/nvapi64.dll"),
            Dll::shipped().bytes(),
        )
        .unwrap();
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
        let store = kept(&self.paths.signing(), identity());
        Engine::new(self.paths_here())
            .with_github(GithubClient::local(
                self.server.port,
                Duration::from_secs(2),
            ))
            .with_signer(Box::new(FakeSigner::default()))
            .with_key_store(Box::new(store))
            .with_process_probe(Box::new(Running(running)))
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
            &DxmtBuild::Release(release(&setup.archive)),
            &[runners.crossover.clone(), runners.yaagl.clone()],
            &[],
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
    for result in &report.runners {
        assert_eq!(result.view.source, DxmtSource::Cuvee { build: TAG.into() });
        assert_eq!(result.view.nvapi, NvapiIdentity::Patched);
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
fn a_job_on_bottles_or_on_nothing_is_refused_before_anything_is_asked() {
    let setup = Setup::release();
    let runners = setup.runners();
    let engine = setup.job_engine(Vec::new());
    let build = DxmtBuild::Release(release(&setup.archive));
    let sink = Recorder::new(None);
    let bottle = setup.tmp.path().join("Bottles/Steam");
    let error = engine
        .install_dxmt(
            &build,
            std::slice::from_ref(&runners.crossover),
            std::slice::from_ref(&bottle),
            false,
            &sink,
            &sink.cancel,
        )
        .unwrap_err();
    assert!(
        matches!(error, Error::Dxmt(DxmtError::BottlesNotYet)),
        "{error:?}"
    );
    let error = engine
        .restore_dxmt(std::slice::from_ref(&runners.crossover), &[bottle], &sink)
        .unwrap_err();
    assert!(
        matches!(error, Error::Dxmt(DxmtError::BottlesNotYet)),
        "{error:?}"
    );
    let error = engine
        .install_dxmt(&build, &[], &[], false, &sink, &sink.cancel)
        .unwrap_err();
    assert!(matches!(error, Error::NothingNamed), "{error:?}");
    let error = engine
        .install_dxmt(
            &build,
            &[setup.tmp.path().join("nothing here")],
            &[],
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
                &DxmtBuild::Release(release(&setup.archive)),
                &[runners.crossover.clone(), runners.yaagl.clone()],
                &[],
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
            &DxmtBuild::Release(release(&setup.archive)),
            std::slice::from_ref(&runners.yaagl),
            &[],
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
            &DxmtBuild::Release(release(&setup.archive)),
            &[runners.crossover],
            &[],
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
            &DxmtBuild::Release(release(&setup.archive)),
            std::slice::from_ref(&runners.crossover),
            &[],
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
            &DxmtBuild::Release(release(&setup.archive)),
            &[runners.crossover.clone(), runners.yaagl.clone()],
            &[],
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
            &DxmtBuild::Release(release(&setup.archive)),
            &[runners.crossover.clone(), runners.yaagl.clone()],
            &[],
            false,
            &sink,
            &sink.cancel,
        )
        .unwrap_err();
    assert!(matches!(error, Error::Cancelled), "{error:?}");
    assert_eq!(both(&runners), before);
}

#[test]
fn a_cancel_after_one_runner_reports_it_and_leaves_the_rest() {
    let setup = Setup::release();
    let runners = setup.runners();
    let yaagl_before = snapshot(&runners.yaagl);
    let sink = Recorder::new(Some("Installing DXMT"));
    let report = setup
        .job_engine(Vec::new())
        .install_dxmt(
            &DxmtBuild::Release(release(&setup.archive)),
            &[runners.crossover, runners.yaagl.clone()],
            &[],
            false,
            &sink,
            &sink.cancel,
        )
        .unwrap();
    assert_eq!(
        outcomes(&report),
        [
            TargetOutcome::Done,
            TargetOutcome::Refused {
                reason: CANCELLED_BEFORE.into()
            }
        ]
    );
    assert_eq!(snapshot(&runners.yaagl), yaagl_before);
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
            &DxmtBuild::Release(release(&setup.archive)),
            std::slice::from_ref(&runners.yaagl),
            &[],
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
            &DxmtBuild::Release(release(&setup.archive)),
            &named,
            &[],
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

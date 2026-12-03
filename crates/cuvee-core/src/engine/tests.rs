//! Engine paths no public call reaches with the identities the runners use.

use super::*;
use crate::crossover::testing::crossover_bundle;
use crate::jobs::{NoSink, TargetOutcome};
use crate::patch::testing::FakeSigner;

/// An identity whose card name is too long for winemac.so's site.
const UNWRITABLE: GpuIdentity = GpuIdentity {
    name: "NVIDIA GeForce RTX 5090 with a name far longer than the three immediates winemac.so stores it in can hold",
    ..GpuIdentity::CROSSOVER
};

#[test]
fn a_runner_whose_wine_cannot_take_the_identity_is_refused_with_the_reason() {
    let dir = tempfile::TempDir::new().unwrap();
    let app = dir.path().join("CrossOver.app");
    crossover_bundle(&app, true);
    let engine = Engine::new(Paths::under_home(&dir.path().join("home")))
        .with_signer(Box::new(FakeSigner::default()));
    let install = crossover::inspect(&app).unwrap();
    let reason = install
        .wine_targets(engine.paths(), &UNWRITABLE)
        .err()
        .map(|e| e.to_string())
        .unwrap();
    let result = engine.runner_step(&install, &UNWRITABLE, true, &NoSink);
    assert_eq!(result.outcome, TargetOutcome::Refused { reason });
    assert!(result.wine.files.is_empty());
}

/// Stands in for macOS refusing a write for want of App Management.
fn refused(_: &Path) -> std::io::Result<()> {
    Err(std::io::Error::from_raw_os_error(
        rustix::io::Errno::PERM.raw_os_error(),
    ))
}

/// Every file under `dir` with its bytes, to show a refused job wrote
/// nothing.
fn contents(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files: Vec<(PathBuf, Vec<u8>)> = walkdir(dir)
        .into_iter()
        .map(|path| {
            let bytes = std::fs::read(&path).unwrap();
            (path, bytes)
        })
        .collect();
    files.sort();
    files
}

fn walkdir(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(walkdir(&path));
        } else {
            found.push(path);
        }
    }
    found
}

#[test]
fn a_bundle_refusing_the_write_stops_the_job_before_it_starts() {
    let dir = tempfile::TempDir::new().unwrap();
    let app = dir.path().join("CrossOver.app");
    crossover_bundle(&app, true);
    let before = contents(&app);
    let engine = Engine::new(Paths::under_home(&dir.path().join("home")))
        .with_signer(Box::new(FakeSigner::default()))
        .with_bundle_write(refused);
    for result in [
        engine.apply_identity(&app, &[], Card::DEFAULT, &NoSink),
        engine.restore_identity(&app, &[], &NoSink),
    ] {
        let Err(Error::Blocked { reasons }) = result else {
            panic!("ran without App Management");
        };
        assert_eq!(
            reasons,
            vec![Blocker::NeedsAppManagement { app: app.clone() }]
        );
    }
    assert_eq!(contents(&app), before);
}

#[test]
fn a_bundle_taking_the_write_lets_the_job_run() {
    let dir = tempfile::TempDir::new().unwrap();
    let app = dir.path().join("CrossOver.app");
    crossover_bundle(&app, true);
    let engine = Engine::new(Paths::under_home(&dir.path().join("home")))
        .with_signer(Box::new(FakeSigner::default()));
    let report = engine
        .apply_identity(&app, &[], Card::DEFAULT, &NoSink)
        .unwrap();
    assert!(!matches!(
        report.runner.outcome,
        TargetOutcome::Failed { .. }
    ));
    assert!(
        walkdir(&app)
            .iter()
            .all(|p| !p.ends_with(".cuvee-write-check"))
    );
}

#[test]
fn the_downloads_kept_are_sized_and_cleared() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::under_home(&dir.path().join("home"));
    let engine = Engine::new(paths.clone());
    assert_eq!(engine.kept_downloads_size().unwrap(), 0);
    let entry = crate::downloads::kept_dir(&paths).join("GPTK/Sample_Kit");
    std::fs::create_dir_all(&entry).unwrap();
    std::fs::write(entry.join("GPTK.dmg"), [0; 300]).unwrap();
    assert_eq!(engine.kept_downloads_size().unwrap(), 300);
    assert_eq!(engine.clear_kept_downloads().unwrap(), 300);
    assert_eq!(engine.kept_downloads_size().unwrap(), 0);
}

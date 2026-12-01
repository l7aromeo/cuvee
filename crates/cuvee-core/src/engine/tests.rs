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

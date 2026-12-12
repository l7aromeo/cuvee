use super::*;
use crate::bottle::Backend;
use crate::dxmt::{DxmtSource, NvapiIdentity};
use crate::games_see::{Layer, Verdict};
use crate::runner::Arch;
use crate::testing::sample::tests::{built, names, runner};

#[test]
fn arm_bottles_has_two_crossovers_running_arm_bottles_and_one_with_arm_dxmt() {
    let (_dir, engine) = built("armBottles");
    let runners = engine.runners();
    assert_eq!(names(&runners), [CROSSOVER, CROSSOVER_PREVIEW, YAAGL_OS]);
    for name in [CROSSOVER, CROSSOVER_PREVIEW] {
        assert!(runner(&runners, name).arm_bottles, "{name}");
    }
    let preview = engine
        .dxmt_view(&runner(&runners, CROSSOVER_PREVIEW).path)
        .unwrap();
    assert_eq!(
        preview.source,
        DxmtSource::Cuvee {
            build: DXMT_TAG.into()
        }
    );
    assert_eq!(
        preview.nvapi,
        NvapiIdentity::Patched {
            card: Card::Rtx5090
        }
    );
    let arm = preview.arm64.unwrap();
    assert!(arm.crossover_s_own);
    let crossover = engine.dxmt_view(&runner(&runners, CROSSOVER).path).unwrap();
    assert_eq!(crossover.arm64, None);
}

#[test]
fn arm_bottles_has_an_intel_and_arm_bottles_on_each_backend() {
    let (_dir, engine) = built("armBottles");
    let bottles: Vec<_> = engine
        .bottles()
        .unwrap()
        .into_iter()
        .map(|b| (b.name, b.arch, b.backend))
        .collect();
    assert_eq!(
        bottles,
        [
            (ARM_D3DMETAL.into(), Arch::Arm, Backend::D3DMetal),
            (ARM_DXMT.into(), Arch::Arm, Backend::Dxmt),
            (ARM_DXVK.into(), Arch::Arm, Backend::Other("dxvk".into())),
            (INTEL_DXMT.into(), Arch::Intel, Backend::Dxmt),
        ]
    );
}

/// Intel bottles are told the RTX 5090 by Cuvee's DXMT; Arm bottles the
/// RTX 4090 by CrossOver's own, which Cuvee leaves as it ships.
#[test]
fn arm_bottles_tells_intel_and_arm_bottles_apart() {
    let (_dir, engine) = built("armBottles");
    let runners = engine.runners();
    let preview = &runner(&runners, CROSSOVER_PREVIEW).path;
    let seen = engine.games_see(preview, Card::Rtx5090).unwrap();
    let nvapi: Vec<_> = seen
        .layers
        .iter()
        .filter(|r| r.layer == Layer::Nvapi && r.backend == Some(Backend::Dxmt))
        .map(|r| (r.arch, r.card.as_deref(), r.verdict))
        .collect();
    assert_eq!(
        nvapi,
        [
            (Some(Arch::Intel), Some("RTX 5090"), Verdict::Tells),
            (Some(Arch::Arm), Some("RTX 4090"), Verdict::Other),
        ]
    );
    // What is left to do names whose bottles the reading is for.
    let arm_row = seen
        .layers
        .iter()
        .find(|r| r.layer == Layer::Nvapi && r.arch == Some(Arch::Arm))
        .unwrap();
    let short = arm_row.short_of_card.as_deref().unwrap();
    assert!(short.contains("for Arm bottles"), "{short}");
    let bottle = |name: &str| {
        engine
            .bottles()
            .unwrap()
            .into_iter()
            .find(|b| b.name == name)
            .unwrap()
            .dir
    };
    let arm = engine
        .games_see_bottle(&bottle(ARM_DXMT), preview, Card::Rtx5090)
        .unwrap();
    let row = arm.layers.iter().find(|r| r.layer == Layer::Nvapi).unwrap();
    assert_eq!(row.card.as_deref(), Some("RTX 4090"));
    assert!(row.left_as_is.is_some(), "{row:?}");
    let dxvk = engine
        .games_see_bottle(&bottle(ARM_DXVK), preview, Card::Rtx5090)
        .unwrap();
    for layer in [Layer::Dxgi, Layer::Nvapi] {
        let row = dxvk.layers.iter().find(|r| r.layer == layer).unwrap();
        let why = row.why_unknown.as_deref().unwrap();
        assert!(why.starts_with("This bottle runs games with DXVK"), "{why}");
    }
}

/// CrossOver loads D3DMetal in Arm bottles, with its own Arm GPTK files,
/// as 27.0.0.41428 does; CrossOver Preview does not, as 27.0.0.41303.
#[test]
fn arm_bottles_has_one_crossover_that_loads_d3dmetal_in_arm_bottles() {
    let (_dir, engine) = built("armBottles");
    let runners = engine.runners();
    let crossover = runner(&runners, CROSSOVER);
    assert!(crossover.d3dmetal_in_arm);
    let current = crossover
        .gptk
        .iter()
        .find(|g| g.kind == crate::GptkKind::Current)
        .unwrap();
    assert!(current.serves_arm);
    assert!(current.cross_architecture.is_some());
    assert!(!runner(&runners, CROSSOVER_PREVIEW).d3dmetal_in_arm);
    let arm = engine
        .bottles()
        .unwrap()
        .into_iter()
        .find(|b| b.name == ARM_D3DMETAL)
        .unwrap();
    let dxgi = |app: &Path| {
        let seen = engine
            .games_see_bottle(&arm.dir, app, Card::Rtx5090)
            .unwrap();
        seen.layers
            .into_iter()
            .find(|r| r.layer == Layer::Dxgi)
            .unwrap()
            .why_unknown
    };
    assert_eq!(dxgi(&crossover.path), None);
    assert_eq!(
        dxgi(&runner(&runners, CROSSOVER_PREVIEW).path).as_deref(),
        Some("D3DMetal does not run in Arm bottles.")
    );
}

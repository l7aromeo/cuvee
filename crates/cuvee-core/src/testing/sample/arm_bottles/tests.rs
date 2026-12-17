use super::*;
use crate::bottle::Backend;
use crate::dxmt::{DxmtSource, NvapiIdentity};
use crate::games_see::{Layer, Verdict};
use crate::reach::GraphicsLayer;
use crate::report::Summary;
use crate::runner::Arch;
use crate::testing::sample::tests::{
    built, launcher_env, names, reach, reaching, runner, shader_cache,
};

#[test]
fn arm_bottles_has_one_crossover_running_arm_bottles_with_arm_dxmt_and_one_running_none() {
    let (_dir, engine) = built("armBottles");
    let runners = engine.runners();
    assert_eq!(names(&runners), [CROSSOVER, CROSSOVER_PREVIEW, YAAGL_OS]);
    let crossover = runner(&runners, CROSSOVER);
    assert!(!crossover.arm_bottles);
    assert_eq!(crossover.version.as_deref(), Some(RELEASE_VERSION));
    assert!(runner(&runners, CROSSOVER_PREVIEW).arm_bottles);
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

#[test]
fn arm_bottles_keep_more_shaders_as_the_intel_ones_do() {
    let (_dir, engine) = built("armBottles");
    let runners = engine.runners();
    let preview = shader_cache(runner(&runners, CROSSOVER_PREVIEW));
    assert_eq!(preview.report.summary, Summary::Patched);
    assert_eq!(preview.report.files.len(), 6);
    assert_eq!(preview.size, Some(ShaderCacheSize::Gb10));
    let crossover = shader_cache(runner(&runners, CROSSOVER));
    assert_eq!(crossover.report.summary, Summary::Original);
    assert_eq!(crossover.report.files.len(), 3);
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

/// CrossOver Preview loads D3DMetal in Arm bottles, with its own Arm GPTK
/// files, as 27.0.0.41428 does; CrossOver, as 26.3, runs no Arm bottles.
#[test]
fn arm_bottles_has_a_crossover_preview_that_loads_d3dmetal_in_arm_bottles() {
    let (_dir, engine) = built("armBottles");
    let runners = engine.runners();
    let preview = runner(&runners, CROSSOVER_PREVIEW);
    assert!(preview.d3dmetal_in_arm);
    let current = preview
        .gptk
        .iter()
        .find(|g| g.kind == crate::GptkKind::Current)
        .unwrap();
    assert!(current.serves_arm);
    assert!(current.cross_architecture.is_some());
    assert!(!runner(&runners, CROSSOVER).d3dmetal_in_arm);
    let arm = engine
        .bottles()
        .unwrap()
        .into_iter()
        .find(|b| b.name == ARM_D3DMETAL)
        .unwrap();
    let seen = engine
        .games_see_bottle(&arm.dir, &preview.path, Card::Rtx5090)
        .unwrap();
    let dxgi = seen.layers.iter().find(|r| r.layer == Layer::Dxgi).unwrap();
    assert_eq!(dxgi.why_unknown, None, "{dxgi:?}");
}

#[test]
fn arm_bottles_has_crossover_preview_s_launcher_as_cuvee_0_3_0_left_it() {
    let (_dir, engine) = built("armBottles");
    let runners = engine.runners();
    assert_eq!(
        launcher_env(runner(&runners, CROSSOVER_PREVIEW)),
        Summary::PatchedEarlierIdentity
    );
    assert_eq!(launcher_env(runner(&runners, CROSSOVER)), Summary::Original);
}

#[test]
fn arm_bottles_has_videos_fixed_beside_an_arm64_decoder_left_as_shipped() {
    let (_dir, engine) = built("armBottles");
    let runners = engine.runners();
    let files = |name: &str| {
        let report = runner(&runners, name).video_decoder.clone().unwrap();
        let notes: Vec<_> = report
            .files
            .into_iter()
            .map(|f| (f.label, f.note))
            .collect();
        (report.summary, notes)
    };
    let left = Some("Not supported yet, left as shipped.".into());
    assert_eq!(
        files(CROSSOVER_PREVIEW),
        (
            Summary::Patched,
            vec![
                ("winegstreamer.dll (x86_64)".into(), None),
                ("winegstreamer.dll (i386)".into(), None),
                ("winegstreamer.dll (arm64)".into(), left),
                ("WMV and WMA decoder".into(), None),
                ("bin/wine (WMV and WMA decoder)".into(), None),
            ]
        )
    );
    assert_eq!(
        files(CROSSOVER),
        (
            Summary::Original,
            vec![
                ("winegstreamer.dll (x86_64)".into(), None),
                ("winegstreamer.dll (i386)".into(), None),
                ("WMV and WMA decoder".into(), None),
                ("bin/wine (WMV and WMA decoder)".into(), None),
            ]
        )
    );
}

#[test]
fn arm_bottles_are_reached_only_by_the_crossover_with_arm_wine() {
    let (_dir, engine) = built("armBottles");
    let runners = engine.runners();
    let intel = reaching(true, false, None);
    let both = reaching(true, true, None);
    let crossover = reach(runner(&runners, CROSSOVER));
    for each in [
        crossover.wineloader,
        crossover.launcher_env,
        crossover.cpu_features,
        crossover.shader_cache,
        crossover.video_decoder,
    ] {
        assert_eq!(each, intel);
    }
    let preview = reach(runner(&runners, CROSSOVER_PREVIEW));
    assert_eq!(preview.wineloader, both);
    assert_eq!(preview.launcher_env, both);
    assert_eq!(preview.shader_cache, both);
    assert_eq!(
        preview.ray_tracing,
        reaching(true, true, Some(GraphicsLayer::D3dMetal))
    );
    // Rosetta runs Intel bottles alone. The arm64 decoder is left as
    // shipped, but the WMV and WMA plugin reaches Arm bottles too.
    assert_eq!(preview.cpu_features, intel);
    assert_eq!(preview.video_decoder, both);
}

use super::super::tests::{built, ray_tracing, reach, reaching, runner};
use super::*;
use crate::{FrontCover as Cover, FrontLeftOut as LeftOut, Summary};

#[test]
fn needs_gptk_is_off_for_want_of_a_d3dmetal_and_of_a_newer_one() {
    let (_dir, engine) = built("rayTracingNeedsGptk");
    let runners = engine.runners();
    for (name, why) in [
        (CROSSOVER_PREVIEW, LeftOut::NoD3dMetal),
        (CROSSOVER, LeftOut::TooOld),
    ] {
        let fix = ray_tracing(runner(&runners, name));
        assert_eq!(fix.intel, Cover::LeftOut(why), "{name}");
        assert_eq!(fix.arm, Cover::Absent, "{name}");
        assert!(matches!(fix.report.summary, Summary::Unsupported { .. }));
    }
    let current = &runner(&runners, CROSSOVER).gptk[0];
    assert_eq!(current.d3dmetal_version.as_deref(), Some(D3DMETAL_4B3));
}

#[test]
fn d3dmetal_replaced_is_on_where_it_reaches_no_bottle() {
    let (_dir, engine) = built("rayTracingD3DMetalReplaced");
    let runners = engine.runners();
    let fix = ray_tracing(runner(&runners, CROSSOVER_PREVIEW));
    assert_eq!(fix.report.summary, Summary::Patched);
    assert_eq!(fix.intel, Cover::LeftOut(LeftOut::TooOld));
    assert_eq!(fix.arm, Cover::Absent);
}

#[test]
fn intel_only_has_no_room_for_the_library_in_the_arm_wine() {
    let (_dir, engine) = built("rayTracingIntelOnly");
    let runners = engine.runners();
    let fix = ray_tracing(runner(&runners, CROSSOVER_PREVIEW));
    assert_eq!(fix.report.summary, Summary::Patched);
    assert_eq!(fix.intel, Cover::Covered);
    assert_eq!(fix.arm, Cover::LeftOut(LeftOut::NoRoom));
}

#[test]
fn intel_only_reaches_d3dmetal_games_in_intel_bottles() {
    let (_dir, engine) = built("rayTracingIntelOnly");
    let runners = engine.runners();
    assert_eq!(
        reach(runner(&runners, CROSSOVER_PREVIEW)).ray_tracing,
        reaching(true, false, Some(crate::GraphicsLayer::D3dMetal))
    );
}

#[test]
fn needs_gptk_reaches_no_bottle_and_names_no_layer() {
    let (_dir, engine) = built("rayTracingNeedsGptk");
    let runners = engine.runners();
    for name in [CROSSOVER, CROSSOVER_PREVIEW] {
        assert_eq!(
            reach(runner(&runners, name)).ray_tracing,
            crate::Reach::NOTHING
        );
    }
}

#[test]
fn frame_generation_earlier_reads_as_an_earlier_version_s_and_turns_on_to_update() {
    let (_dir, engine) = built("frameGenerationEarlier");
    let engine = engine.with_macos_major(Some(crate::engine::METALFX_MACOS));
    let summaries = || {
        let runners = engine.runners();
        let preview = runner(&runners, CROSSOVER_PREVIEW);
        let line = preview.frame_generation.clone().unwrap();
        (
            line.front.report.summary,
            ray_tracing(preview).report.summary.clone(),
        )
    };
    let earlier = Summary::PatchedEarlierIdentity;
    assert_eq!(summaries(), (earlier.clone(), earlier));
    let own: Vec<_> = engine
        .bottles()
        .unwrap()
        .into_iter()
        .map(|b| (b.name, b.own_frame_generation))
        .collect();
    assert_eq!(own, [("Epic".into(), Some(false)), ("Steam".into(), None)]);
    let path = runner(&engine.runners(), CROSSOVER_PREVIEW).path.clone();
    let record = Record::default();
    engine.set_frame_generation(&path, true, &record).unwrap();
    record.done("updating the library that makes the frames");
    assert_eq!(summaries(), (Summary::Patched, Summary::Patched));
    // The library of this disk asks for no released Cuvee.
    assert!(engine.d3dmetal_library_works());
}

#[test]
fn no_release_has_both_on_with_a_library_that_does_nothing() {
    let (_dir, engine) = built("frameGenerationNoRelease");
    let engine = engine.with_macos_major(Some(crate::engine::METALFX_MACOS));
    let runners = engine.runners();
    let preview = runner(&runners, CROSSOVER_PREVIEW);
    let frames = preview.frame_generation.clone().unwrap();
    assert_eq!(frames.front.report.summary, Summary::Patched);
    assert_eq!(ray_tracing(preview).report.summary, Summary::Patched);
    assert!(!engine.d3dmetal_library_works());
}

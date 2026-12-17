use super::super::tests::{built, ray_tracing, runner};
use super::*;
use crate::{RayTracingCover as Cover, RayTracingLeftOut as LeftOut, Summary};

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

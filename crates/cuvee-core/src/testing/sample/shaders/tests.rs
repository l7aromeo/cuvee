use super::super::tests::{built, reach, reaching, runner, shader_cache};
use super::*;
use crate::{ShaderCacheCover as Cover, ShaderCacheLeftOut as LeftOut, Summary};

#[test]
fn limit_gone_is_on_in_the_preview_and_cannot_be_offered_in_crossover() {
    let (_dir, engine) = built("shaderLimitGone");
    let runners = engine.runners();
    let preview = shader_cache(runner(&runners, CROSSOVER_PREVIEW));
    assert_eq!(preview.report.summary, Summary::Patched);
    assert_eq!(preview.size, Some(ShaderCacheSize::Gb10));
    let gone = Cover::LeftOut(LeftOut::LimitNotFound {
        reason: LIMIT_GONE.into(),
    });
    assert_eq!((&preview.intel, &preview.arm), (&gone, &gone));
    let crossover = shader_cache(runner(&runners, CROSSOVER));
    assert_eq!(
        crossover.report.summary,
        Summary::Unsupported {
            reason: LIMIT_GONE.into()
        }
    );
    assert_eq!((&crossover.intel, &crossover.arm), (&gone, &Cover::Absent));
}

#[test]
fn intel_only_has_no_room_for_the_library_in_the_arm_wine() {
    let (_dir, engine) = built("shaderIntelOnly");
    let runners = engine.runners();
    let preview = shader_cache(runner(&runners, CROSSOVER_PREVIEW));
    assert_eq!(preview.report.summary, Summary::Patched);
    assert_eq!(preview.size, Some(ShaderCacheSize::Gb10));
    assert_eq!(preview.intel, Cover::Covered);
    assert_eq!(preview.arm, Cover::LeftOut(LeftOut::NoRoom));
    let crossover = shader_cache(runner(&runners, CROSSOVER));
    assert_eq!(crossover.report.summary, Summary::Original);
    assert_eq!(crossover.size, None);
    assert_eq!(
        (&crossover.intel, &crossover.arm),
        (&Cover::Covered, &Cover::Absent)
    );
}

#[test]
fn not_in_arm_is_on_for_intel_bottles_alone() {
    let (_dir, engine) = built("shaderNotInArm");
    let runners = engine.runners();
    let preview = shader_cache(runner(&runners, CROSSOVER_PREVIEW));
    assert_eq!(preview.report.summary, Summary::Patched);
    assert_eq!(preview.size, Some(ShaderCacheSize::Gb10));
    assert_eq!(preview.intel, Cover::Covered);
    assert_eq!(
        preview.arm,
        Cover::LeftOut(LeftOut::LimitNotFound {
            reason: LIMIT_GONE.into()
        })
    );
    let crossover = shader_cache(runner(&runners, CROSSOVER));
    assert_eq!(crossover.report.summary, Summary::Original);
}

#[test]
fn no_rosetta_is_on_for_arm_bottles_alone_and_cannot_be_offered_in_crossover() {
    let (_dir, engine) = built("shaderNoRosetta");
    let runners = engine.runners();
    let not_checked = Cover::LeftOut(LeftOut::NotChecked {
        reason: NO_INTEL_CODE.into(),
    });
    let preview = shader_cache(runner(&runners, CROSSOVER_PREVIEW));
    assert_eq!(preview.report.summary, Summary::Patched);
    assert_eq!(preview.size, Some(ShaderCacheSize::Gb10));
    assert_eq!(
        (&preview.intel, &preview.arm),
        (&not_checked, &Cover::Covered)
    );
    let crossover = shader_cache(runner(&runners, CROSSOVER));
    assert_eq!(
        crossover.report.summary,
        Summary::Unsupported {
            reason: NO_INTEL_CODE.into()
        }
    );
    assert_eq!(crossover.intel, not_checked);
}

#[test]
fn low_space_has_less_free_than_the_first_size_and_a_size_cuvee_never_writes() {
    let (_dir, engine) = built("shaderLowSpace");
    let runners = engine.runners();
    let preview = shader_cache(runner(&runners, CROSSOVER_PREVIEW));
    assert_eq!(preview.report.summary, Summary::Original);
    assert_eq!(preview.free_bytes, Some(LITTLE_SPACE));
    let crossover = shader_cache(runner(&runners, CROSSOVER));
    assert_eq!(crossover.report.summary, Summary::PartlyPatched);
    assert_eq!(crossover.size, None);
}

#[test]
fn no_rosetta_reaches_the_arm_bottles_alone() {
    let (_dir, engine) = built("shaderNoRosetta");
    let runners = engine.runners();
    assert_eq!(
        reach(runner(&runners, CROSSOVER_PREVIEW)).shader_cache,
        reaching(false, true, None)
    );
    assert_eq!(
        reach(runner(&runners, CROSSOVER)).shader_cache,
        crate::Reach::NOTHING
    );
}

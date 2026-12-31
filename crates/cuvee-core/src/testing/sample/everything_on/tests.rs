use super::*;
use crate::bottle::BottleIdentity;
use crate::gptk::GptkSource;
use crate::gptk::mirror::{Copier, MIRRORED};
use crate::report::Summary;
use crate::runner::Runner;
use crate::testing::sample::put_back::GPTK_RELEASE;
use crate::testing::sample::tests::{
    bottles, built, cpu_features, cuvee_build, dxmt, launcher_env, names, ray_tracing, runner,
    shader_cache, video_decoder, wineloader,
};

/// What the engine read of a CrossOver's switches, in the page's order.
fn switches(runner: &Runner) -> [Summary; 7] {
    [
        wineloader(runner),
        launcher_env(runner),
        cpu_features(runner),
        video_decoder(runner),
        shader_cache(runner).report.summary.clone(),
        ray_tracing(runner).report.summary.clone(),
        runner
            .frame_generation
            .as_ref()
            .expect("a CrossOver has the frame generation switch")
            .front
            .report
            .summary
            .clone(),
    ]
}

#[test]
fn everything_is_on_and_only_the_preview_s_libraries_are_an_earlier_version_s() {
    use Summary::{Patched, PatchedEarlierIdentity as Earlier};
    let (_dir, engine) = built("everythingOn");
    let runners = engine.runners();
    assert_eq!(names(&runners), [CROSSOVER, CROSSOVER_PREVIEW, YAAGL_OS]);
    for one in &runners {
        assert_eq!(one.wine.summary, Patched, "{}", one.name);
        assert_eq!(one.card, Some(CARD), "{}", one.name);
        assert_eq!(dxmt(&engine, one).0, cuvee_build(), "{}", one.name);
    }
    let crossover = runner(&runners, CROSSOVER);
    assert_eq!(
        crossover.gptk[0].source,
        GptkSource::Cuvee {
            release: GPTK_RELEASE.into()
        }
    );
    let too_old = || Summary::Unsupported {
        reason: "this CrossOver's D3DMetal is too old".into(),
    };
    assert_eq!(
        switches(crossover),
        [
            Patched,
            Patched,
            Patched,
            Patched,
            Patched,
            too_old(),
            too_old()
        ]
    );
    assert_eq!(
        switches(runner(&runners, CROSSOVER_PREVIEW)),
        [
            Patched, Patched, Earlier, Patched, Earlier, Earlier, Earlier
        ]
    );
}

#[test]
fn both_bottles_hold_the_identity_and_crossover_s_copies() {
    let (_dir, engine) = built("everythingOn");
    let set = |name: &str| (name.into(), BottleIdentity::Set, Some(CARD));
    assert_eq!(bottles(&engine), [set("D3DMetal"), set("DXMT")]);
    let copies: Vec<_> = engine
        .bottles()
        .unwrap()
        .into_iter()
        .map(|b| {
            b.mirrored_dlls
                .into_iter()
                .map(|dll| (dll.file.label, dll.copier))
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(
        copies,
        [Copier::Gptk, Copier::Dxmt].map(|by| MIRRORED.map(|dll| (dll.into(), Some(by))).to_vec())
    );
}

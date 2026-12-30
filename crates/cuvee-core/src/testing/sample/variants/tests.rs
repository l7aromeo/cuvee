use super::*;
use crate::bottle::BottleIdentity;
use crate::dxmt::{DxmtSource, NvapiIdentity};
use crate::github::GithubError;
use crate::gptk::GptkSource;
use crate::report::Summary;
use crate::testing::sample::tests::{
    bottles, built, cpu_features, cuvee_build, dxmt, launcher_env, names, runner, shader_cache,
    video_decoder, wineloader,
};

/// The main build's source, as the engine names one by its short commit.
fn main_build_installed() -> DxmtSource {
    DxmtSource::Cuvee {
        build: DXMT_MAIN_BUILDS[0].0[..7].into(),
    }
}

#[test]
fn no_bottles_is_typical_without_a_bottle() {
    let (_dir, engine) = built("noBottles");
    assert_eq!(
        names(&engine.runners()),
        [CROSSOVER_PREVIEW, YAAGL_OS, YAAGL_ZZZ]
    );
    assert_eq!(bottles(&engine), []);
}

#[test]
fn no_dxmt_bottle_is_typical_with_its_d3dmetal_bottle_alone() {
    let (_dir, engine) = built("noDXMTBottle");
    assert_eq!(
        names(&engine.runners()),
        [CROSSOVER_PREVIEW, YAAGL_OS, YAAGL_ZZZ]
    );
    assert_eq!(
        bottles(&engine),
        [("D3DMetal".into(), BottleIdentity::Set, Some(Card::Rtx5090))]
    );
}

#[test]
fn offline_is_typical_with_github_answering_nothing() {
    let (_dir, engine) = built("offline");
    assert_eq!(
        names(&engine.runners()),
        [CROSSOVER_PREVIEW, YAAGL_OS, YAAGL_ZZZ]
    );
    let error = engine.list_dxmt_builds().unwrap_err();
    assert!(matches!(error, GithubError::Network { .. }), "{error}");
}

#[test]
fn dxmt_d3d12_has_two_crossovers_and_only_the_preview_s_dxmt_with_direct3d_12() {
    let (_dir, engine) = built("dxmtD3D12");
    let runners = engine.runners();
    assert_eq!(
        names(&runners),
        [CROSSOVER, CROSSOVER_PREVIEW, YAAGL_OS, YAAGL_ZZZ]
    );
    let crossover = runner(&runners, CROSSOVER);
    assert_eq!(crossover.wine.summary, Summary::Patched);
    assert_eq!(crossover.card, Some(Card::Rtx5090));
    let view = engine.dxmt_view(&crossover.path).unwrap();
    assert_eq!(
        (view.source, view.nvapi, view.d3d12),
        (
            cuvee_build(),
            NvapiIdentity::Patched {
                card: Card::Rtx5090
            },
            false
        )
    );
    let preview = engine
        .dxmt_view(&runner(&runners, CROSSOVER_PREVIEW).path)
        .unwrap();
    assert_eq!(
        (preview.source, preview.d3d12),
        (main_build_installed(), true)
    );
}

#[test]
fn dxmt_from_main_is_typical_with_a_main_build_in_the_preview_without_direct3d_12() {
    let (_dir, engine) = built("dxmtFromMain");
    let runners = engine.runners();
    assert_eq!(names(&runners), [CROSSOVER_PREVIEW, YAAGL_OS, YAAGL_ZZZ]);
    let preview = engine
        .dxmt_view(&runner(&runners, CROSSOVER_PREVIEW).path)
        .unwrap();
    assert_eq!(
        (preview.source, preview.d3d12),
        (main_build_installed(), false)
    );
    let kept = engine.list_dxmt_builds().unwrap().commits.remove(0);
    assert!(engine.is_dxmt_kept(&crate::github::DxmtBuild::Commit(kept)));
}

#[test]
fn dxmt_same_code_is_dxmt_from_main_with_that_build_released_since() {
    let (_dir, engine) = built("dxmtSameCode");
    let runners = engine.runners();
    assert_eq!(names(&runners), [CROSSOVER_PREVIEW, YAAGL_OS, YAAGL_ZZZ]);
    let preview = engine
        .dxmt_view(&runner(&runners, CROSSOVER_PREVIEW).path)
        .unwrap();
    assert_eq!(preview.source, main_build_installed());
    let builds = engine.list_dxmt_builds().unwrap();
    let (released, main) = (&builds.releases[0], &builds.commits[0]);
    assert_eq!(released.tag, "v0.81");
    assert_eq!(released.commit.as_ref(), Some(&main.sha));
    assert_eq!(released.built, main.date);
    assert!(released.published > main.date, "{}", released.published);
}

#[test]
fn two_crossovers_has_one_with_cuvee_s_gptk_and_one_with_cuvee_s_identity() {
    let (_dir, engine) = built("twoCrossOvers");
    let runners = engine.runners();
    assert_eq!(
        names(&runners),
        [CROSSOVER, CROSSOVER_PREVIEW, YAAGL_OS, YAAGL_ZZZ]
    );
    let crossover = runner(&runners, CROSSOVER);
    assert_eq!(crossover.wine.summary, Summary::Original);
    let current: Vec<_> = crossover
        .gptk
        .iter()
        .map(|view| view.source.clone())
        .collect();
    assert!(
        current.contains(&GptkSource::Cuvee {
            release: super::super::put_back::GPTK_RELEASE.into()
        }),
        "{current:?}"
    );
    assert_eq!(dxmt(&engine, crossover).0, DxmtSource::Vendor);
    assert_eq!(wineloader(crossover), Summary::Original);
    let preview = runner(&runners, CROSSOVER_PREVIEW);
    assert_eq!(preview.wine.summary, Summary::Patched);
    assert_eq!(preview.card, Some(Card::Rtx5090));
    assert_eq!(preview.earlier_card, None);
    assert_eq!(wineloader(preview), Summary::Patched);
    assert_eq!(launcher_env(preview), Summary::Patched);
    assert_eq!(launcher_env(crossover), Summary::Original);
    assert_eq!(cpu_features(preview), Summary::Patched);
    assert_eq!(cpu_features(crossover), Summary::Original);
    assert_eq!(video_decoder(preview), Summary::Patched);
    assert_eq!(video_decoder(crossover), Summary::Original);
    let frame_generation = |runner: &crate::Runner| {
        let view = runner.frame_generation.as_ref().unwrap();
        view.front.report.summary.clone()
    };
    assert_eq!(frame_generation(preview), Summary::Patched);
    // CrossOver's own D3DMetal is an older one than either switch in front of
    // it needs.
    let too_old = "this CrossOver's D3DMetal is too old";
    assert_eq!(
        frame_generation(crossover),
        Summary::Unsupported {
            reason: too_old.into()
        }
    );
    for (runner, size) in [
        (crossover, ShaderCacheSize::Gb5),
        (preview, ShaderCacheSize::Gb20),
    ] {
        let shaders = shader_cache(runner);
        assert_eq!(shaders.report.summary, Summary::Patched);
        assert_eq!(shaders.size, Some(size));
    }
}

#[test]
fn cpu_not_signed_has_crossover_preview_s_cpu_features_unsigned_and_idle() {
    let (_dir, engine) = built("cpuNotSigned");
    let runners = engine.runners();
    assert_eq!(names(&runners), [CROSSOVER_PREVIEW, YAAGL_OS, YAAGL_ZZZ]);
    let preview = runner(&runners, CROSSOVER_PREVIEW);
    assert_eq!(cpu_features(preview), Summary::PatchedUnsigned);
    assert_eq!(wineloader(preview), Summary::Original);
    assert_eq!(launcher_env(preview), Summary::Original);
    let path = preview.path.clone();
    // Nothing of it runs, so nothing holds its switches.
    assert_eq!(
        engine
            .running(std::slice::from_ref(&path))
            .into_iter()
            .map(|r| (r.path, r.blockers))
            .collect::<Vec<_>>(),
        [(path.clone(), Some(vec![]))]
    );
    // Turning the switch on signs the file again.
    let record = Record::default();
    engine.set_cpu_features(&path, true, &record).unwrap();
    record.done("signing the CPU features again");
    let runners = engine.runners();
    assert_eq!(
        cpu_features(runner(&runners, CROSSOVER_PREVIEW)),
        Summary::Patched
    );
}

#[test]
fn video_earlier_has_crossover_preview_s_videos_fixed_by_an_earlier_version() {
    let (_dir, engine) = built("videoEarlier");
    let runners = engine.runners();
    let preview = runner(&runners, CROSSOVER_PREVIEW);
    assert_eq!(video_decoder(preview), Summary::PatchedEarlierIdentity);
    let path = preview.path.clone();
    let record = Record::default();
    engine.set_video_decoder(&path, true, &record).unwrap();
    record.done("adding the WMV and WMA decoder");
    let runners = engine.runners();
    assert_eq!(
        video_decoder(runner(&runners, CROSSOVER_PREVIEW)),
        Summary::Patched
    );
}

#[test]
fn video_not_signed_has_crossover_preview_s_decoder_unsigned_and_idle() {
    let (_dir, engine) = built("videoNotSigned");
    let runners = engine.runners();
    assert_eq!(names(&runners), [CROSSOVER_PREVIEW, YAAGL_OS, YAAGL_ZZZ]);
    let preview = runner(&runners, CROSSOVER_PREVIEW);
    assert_eq!(video_decoder(preview), Summary::PatchedUnsigned);
    assert_eq!(cpu_features(preview), Summary::Original);
    assert_eq!(wineloader(preview), Summary::Original);
    assert_eq!(launcher_env(preview), Summary::Original);
    let path = preview.path.clone();
    // Nothing of it runs, so nothing holds its switches.
    assert_eq!(
        engine
            .running(std::slice::from_ref(&path))
            .into_iter()
            .map(|r| (r.path, r.blockers))
            .collect::<Vec<_>>(),
        [(path.clone(), Some(vec![]))]
    );
    // Turning the switch on takes the signature that no longer fits off.
    let record = Record::default();
    engine.set_video_decoder(&path, true, &record).unwrap();
    record.done("finishing the video decoder");
    let runners = engine.runners();
    assert_eq!(
        video_decoder(runner(&runners, CROSSOVER_PREVIEW)),
        Summary::Patched
    );
}

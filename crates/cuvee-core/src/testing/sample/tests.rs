//! Each sample disk, read by the engine sample mode runs, and what that
//! engine may do on one. Each test builds one disk, as building confines
//! its process to it; nextest runs every test in a process of its own.

use super::*;
use crate::bottle::BottleIdentity;
use crate::crossover::QuitOutcome;
use crate::dxmt::{DxmtSource, NvapiIdentity};
use crate::error::{Blocker, Error};
use crate::github::testing::{ARTIFACT_X86, commit_archive_at};
use crate::gptk::GptkSource;
use crate::macho::same_build;
use crate::patch::Inspection;
use crate::report::Summary;
use crate::runner::Runner;
use crate::shader_cache::ShaderCacheView;
use crate::testing::{sample_tempdir, tempdir};

/// The disk of `scenario`, built in a fresh folder among the sample disks,
/// and the engine sample mode runs over it.
pub(super) fn built(scenario: &str) -> (tempfile::TempDir, Engine) {
    let dir = sample_tempdir();
    build(scenario, dir.path()).unwrap();
    let engine = Engine::sample(dir.path()).unwrap();
    (dir, engine)
}

pub(super) fn runner<'a>(runners: &'a [Runner], name: &str) -> &'a Runner {
    runners
        .iter()
        .find(|r| r.name == name)
        .unwrap_or_else(|| panic!("no runner {name}"))
}

/// What the engine read of a CrossOver's launcher for the launcher
/// variables.
pub(super) fn launcher_env(runner: &Runner) -> Summary {
    runner
        .launcher_env
        .as_ref()
        .unwrap_or_else(|| panic!("{} has no launcher", runner.name))
        .summary
        .clone()
}

/// What the engine read of a CrossOver's files for the CPU switch.
pub(super) fn cpu_features(runner: &Runner) -> Summary {
    runner
        .cpu_features
        .as_ref()
        .unwrap_or_else(|| panic!("{} has no CPU switch", runner.name))
        .summary
        .clone()
}

/// What the engine read of a CrossOver's files for the switch that fixes
/// ray tracing crashes.
pub(super) fn ray_tracing(runner: &Runner) -> &crate::RayTracingView {
    runner
        .ray_tracing
        .as_ref()
        .expect("a CrossOver has the ray tracing switch")
}

/// What the engine read of a CrossOver's files for the switch that keeps
/// more compiled shaders.
pub(super) fn shader_cache(runner: &Runner) -> &ShaderCacheView {
    runner
        .shader_cache
        .as_ref()
        .unwrap_or_else(|| panic!("{} has no shader switch", runner.name))
}

/// What the engine read of a CrossOver's files for the switch that fixes
/// in-game videos.
pub(super) fn video_decoder(runner: &Runner) -> Summary {
    runner
        .video_decoder
        .as_ref()
        .unwrap_or_else(|| panic!("{} has no video decoder", runner.name))
        .summary
        .clone()
}

/// What the engine read of a CrossOver's WINELOADER files.
pub(super) fn wineloader(runner: &Runner) -> Summary {
    runner
        .wineloader
        .as_ref()
        .unwrap_or_else(|| panic!("{} has no WINELOADER files", runner.name))
        .summary
        .clone()
}

/// What each switch of the CrossOver `runner` reaches.
pub(super) fn reach(runner: &Runner) -> crate::Reaches {
    runner
        .reach
        .expect("a CrossOver says what its switches reach")
}

/// A reach of `intel` and `arm` bottles, with `layer`.
pub(super) fn reaching(
    intel: bool,
    arm: bool,
    layer: Option<crate::GraphicsLayer>,
) -> crate::Reach {
    crate::Reach { intel, arm, layer }
}

pub(super) fn names(runners: &[Runner]) -> Vec<&str> {
    runners.iter().map(|r| r.name.as_str()).collect()
}

pub(super) fn bottles(engine: &Engine) -> Vec<(String, BottleIdentity, Option<Card>)> {
    engine
        .bottles()
        .unwrap()
        .into_iter()
        .map(|b| (b.name, b.identity, b.card))
        .collect()
}

pub(super) fn dxmt(engine: &Engine, runner: &Runner) -> (DxmtSource, NvapiIdentity) {
    let view = engine.dxmt_view(&runner.path).unwrap();
    (view.source, view.nvapi)
}

/// The tags of the releases and the commits of the main builds GitHub
/// lists on the disk, as the engine reads them.
pub(super) fn listed(engine: &Engine) -> (Vec<String>, Vec<String>) {
    let builds = engine.list_dxmt_builds().unwrap();
    assert_eq!(builds.withheld, Vec::new());
    (
        builds.releases.into_iter().map(|r| r.tag).collect(),
        builds.commits.into_iter().map(|c| c.sha).collect(),
    )
}

/// What GitHub lists on a disk that leaves nothing out.
pub(super) fn listed_everywhere() -> (Vec<String>, Vec<String>) {
    (
        DXMT_RELEASES.iter().map(|r| r.0.to_owned()).collect(),
        DXMT_MAIN_BUILDS.iter().map(|b| b.0.to_owned()).collect(),
    )
}

/// The release of `tag` GitHub lists on the disk.
fn listed_release(engine: &Engine, tag: &str) -> DxmtBuild {
    let builds = engine.list_dxmt_builds().unwrap();
    let release = builds.releases.into_iter().find(|r| r.tag == tag).unwrap();
    DxmtBuild::Release(release)
}

pub(super) fn cuvee_build() -> DxmtSource {
    DxmtSource::Cuvee {
        build: DXMT_TAG.into(),
    }
}

#[test]
fn typical_has_the_earlier_scripts_preview_one_yaagl_patched_and_set_bottles() {
    let (_dir, engine) = built("typical");
    let runners = engine.runners();
    assert_eq!(names(&runners), [CROSSOVER_PREVIEW, YAAGL_OS, YAAGL_ZZZ]);
    let preview = runner(&runners, CROSSOVER_PREVIEW);
    assert_eq!(preview.wine.summary, Summary::PatchedEarlierIdentity);
    assert_eq!(preview.earlier_card, Some(Card::Rtx5090));
    assert_eq!(preview.version.as_deref(), Some(PREVIEW_4B4_VERSION));
    let fix = ray_tracing(preview);
    assert_eq!(fix.report.summary, Summary::Original);
    assert_eq!(fix.intel, crate::RayTracingCover::Covered);
    assert_eq!(preview.wine_version.as_deref(), Some(PREVIEW_WINE));
    assert_eq!(
        dxmt(&engine, preview),
        (
            cuvee_build(),
            NvapiIdentity::Patched {
                card: Card::Rtx5090
            }
        )
    );
    let patched = runner(&runners, YAAGL_OS);
    assert_eq!(patched.wine.summary, Summary::Patched);
    assert_eq!(patched.card, Some(Card::Rtx4090));
    assert_eq!(patched.render_backend, Some(crate::Backend::Dxmt));
    assert_eq!(runner(&runners, YAAGL_ZZZ).wine.summary, Summary::Original);
    assert_eq!(
        bottles(&engine),
        [
            ("D3DMetal".into(), BottleIdentity::Set, Some(Card::Rtx5090)),
            ("DXMT".into(), BottleIdentity::Set, Some(Card::Rtx5090)),
        ]
    );
    assert_eq!(listed(&engine), listed_everywhere());
    assert!(engine.is_dxmt_kept(&listed_release(&engine, DXMT_TAG)));
    let leftovers: Vec<u32> = engine
        .leftover_wine_processes()
        .iter()
        .map(|p| p.pid)
        .collect();
    assert_eq!(leftovers, LEFTOVER_DRIVERS);
}

/// Checks that the disk of `scenario` has a Yaagl edition to add by
/// hand, which the listing never returns.
fn has_a_yaagl_edition_to_add_by_hand(scenario: &str) {
    let (dir, engine) = built(scenario);
    let edition = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("home")
        .join(HAND_PICKED_EDITION);
    let picked = engine.inspect_runner(&edition).unwrap();
    assert_eq!(picked.kind, RunnerKind::Yaagl);
    assert_eq!(picked.wine.summary, Summary::Original);
    assert!(engine.runners().iter().all(|r| r.path != edition));
}

#[test]
fn typical_has_a_yaagl_edition_to_add_by_hand() {
    has_a_yaagl_edition_to_add_by_hand("typical");
}

#[test]
fn even_an_empty_disk_has_a_yaagl_edition_to_add_by_hand() {
    has_a_yaagl_edition_to_add_by_hand("empty");
}

#[test]
fn a_runner_opened_on_the_disk_reads_as_running_until_it_quits() {
    let (_dir, engine) = built("typical");
    let preview = runner(&engine.runners(), CROSSOVER_PREVIEW).path.clone();
    engine.set_sample_running(&preview, true).unwrap();
    let read = engine.running(std::slice::from_ref(&preview));
    assert!(
        matches!(read[0].blockers.as_deref(), Some([Blocker::Running { .. }])),
        "{read:?}"
    );
    engine.set_sample_running(&preview, false).unwrap();
    assert_eq!(
        engine.running(std::slice::from_ref(&preview))[0].blockers,
        Some(Vec::new())
    );
}

#[test]
fn fresh_has_two_crossovers_as_shipped_one_never_opened() {
    let (_dir, engine) = built("fresh");
    let runners = engine.runners();
    assert_eq!(names(&runners), [CROSSOVER, CROSSOVER_PREVIEW]);
    for crossover in &runners {
        assert_eq!(
            crossover.wine.summary,
            Summary::Original,
            "{}",
            crossover.name
        );
        for gptk in &crossover.gptk {
            assert_eq!(gptk.identity.summary, Summary::Original);
            assert_eq!(gptk.source, GptkSource::CodeWeavers);
        }
        let versions: Vec<Option<&str>> = crossover
            .gptk
            .iter()
            .map(|g| g.d3dmetal_version.as_deref())
            .collect();
        assert_eq!(versions, [Some(D3DMETAL_4B3), Some(D3DMETAL_3)]);
        assert_eq!(dxmt(&engine, crossover).0, DxmtSource::Vendor);
        assert_eq!(
            wineloader(crossover),
            Summary::Original,
            "{}",
            crossover.name
        );
        assert_eq!(
            launcher_env(crossover),
            Summary::Original,
            "{}",
            crossover.name
        );
        assert_eq!(
            cpu_features(crossover),
            Summary::Original,
            "{}",
            crossover.name
        );
        assert_eq!(
            video_decoder(crossover),
            Summary::Original,
            "{}",
            crossover.name
        );
    }
    let crossover = runner(&runners, CROSSOVER);
    assert!(
        matches!(
            crossover.blockers.as_slice(),
            [Blocker::AwaitingFirstLaunch { .. }]
        ),
        "{:?}",
        crossover.blockers
    );
    assert!(runner(&runners, CROSSOVER_PREVIEW).blockers.is_empty());
    assert_eq!(
        bottles(&engine),
        [("Steam".into(), BottleIdentity::NotSet, None)]
    );
}

#[test]
fn all_states_has_every_state_side_by_side() {
    let (dir, engine) = built("allStates");
    let runners = engine.runners();
    assert_eq!(names(&runners), [CROSSOVER, CROSSOVER_PREVIEW, YAAGL_OS]);
    assert_eq!(
        runner(&runners, CROSSOVER).wine.summary,
        Summary::PatchedEarlierIdentity
    );
    let preview = runner(&runners, CROSSOVER_PREVIEW);
    assert_eq!(preview.wine.summary, Summary::PartlyPatched);
    assert_eq!(preview.gptk[0].identity.summary, Summary::PartlyPatched);
    assert_eq!(dxmt(&engine, preview).0, cuvee_build());
    assert_eq!(
        wineloader(runner(&runners, CROSSOVER)),
        Summary::PatchedUnsigned
    );
    assert_eq!(wineloader(preview), Summary::PartlyPatched);
    assert_eq!(
        cpu_features(runner(&runners, CROSSOVER)),
        Summary::PatchedUnsigned
    );
    assert_eq!(cpu_features(preview), Summary::PatchedEarlierIdentity);
    assert_eq!(
        video_decoder(runner(&runners, CROSSOVER)),
        Summary::PatchedUnsigned
    );
    for shared in [runner(&runners, CROSSOVER), preview] {
        assert_eq!(shader_cache(shared).report.summary, Summary::Original);
    }
    assert_eq!(video_decoder(preview), Summary::PartlyPatched);
    assert!(
        matches!(&launcher_env(preview), Summary::Unsupported { reason } if reason.contains("was not found")),
        "{:?}",
        launcher_env(preview)
    );
    let yaagl = runner(&runners, YAAGL_OS);
    assert_eq!(yaagl.wineloader, None);
    assert_eq!(yaagl.cpu_features, None);
    assert_eq!(yaagl.shader_cache, None);
    assert_eq!(yaagl.ray_tracing, None);
    assert_eq!(yaagl.video_decoder, None);
    assert_eq!(yaagl.launcher_env, None);
    assert_eq!(yaagl.render_backend, Some(crate::Backend::D3DMetal));
    assert!(!yaagl.dxmt_present);
    let found = bottles(&engine);
    let identity = |name: &str| {
        found
            .iter()
            .find(|(n, ..)| n == name)
            .map(|(_, identity, _)| identity.clone())
            .unwrap()
    };
    assert!(matches!(
        identity("Broken"),
        BottleIdentity::NotApplicable { .. }
    ));
    assert!(matches!(
        identity("D3DMetal"),
        BottleIdentity::OwnValues { .. }
    ));
    assert!(matches!(identity("Locked"), BottleIdentity::Partial { .. }));
    assert_eq!(identity("DXMT"), BottleIdentity::NotSet);
    assert!(matches!(
        identity("Old Games"),
        BottleIdentity::NotApplicable { .. }
    ));
    let running = &runner(&runners, CROSSOVER).blockers;
    assert!(
        running.iter().any(|b| matches!(b, Blocker::Running { .. })),
        "{running:?}"
    );
    let read = engine.running(&[runner(&runners, CROSSOVER).path.clone()]);
    let handlers: Vec<(u32, &str)> = read[0]
        .handlers
        .iter()
        .map(|h| (h.pid, h.game.as_str()))
        .collect();
    assert_eq!(handlers, [(ALL_STATES_HANDLER, crash_handlers::GAMES[0])]);
    assert!(!read[0].only_handlers);
    let ended = engine.force_quit_leftovers(&[LEFTOVER_DRIVERS[0], STUCK_LEFTOVER]);
    assert_eq!(ended[0].outcome, QuitOutcome::Quit);
    assert!(
        matches!(&ended[1].outcome, QuitOutcome::Failed { why } if why.contains(crate::crossover::CANNOT_END)),
        "{:?}",
        ended[1]
    );
    remove(dir.path()).unwrap();
    assert!(!dir.path().exists(), "the locked disk is not taken away");
}

#[test]
fn nvapi_left_as_is_has_cuvee_s_dxmt_whose_nvapi_names_the_card_twice() {
    let (_dir, engine) = built("nvapiLeftAsIs");
    let runners = engine.runners();
    let preview = runner(&runners, CROSSOVER_PREVIEW);
    assert_eq!(preview.wine.summary, Summary::Patched);
    assert_eq!(preview.card, Some(Card::Rtx5090));
    let (source, nvapi) = dxmt(&engine, preview);
    assert_eq!(source, cuvee_build());
    assert!(
        matches!(&nvapi, NvapiIdentity::AsShipped { why } if why.contains("found 2 times")),
        "{nvapi:?}"
    );
    assert_eq!(listed(&engine), listed_everywhere());
    assert!(engine.is_dxmt_kept(&listed_release(&engine, DXMT_TAG)));
}

#[test]
fn nvapi_no_card_has_crossover_26_3_whose_dxmt_names_no_card() {
    let (_dir, engine) = built("nvapiNoCard");
    let runners = engine.runners();
    assert_eq!(names(&runners), [CROSSOVER]);
    let crossover = &runners[0];
    assert_eq!(crossover.version.as_deref(), Some(RELEASE_VERSION));
    assert_eq!(crossover.wine.summary, Summary::Original);
    assert_eq!(
        dxmt(&engine, crossover),
        (DxmtSource::Vendor, NvapiIdentity::NoCard)
    );
    assert!(bottles(&engine).is_empty());
}

#[test]
fn unsupported_build_has_a_wine_a_d3dmetal_and_an_nvapi_cuvee_does_not_know() {
    let (_dir, engine) = built("unsupportedBuild");
    let runners = engine.runners();
    let crossover = &runners[0];
    assert!(matches!(
        crossover.wine.summary,
        Summary::Unsupported { .. }
    ));
    assert_eq!(crossover.gptk[0].identity.summary, Summary::Original);
    assert!(matches!(
        crossover.gptk[1].identity.summary,
        Summary::Unsupported { .. }
    ));
    assert!(matches!(
        dxmt(&engine, crossover),
        (DxmtSource::Vendor, NvapiIdentity::AsShipped { .. })
    ));
    assert!(
        matches!(&wineloader(crossover), Summary::Unsupported { reason } if reason.contains("not found")),
        "{:?}",
        wineloader(crossover)
    );
    assert_eq!(
        cpu_features(crossover),
        Summary::Unsupported {
            reason: format!("ntdll.so (x86_64): {}", crate::ntdll::UNKNOWN_CONTEXT_CODE)
        }
    );
    let shaders = shader_cache(crossover);
    let reason = crate::library::NOT_OURS;
    assert_eq!(
        shaders.intel,
        crate::ShaderCacheCover::LeftOut(crate::ShaderCacheLeftOut::UnknownFile {
            file: "cuvee.dylib".into(),
            reason: reason.into()
        })
    );
    assert_eq!(
        shaders.report.summary,
        Summary::Unsupported {
            reason: format!("cuvee.dylib: {reason}")
        }
    );
    assert!(
        matches!(&video_decoder(crossover), Summary::Unsupported { reason } if reason.starts_with("winegstreamer.dll (x86_64): ")),
        "{:?}",
        video_decoder(crossover)
    );
}

#[test]
fn an_unknown_scenario_is_refused_and_nothing_is_built() {
    let dir = sample_tempdir();
    let error = build("someOther", dir.path()).unwrap_err();
    assert!(error.contains("typical"), "{error}");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_folder_that_is_not_empty_gets_no_disk() {
    let dir = sample_tempdir();
    std::fs::write(dir.path().join("kept"), b"someone's").unwrap();
    assert!(build("fresh", dir.path()).is_err());
    assert_eq!(
        std::fs::read(dir.path().join("kept")).unwrap(),
        b"someone's"
    );
    assert!(!dir.path().join(SAMPLE_MARKER).exists());
}

#[test]
fn only_a_marked_disk_is_taken_away() {
    let dir = tempdir();
    std::fs::write(dir.path().join("kept"), b"someone's").unwrap();
    assert!(remove(dir.path()).is_err());
    assert!(dir.path().join("kept").exists());
}

/// The Mach-O files of CrossOver Preview the identity changes, with the
/// sites each is read by.
fn preview_binaries(engine: &Engine) -> Vec<(PathBuf, Vec<crate::patch::Site>)> {
    let app = preview(engine);
    let at = CrossOverAt(&app);
    vec![
        (at.unix("winemac.so"), crossover_sites(sites::winemac)),
        (at.unix("win32u.so"), crossover_sites(sites::win32u)),
        (at.d3dmetal(APPLE_GPTK), crossover_sites(sites::d3dmetal)),
        (at.d3dmetal(APPLE_GPTK3), crossover_sites(sites::d3dmetal_3)),
    ]
}

fn preview(engine: &Engine) -> PathBuf {
    engine.paths().applications[0].join(format!("{CROSSOVER_PREVIEW}.app"))
}

/// The framework whose main binary `file` is, from its
/// `<name>.framework/Versions/A/<name>`.
fn framework_of(file: &Path) -> Option<PathBuf> {
    let framework = file.parent()?.parent()?.parent()?;
    let name = file.file_name()?.to_str()?;
    (framework.file_name()?.to_str()? == format!("{name}.framework"))
        .then(|| framework.to_path_buf())
}

/// Checks the signature of `path`, of its framework when it is one's
/// binary, as the engine checks it.
fn verified(path: &Path) {
    let signed = framework_of(path).unwrap_or_else(|| path.to_path_buf());
    Codesign
        .verify(&signed)
        .unwrap_or_else(|why| panic!("{}: {why}", signed.display()));
}

#[test]
fn a_vendor_file_signed_ad_hoc_reads_as_the_vendor_s_with_every_site_found_once() {
    let (_dir, engine) = built("fresh");
    for (path, sites) in preview_binaries(&engine) {
        verified(&path);
        let data = std::fs::read(&path).unwrap();
        let found = Inspection::of(data, &sites).site_ranges();
        assert_eq!(found.len(), sites.len(), "{}", path.display());
    }
    let runners = engine.runners();
    let preview = runner(&runners, CROSSOVER_PREVIEW);
    assert_eq!(preview.wine.summary, Summary::Original);
    for gptk in &preview.gptk {
        assert_eq!(gptk.identity.summary, Summary::Original);
    }
}

#[test]
fn apply_then_restore_on_a_disk_puts_back_the_vendor_s_files_signed() {
    let (_dir, engine) = built("fresh");
    let binaries = preview_binaries(&engine);
    let shipped: Vec<Vec<u8>> = binaries
        .iter()
        .map(|(path, _)| std::fs::read(path).unwrap())
        .collect();
    let app = preview(&engine);

    apply_identity(&engine, &app, Card::Rtx5090);
    for ((path, _), before) in binaries.iter().zip(&shipped) {
        verified(path);
        assert_ne!(&std::fs::read(path).unwrap(), before, "{}", path.display());
    }
    assert_eq!(
        runner(&engine.runners(), CROSSOVER_PREVIEW).wine.summary,
        Summary::Patched
    );

    let record = Record::default();
    engine.restore_identity(&app, &[], &record).unwrap();
    record.done("restoring CrossOver Preview");
    for ((path, _), before) in binaries.iter().zip(&shipped) {
        verified(path);
        let now = std::fs::read(path).unwrap();
        same_build(before, &now, &[]).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
        assert_eq!(
            &now,
            before,
            "{} is not the vendor's, byte for byte",
            path.display()
        );
    }
    assert_eq!(
        runner(&engine.runners(), CROSSOVER_PREVIEW).wine.summary,
        Summary::Original
    );
}

/// winemac.so of another build than the disk's: one more byte of code.
fn other_winemac_build() -> Vec<u8> {
    let mut text = winemac_text();
    text.push(0x90);
    unsigned(&image(&text, VENDOR))
}

#[test]
fn a_kept_original_is_the_signed_vendor_file_and_goes_back_only_onto_its_build() {
    let (_dir, engine) = built("fresh");
    let app = preview(&engine);
    let winemac = CrossOverAt(&app).unix("winemac.so");
    let kept = engine
        .paths()
        .originals(CROSSOVER_PREVIEW, PREVIEW_VERSION)
        .join(winemac.strip_prefix(&app).unwrap());
    let shipped = std::fs::read(&winemac).unwrap();

    apply_identity(&engine, &app, Card::Rtx5090);
    assert_eq!(
        std::fs::read(&kept).unwrap(),
        shipped,
        "the kept original is not the vendor's signed file"
    );

    // Another build of the same version takes its place, patched by some
    // other means: the kept original is not that build's.
    std::fs::write(&winemac, other_winemac_build()).unwrap();
    put(
        &winemac,
        &crossover_sites(sites::winemac),
        crate::games_see::testing::current,
    );
    Codesign.sign(&winemac, None).unwrap();
    let other = std::fs::read(&winemac).unwrap();
    let record = Record::default();
    let _ = engine.restore_identity(&app, &[], &record);
    assert_eq!(
        std::fs::read(&winemac).unwrap(),
        other,
        "the kept original went back onto another build"
    );
    verified(&winemac);

    // Patching the other build, as shipped, leaves the first build's
    // original as kept.
    std::fs::write(&winemac, other_winemac_build()).unwrap();
    Codesign.sign(&winemac, None).unwrap();
    let record = Record::default();
    let _ = engine.apply_identity(&app, &[], Card::Rtx5090, &record);
    assert_eq!(
        std::fs::read(&kept).unwrap(),
        shipped,
        "another build's file was kept over the original"
    );
}

#[test]
fn a_runner_picked_off_the_disk_is_refused_and_left_as_it_was() {
    // A CrossOver picked by hand from elsewhere on this Mac: here a
    // made-up one in the tests' own folder, made before the disk confines
    // this process. The engine refuses it before reading it, so no write
    // to it is ever tried; fsx's tests cover a write that would be.
    let elsewhere = tempdir();
    let app = elsewhere.path().join("CrossOver.app");
    crate::games_see::testing::crossover(&app, 0, false);
    let winemac = CrossOverAt(&app).unix("winemac.so");
    let before = std::fs::read(&winemac).unwrap();
    let (_dir, engine) = built("fresh");

    let record = Record::default();
    let report = engine.apply_identity(&app, &[], Card::Rtx5090, &record);
    let said = format!("{report:?}\n{}", record.lines.lock().unwrap().join("\n"));
    assert!(
        !matches!(&report, Ok(report) if report.runner.outcome == TargetOutcome::Done),
        "{said}"
    );
    assert!(
        matches!(&report, Err(Error::OffSampleDisk { path }) if path == &app),
        "{said}"
    );
    assert_eq!(std::fs::read(&winemac).unwrap(), before, "the file changed");
}

#[test]
fn a_listed_release_installs_from_what_github_serves_on_the_disk() {
    let (_dir, engine) = built("fresh");
    assert_eq!(listed(&engine), listed_everywhere());
    let release = listed_release(&engine, "v0.74");
    assert!(!engine.is_dxmt_kept(&release));
    let preview = runner(&engine.runners(), CROSSOVER_PREVIEW).path.clone();
    install_dxmt(&engine, &release, &preview, Card::Rtx4090);
    let read = runner(&engine.runners(), CROSSOVER_PREVIEW).clone();
    assert_eq!(
        dxmt(&engine, &read),
        (
            DxmtSource::Cuvee {
                build: "v0.74".into()
            },
            NvapiIdentity::Patched {
                card: Card::Rtx4090
            }
        )
    );
}

#[test]
fn a_release_github_serves_unlike_its_listing_is_not_installed() {
    let (dir, engine) = built("fresh");
    let release = listed_release(&engine, "v0.74");
    let DxmtBuild::Release(listed) = &release else {
        unreachable!("a release was asked for")
    };
    let root = dir.path().canonicalize().unwrap();
    // The listed size, with one byte of another archive.
    let served = release_archive_at(&root, listed);
    let mut other = std::fs::read(&served).unwrap();
    other[0] ^= 1;
    std::fs::write(&served, other).unwrap();
    let preview = runner(&engine.runners(), CROSSOVER_PREVIEW).path.clone();

    let record = Record::default();
    let report = engine.install_dxmt(
        Some(&release),
        &[(preview.clone(), Card::Rtx4090)],
        None,
        false,
        &record,
        &CancelToken::new(),
    );
    let said = format!("{report:?}\n{}", record.lines.lock().unwrap().join("\n"));
    assert!(
        said.contains("its checksum is not the one listed"),
        "{said}"
    );
    let read = runner(&engine.runners(), CROSSOVER_PREVIEW).clone();
    assert_eq!(dxmt(&engine, &read).0, DxmtSource::Vendor, "{said}");
}

#[test]
fn restoring_a_yaagl_edition_on_a_disk_takes_its_identity_off() {
    let (_dir, engine) = built("typical");
    let edition = runner(&engine.runners(), YAAGL_OS).path.clone();
    let record = Record::default();
    engine.restore_identity(&edition, &[], &record).unwrap();
    record.done("restoring Yaagl OS");
    let read = runner(&engine.runners(), YAAGL_OS).clone();
    assert_eq!(read.wine.summary, Summary::Original);
    assert_eq!(read.card, None);
}

#[test]
fn unsetting_a_bottle_on_a_disk_leaves_it_without_the_identity() {
    let (_dir, engine) = built("typical");
    let bottle = engine
        .bottles()
        .unwrap()
        .into_iter()
        .find(|b| b.name == "D3DMetal")
        .unwrap();
    engine.unset_bottle_identity(&bottle).unwrap();
    assert_eq!(
        bottles(&engine),
        [
            ("D3DMetal".into(), BottleIdentity::NotSet, None),
            ("DXMT".into(), BottleIdentity::Set, Some(Card::Rtx5090)),
        ]
    );
}

/// The newest main build GitHub lists on the disk, and how Cuvee names
/// it: its commit's first seven characters.
fn listed_main_build(engine: &Engine) -> (DxmtBuild, String) {
    let builds = engine.list_dxmt_builds().unwrap();
    let newest = builds.commits.into_iter().next().unwrap();
    let short = newest.sha[..7].to_owned();
    (DxmtBuild::Commit(newest), short)
}

#[test]
fn a_listed_main_build_installs_from_what_the_mirror_serves_on_the_disk() {
    let (_dir, engine) = built("fresh");
    let (build, short) = listed_main_build(&engine);
    assert!(!engine.is_dxmt_kept(&build));
    let preview = runner(&engine.runners(), CROSSOVER_PREVIEW).path.clone();
    install_dxmt(&engine, &build, &preview, Card::Rtx4090);
    let read = runner(&engine.runners(), CROSSOVER_PREVIEW).clone();
    assert_eq!(
        dxmt(&engine, &read),
        (
            DxmtSource::Cuvee { build: short },
            NvapiIdentity::Patched {
                card: Card::Rtx4090
            }
        )
    );
}

#[test]
fn a_main_build_the_mirror_serves_unlike_its_listing_is_not_installed() {
    let (dir, engine) = built("fresh");
    let (build, _) = listed_main_build(&engine);
    let DxmtBuild::Commit(listed) = &build else {
        unreachable!("a main build was asked for")
    };
    let root = dir.path().canonicalize().unwrap();
    // The listed size, with one byte of another archive.
    let served = commit_archive_at(&root, listed, ARTIFACT_X86);
    let mut other = std::fs::read(&served).unwrap();
    other[0] ^= 1;
    std::fs::write(&served, other).unwrap();
    let preview = runner(&engine.runners(), CROSSOVER_PREVIEW).path.clone();

    let record = Record::default();
    let report = engine.install_dxmt(
        Some(&build),
        &[(preview.clone(), Card::Rtx4090)],
        None,
        false,
        &record,
        &CancelToken::new(),
    );
    let said = format!("{report:?}\n{}", record.lines.lock().unwrap().join("\n"));
    assert!(
        said.contains("its checksum is not the one listed"),
        "{said}"
    );
    let read = runner(&engine.runners(), CROSSOVER_PREVIEW).clone();
    assert_eq!(dxmt(&engine, &read).0, DxmtSource::Vendor, "{said}");
    assert!(!engine.is_dxmt_kept(&build), "{said}");
}

#[test]
fn taking_a_disk_away_follows_no_link_out_of_it() {
    use std::os::unix::fs::PermissionsExt;
    let outside = tempdir();
    let kept = outside.path().join("kept");
    std::fs::create_dir(&kept).unwrap();
    std::fs::set_permissions(&kept, std::fs::Permissions::from_mode(0o700)).unwrap();
    let disk = sample_tempdir();
    std::fs::write(disk.path().join(SAMPLE_MARKER), SAMPLE_MARK).unwrap();
    std::os::unix::fs::symlink(&kept, disk.path().join("link")).unwrap();
    let locked = disk.path().join("locked");
    std::fs::create_dir(&locked).unwrap();
    std::fs::write(locked.join("file"), b"x").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(READ_ONLY_DIR)).unwrap();

    remove(disk.path()).unwrap();
    assert!(!disk.path().exists());
    let mode = std::fs::metadata(&kept).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700, "a folder outside the disk was changed");
}

#[test]
fn a_job_that_does_not_end_done_stops_the_build_with_its_log() {
    let record = Record::default();
    record.step("Patching Wine");
    record.log("winemac.so: refused");
    record.target_finished(
        Path::new("CrossOver.app"),
        &TargetOutcome::Failed {
            reason: "no room".into(),
        },
    );
    let said = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| record.done("a job")))
        .expect_err("the build went on");
    let said = said.downcast_ref::<String>().cloned().unwrap_or_default();
    for part in [
        "a job",
        "CrossOver.app",
        "no room",
        "Patching Wine",
        "winemac.so: refused",
    ] {
        assert!(said.contains(part), "{part:?} missing from {said}");
    }
}

#[test]
fn a_job_that_ends_done_or_unchanged_lets_the_build_go_on() {
    let record = Record::default();
    record.target_finished(Path::new("a"), &TargetOutcome::Done);
    record.target_finished(Path::new("b"), &TargetOutcome::Unchanged);
    record.done("a job");
}

#[test]
fn every_disk_is_built_readable_whole_so_each_launch_can_copy_it() {
    use std::os::unix::fs::PermissionsExt;
    // Built alone: opening the disk sets the locks it declares.
    let dir = sample_tempdir();
    build("allStates", dir.path()).unwrap();
    let mut stack = vec![dir.path().to_path_buf()];
    while let Some(path) = stack.pop() {
        let meta = std::fs::symlink_metadata(&path).unwrap();
        if meta.is_symlink() {
            continue;
        }
        let mode = meta.permissions().mode();
        if meta.is_dir() {
            assert_eq!(mode & 0o700, 0o700, "{} is locked", path.display());
            stack.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
        } else {
            assert_eq!(mode & 0o400, 0o400, "{} cannot be read", path.display());
        }
    }
}

#[test]
fn arm_bottles_lists_the_oldest_main_build_for_intel_bottles_only() {
    let (_dir, engine) = built("armBottles");
    let builds = engine.list_dxmt_builds().unwrap();
    let with_arm: Vec<(&str, bool)> = builds
        .commits
        .iter()
        .map(|c| (c.sha.as_str(), c.arm64.is_some()))
        .collect();
    let expected: Vec<(&str, bool)> = DXMT_MAIN_BUILDS
        .iter()
        .map(|b| (b.0, b.0 != DXMT_MAIN_BUILD_INTEL_ONLY))
        .collect();
    assert_eq!(with_arm, expected);
    assert!(expected.iter().any(|(_, arm)| *arm));
    let intel_only: Vec<&str> = builds.intel_only.iter().map(|b| b.sha.as_str()).collect();
    assert_eq!(intel_only, [DXMT_MAIN_BUILD_INTEL_ONLY]);
}

/// As Apple's do: from GPTK 4.0 beta 3 on, the `libd3dshared.dylib` beside
/// D3DMetal knows the variable that names another file to open.
#[test]
fn only_gptk_4_s_library_beside_d3dmetal_opens_another() {
    let knows = |d3dmetal: D3dmetal| {
        let dir = tempdir();
        shipped_gptk(&d3dmetal).write(dir.path());
        let data = std::fs::read(dir.path().join("external/libd3dshared.dylib")).unwrap();
        let name = b"D3DMETAL_FRAMEWORK_PATH";
        data.windows(name.len()).any(|w| w == name)
    };
    assert!(knows(D3dmetal::Known(D3dmetalBuild::V4b4)));
    assert!(knows(D3dmetal::Known(D3dmetalBuild::V4b3)));
    assert!(!knows(D3dmetal::Known(D3dmetalBuild::V3)));
    assert!(!knows(D3dmetal::Unknown));
}

#[test]
fn a_switch_whose_build_cuvee_does_not_know_reaches_no_bottle() {
    let (_dir, engine) = built("unsupportedBuild");
    let runners = engine.runners();
    let reach = reach(&runners[0]);
    let nothing = crate::Reach::NOTHING;
    assert_eq!(
        [
            reach.wineloader,
            reach.cpu_features,
            reach.shader_cache,
            reach.video_decoder
        ],
        [nothing; 4]
    );
    // The launcher is one Cuvee knows there, so its patch still reaches.
    assert_eq!(reach.launcher_env, reaching(true, false, None));
}

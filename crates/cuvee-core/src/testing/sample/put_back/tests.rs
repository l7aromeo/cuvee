use super::*;
use crate::dmg::testing::mounts_under;
use crate::dxmt::DxmtSource;
use crate::gptk::GptkSource;
use crate::gptk::mirror::{Copier, MIRRORED};
use crate::runner::Runner;
use crate::testing::sample::tests::{built, cuvee_build, dxmt, names, runner};

/// A bottle's name and each mirrored DLL CrossOver put back, with whose
/// copy it replaced.
type PutBack = (String, Vec<(String, Option<Copier>)>);

/// Every bottle's mirrored DLLs CrossOver put back.
fn put_back_dlls(engine: &Engine) -> Vec<PutBack> {
    engine
        .bottles()
        .unwrap()
        .into_iter()
        .map(|b| {
            let dlls = b
                .mirrored_dlls
                .into_iter()
                .filter(|dll| dll.crossover_put_back)
                .map(|dll| (dll.file.label, dll.copier))
                .collect();
            (b.name, dlls)
        })
        .collect()
}

/// Where the GPTK in each of `crossover`'s folders came from.
fn gptk_sources(crossover: &Runner) -> Vec<GptkSource> {
    crossover
        .gptk
        .iter()
        .map(|view| view.source.clone())
        .collect()
}

/// What putBack and putBackWaiting share: both NVIDIA DLLs GPTK copied
/// into the D3DMetal bottle, and both DXMT copied into the DXMT bottle,
/// are CrossOver's placeholders again. GPTK's image, which the engine
/// attached on the disk to install it, is detached.
fn assert_put_back(disk: &Path, engine: &Engine) {
    assert_eq!(mounts_under(disk), Vec::<PathBuf>::new());
    assert_eq!(
        put_back_dlls(engine),
        [
            (
                D3DMETAL_BOTTLE.into(),
                MIRRORED
                    .map(|dll| (dll.into(), Some(Copier::Gptk)))
                    .to_vec()
            ),
            (
                DXMT_BOTTLE.into(),
                MIRRORED
                    .map(|dll| (dll.into(), Some(Copier::Dxmt)))
                    .to_vec()
            ),
        ]
    );
}

#[test]
fn put_back_has_crossover_on_cuvee_s_builds_and_bottles_whose_copies_it_put_back() {
    let (dir, engine) = built("putBack");
    let runners = engine.runners();
    assert_eq!(names(&runners), [CROSSOVER]);
    let crossover = runner(&runners, CROSSOVER);
    assert_eq!(
        gptk_sources(crossover),
        [GptkSource::Cuvee {
            release: GPTK_RELEASE.into()
        }]
    );
    assert_eq!(dxmt(&engine, crossover).0, cuvee_build());
    assert_put_back(dir.path(), &engine);
}

#[test]
fn put_back_waiting_has_crossover_on_its_own_builds_and_bottles_whose_copies_it_put_back() {
    let (dir, engine) = built("putBackWaiting");
    let runners = engine.runners();
    assert_eq!(names(&runners), [CROSSOVER]);
    let crossover = runner(&runners, CROSSOVER);
    assert_eq!(gptk_sources(crossover), [GptkSource::CodeWeavers]);
    assert_eq!(dxmt(&engine, crossover).0, DxmtSource::Vendor);
    assert_put_back(dir.path(), &engine);
}

/// The engine sample mode runs checks D3DMetal's signature as it does on a
/// Mac: the disk's GPTK image, whose D3DMetal Apple never signed, is kept
/// but not reused, and with nothing to download offline, no GPTK goes in.
#[test]
fn sample_mode_s_engine_refuses_the_disk_s_made_up_gptk_image() {
    let (_dir, engine) = built("putBack");
    let crossover = runner(&engine.runners(), CROSSOVER).path.clone();
    let release = gptk_release();
    assert!(engine.is_gptk_kept(&release));
    let record = Record::default();
    let installed = engine.install_gptk(
        &[(crossover, Card::Rtx5090)],
        None,
        &release,
        &mut AppleCookies::default(),
        &record,
        &CancelToken::new(),
    );
    let lines = record.lines.into_inner().unwrap();
    assert!(installed.is_err(), "{lines:?}");
    assert!(
        lines.iter().any(|line| line.contains("was not reused")),
        "{lines:?}"
    );
}

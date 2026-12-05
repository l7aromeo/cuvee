use super::*;
use crate::dxmt::DxmtSource;
use crate::gptk::mirror::{Copier, MIRRORED};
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

/// What putBack and putBackWaiting share: both NVIDIA DLLs DXMT copied
/// into the DXMT bottle are CrossOver's placeholders again.
fn assert_put_back(engine: &Engine) {
    assert_eq!(
        put_back_dlls(engine),
        [
            (D3DMETAL_BOTTLE.into(), vec![]),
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
    let (_dir, engine) = built("putBack");
    let runners = engine.runners();
    assert_eq!(names(&runners), [CROSSOVER]);
    let crossover = runner(&runners, CROSSOVER);
    assert_eq!(dxmt(&engine, crossover).0, cuvee_build());
    assert_put_back(&engine);
}

#[test]
fn put_back_waiting_has_crossover_on_its_own_builds_and_bottles_whose_copies_it_put_back() {
    let (_dir, engine) = built("putBackWaiting");
    let runners = engine.runners();
    assert_eq!(names(&runners), [CROSSOVER]);
    let crossover = runner(&runners, CROSSOVER);
    assert_eq!(dxmt(&engine, crossover).0, DxmtSource::Vendor);
    assert_put_back(&engine);
}

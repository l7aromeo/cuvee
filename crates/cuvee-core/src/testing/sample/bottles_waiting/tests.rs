use super::*;
use crate::Backend;
use crate::dxmt::DxmtSource;
use crate::gptk::GptkSource;
use crate::testing::sample::tests::{built, dxmt, names, runner};

#[test]
fn bottles_waiting_has_crossover_26_3_with_its_own_builds_and_two_bottles_with_no_copies() {
    let (_dir, engine) = built("bottlesWaiting");
    let runners = engine.runners();
    assert_eq!(names(&runners), [CROSSOVER]);
    let crossover = runner(&runners, CROSSOVER);
    assert_eq!(crossover.version.as_deref(), Some(RELEASE_VERSION));
    assert_eq!(crossover.wine_version.as_deref(), Some(RELEASE_WINE));
    let gptk: Vec<_> = crossover
        .gptk
        .iter()
        .map(|view| (view.source.clone(), view.d3dmetal_version.as_deref()))
        .collect();
    assert_eq!(gptk, [(GptkSource::CodeWeavers, Some(D3DMETAL_3))]);
    assert_eq!(dxmt(&engine, crossover).0, DxmtSource::Vendor);
    let bottles: Vec<_> = engine
        .bottles()
        .unwrap()
        .into_iter()
        .map(|b| {
            let copied = b.mirrored_dlls.iter().any(|dll| dll.copier.is_some());
            (b.name, b.backend, b.nvidia_extension, copied, b.restorable)
        })
        .collect();
    assert_eq!(
        bottles,
        [
            (
                D3DMETAL_BOTTLE.into(),
                Backend::D3DMetal,
                false,
                false,
                vec![]
            ),
            (DXMT_BOTTLE.into(), Backend::Dxmt, true, false, vec![]),
        ]
    );
}

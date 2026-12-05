use super::*;
use crate::Backend;
use crate::testing::sample::tests::{bottles, built, names, runner};

fn leftover_pids(engine: &Engine) -> Vec<u32> {
    engine
        .leftover_wine_processes()
        .iter()
        .map(|p| p.pid)
        .collect()
}

#[test]
fn empty_has_nothing_installed_and_the_leftover_drivers_running() {
    let (_dir, engine) = built("empty");
    assert_eq!(names(&engine.runners()), Vec::<&str>::new());
    assert_eq!(bottles(&engine), []);
    assert_eq!(leftover_pids(&engine), LEFTOVER_DRIVERS);
}

#[test]
fn yaagl_only_has_three_editions_one_without_dxmt_one_on_d3dmetal() {
    let (_dir, engine) = built("yaaglOnly");
    let runners = engine.runners();
    assert_eq!(names(&runners), [YAAGL_HSR, YAAGL_OS, YAAGL_ZZZ]);
    let patched = runner(&runners, YAAGL_OS);
    assert_eq!(
        (
            patched.card,
            patched.render_backend.clone(),
            patched.dxmt_present
        ),
        (Some(Card::Rtx4090), Some(Backend::Dxmt), true)
    );
    let hsr = runner(&runners, YAAGL_HSR);
    assert_eq!(
        (hsr.render_backend.clone(), hsr.dxmt_present),
        (Some(Backend::Dxmt), false)
    );
    let zzz = runner(&runners, YAAGL_ZZZ);
    assert_eq!(zzz.render_backend, Some(Backend::D3DMetal));
    assert_eq!(bottles(&engine), []);
    assert_eq!(leftover_pids(&engine), LEFTOVER_DRIVERS);
}

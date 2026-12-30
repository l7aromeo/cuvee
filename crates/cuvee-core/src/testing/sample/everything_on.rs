//! everythingOn: pages with nothing off, each at another point for the switch
//! at its top. In CrossOver 26.3 and a Yaagl edition everything is whole and
//! current; in CrossOver Preview it is all there too, but both of Cuvee's
//! libraries are an earlier version's. The D3DMetal and the DXMT bottle hold
//! the identity and the files CrossOver 26.3 gave them.

use super::put_back::CuveesBuilds;
use super::ray_tracing::put_earlier_library;
use super::*;

/// The card every page and bottle tells: one, so no page waits for another.
const CARD: Card = Card::Rtx4090;

pub(super) fn everything_on(disk: &Disk) {
    let preview = shipped_crossover_with(disk, CROSSOVER_PREVIEW, D3dmetalBuild::V4b4);
    let yaagl = disk.yaagl_edition(YAAGL_OS, true);
    let CuveesBuilds {
        engine,
        crossover,
        bottles,
        dxmt,
    } = CuveesBuilds::install(disk);
    for app in [&crossover, &preview] {
        hide_wineloader(&engine, app);
        start_with_variables(&engine, app);
        fill_in_cpu_features(&engine, app);
        fix_videos(&engine, app);
        keep_more_shaders(&engine, app, ShaderCacheSize::DEFAULT);
    }
    // CrossOver 26.3's D3DMetal, GPTK 4.0 beta 3's, is too old for these.
    fix_ray_tracing(&engine, &preview);
    turn_on_frame_generation(disk, &preview);
    for runner in [&preview, &yaagl] {
        install_dxmt(&engine, &dxmt, runner, CARD);
    }
    for runner in [&crossover, &preview, &yaagl] {
        apply_identity(&engine, runner, CARD);
    }
    for bottle in &bottles {
        set_bottle_identity(&engine, bottle, CARD);
    }
    put_earlier_library(disk, &preview);
    // Last, as turning a switch on again writes the current one.
    let library = CrossOverAt(&preview).unix("cuvee.dylib");
    std::fs::write(library, library::testing::earlier(Arch::Intel)).unwrap();
}

#[cfg(test)]
mod tests;

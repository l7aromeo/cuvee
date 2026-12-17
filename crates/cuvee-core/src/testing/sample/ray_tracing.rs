//! The scenarios of the switch that fixes ray tracing crashes, each with a
//! CrossOver Preview.

use super::arm_bottles::d3dmetal_in_arm;
use super::*;

/// Off in both, as a newer GPTK would change: CrossOver Preview has no
/// current D3DMetal, and CrossOver 26.3's, GPTK 3's, opens no other
/// library.
pub(super) fn needs_gptk(disk: &Disk) {
    disk.crossover(&CrossOverSpec {
        name: CROSSOVER,
        version: RELEASE_VERSION,
        wine: RELEASE_WINE,
        known_wine: true,
        gptk: &[(APPLE_GPTK, D3dmetal::Known(D3dmetalBuild::V3))],
        dxmt: Some(Dll::shipped()),
    });
    let preview = shipped_crossover(disk, CROSSOVER_PREVIEW);
    std::fs::remove_dir_all(CrossOverAt(&preview).lib().join(APPLE_GPTK)).unwrap();
    disk.crossover_bottle("Steam", D3DMETAL_ENV);
    disk.sign_vendor_files();
}

/// On in CrossOver Preview, whose D3DMetal GPTK 3's then took the place of.
pub(super) fn d3dmetal_replaced(disk: &Disk) {
    let preview = shipped_crossover(disk, CROSSOVER_PREVIEW);
    disk.crossover_bottle("Steam", D3DMETAL_ENV);
    disk.sign_vendor_files();
    fix_ray_tracing(&disk.engine(), &preview);
    let current = CrossOverAt(&preview).lib().join(APPLE_GPTK);
    std::fs::remove_dir_all(&current).unwrap();
    disk.gptk(&current, &D3dmetal::Known(D3dmetalBuild::V3));
    sign_below(&current);
}

/// On in CrossOver Preview for Intel bottles alone: its arm64 ntdll.so has
/// no room to load Cuvee's library.
pub(super) fn intel_only(disk: &Disk) {
    let preview = shipped_crossover_with(disk, CROSSOVER_PREVIEW, D3dmetalBuild::V4b4);
    disk.arm_wine(&preview, Some(0));
    d3dmetal_in_arm(&preview);
    disk.crossover_bottle("Steam", D3DMETAL_ENV);
    disk.sign_vendor_files();
    fix_ray_tracing(&disk.engine(), &preview);
}

#[cfg(test)]
mod tests;

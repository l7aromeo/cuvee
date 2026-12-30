//! The scenarios of the switches in front of D3DMetal, the one that fixes ray
//! tracing crashes and multi frame generation, each with a CrossOver Preview.

use super::arm_bottles::d3dmetal_in_arm;
use super::*;

/// Off in both, as a newer GPTK would change: CrossOver Preview has no
/// current D3DMetal, and CrossOver's, 4.0b3, is too old.
pub(super) fn needs_gptk(disk: &Disk) {
    shipped_crossover(disk, CROSSOVER);
    let preview = shipped_crossover(disk, CROSSOVER_PREVIEW);
    std::fs::remove_dir_all(CrossOverAt(&preview).lib().join(APPLE_GPTK)).unwrap();
    disk.crossover_bottle("Steam", D3DMETAL_ENV);
    disk.sign_vendor_files();
}

/// On in CrossOver Preview, whose D3DMetal GPTK 3's then took the place of.
pub(super) fn d3dmetal_replaced(disk: &Disk) {
    let preview = shipped_crossover_with(disk, CROSSOVER_PREVIEW, D3dmetalBuild::V4b4);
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

/// What the bottle that keeps frame generation off by itself sets.
const OWN_GENERATION_OFF: &str = "\"CUVEE_MFG\" = \"0\"\n";

/// Both on in CrossOver Preview, with the D3DMetal library of an earlier
/// Cuvee: each reads as an earlier version's until it is updated. One of the
/// two bottles keeps frame generation off by itself.
pub(super) fn frame_generation_earlier(disk: &Disk) {
    let preview = shipped_crossover_with(disk, CROSSOVER_PREVIEW, D3dmetalBuild::V4b4);
    disk.crossover_bottle("Steam", D3DMETAL_ENV);
    disk.crossover_bottle("Epic", &format!("{D3DMETAL_ENV}{OWN_GENERATION_OFF}"));
    disk.sign_vendor_files();
    fix_ray_tracing(&disk.engine(), &preview);
    turn_on_frame_generation(disk, &preview);
    put_earlier_library(disk, &preview);
}

/// Puts an earlier Cuvee's D3DMetal library into the CrossOver at `app`,
/// which has the current one: the disk's app holds it while the switch is
/// turned on again.
pub(super) fn put_earlier_library(disk: &Disk, app: &Path) {
    let library = disk.root.join(crate::engine::SAMPLE_D3DMETAL_LIBRARY);
    let current = std::fs::read(&library).unwrap();
    std::fs::write(&library, unsigned(&library::testing::earlier_d3dmetal())).unwrap();
    fix_ray_tracing(&disk.engine(), app);
    std::fs::write(&library, current).unwrap();
}

/// Both on in CrossOver Preview, where the D3DMetal library finds no released
/// Cuvee in a folder for apps and so does nothing.
pub(super) fn frame_generation_no_release(disk: &Disk) {
    let app = disk.root.join(crate::engine::SAMPLE_D3DMETAL_LIBRARY);
    let library = library::testing::d3dmetal_asking_for_cuvee();
    std::fs::write(app, unsigned(&library)).unwrap();
    let preview = shipped_crossover_with(disk, CROSSOVER_PREVIEW, D3dmetalBuild::V4b4);
    disk.crossover_bottle("Steam", D3DMETAL_ENV);
    disk.sign_vendor_files();
    fix_ray_tracing(&disk.engine(), &preview);
    turn_on_frame_generation(disk, &preview);
}

#[cfg(test)]
mod tests;

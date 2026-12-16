//! The scenarios of the switch that keeps more compiled shaders, each two
//! CrossOvers and a bottle: CrossOver Preview, which runs Arm bottles too,
//! and CrossOver 26.3, which runs none. What this Mac says of Metal and of
//! its free space is made up.

use super::*;
use crate::shader_cache::probe::{Declared, Limit, sample_testing::declare};

/// What the check program says when the limit is out of reach, as a clause.
const LIMIT_GONE: &str = "the function that opens the shader cache is missing";
/// What the engine says of Intel code on a Mac without Rosetta.
const NO_INTEL_CODE: &str = "the program that looks for the shader limit did not run as Intel code";
/// Free space below the size picked first: 8 GB.
const LITTLE_SPACE: u64 = 8_000_000_000;
/// Settings naming a size Cuvee never writes.
const OTHER_SIZE: &[u8] = b"shader_cache_mib=7000\n";

/// Both CrossOvers as shipped, the Preview with its Arm Wine, whose
/// ntdll.so has `room` bytes for load commands, or plenty.
fn two(disk: &Disk, room: Option<usize>) -> (PathBuf, PathBuf) {
    let crossover = disk.crossover(&CrossOverSpec {
        name: CROSSOVER,
        version: RELEASE_VERSION,
        wine: RELEASE_WINE,
        known_wine: true,
        gptk: &[(APPLE_GPTK, D3dmetal::Known(D3dmetalBuild::V3))],
        dxmt: Some(Dll::shipped()),
    });
    let preview = shipped_crossover(disk, CROSSOVER_PREVIEW);
    disk.arm_wine(&preview, room);
    disk.crossover_bottle("Steam", D3DMETAL_ENV);
    disk.sign_vendor_files();
    (crossover, preview)
}

/// On at 10 GB in CrossOver Preview when a macOS update moved the limit
/// out of reach, for both kinds of bottle; off in CrossOver.
pub(super) fn limit_gone(disk: &Disk) {
    let (_, preview) = two(disk, None);
    keep_more_shaders(&disk.engine(), &preview, ShaderCacheSize::Gb10);
    let gone = Limit::NotFound(LIMIT_GONE.into());
    declare(
        &disk.root,
        &Declared {
            intel: gone.clone(),
            arm: gone,
            ..Declared::default()
        },
    );
}

/// On at 10 GB in CrossOver Preview for Intel bottles alone: its arm64
/// ntdll.so has no room to load Cuvee's library. Off in CrossOver.
pub(super) fn intel_only(disk: &Disk) {
    let (_, preview) = two(disk, Some(0));
    keep_more_shaders(&disk.engine(), &preview, ShaderCacheSize::Gb10);
}

/// The limit found for Intel programs alone: on at 10 GB in CrossOver
/// Preview for its Intel bottles, off in CrossOver.
pub(super) fn not_in_arm(disk: &Disk) {
    let (_, preview) = two(disk, None);
    declare(
        &disk.root,
        &Declared {
            arm: Limit::NotFound(LIMIT_GONE.into()),
            ..Declared::default()
        },
    );
    keep_more_shaders(&disk.engine(), &preview, ShaderCacheSize::Gb10);
}

/// A Mac without Rosetta, where Intel programs cannot be looked at: on at
/// 10 GB in CrossOver Preview for its Arm bottles; CrossOver, which runs
/// no Arm bottles, cannot have it.
pub(super) fn no_rosetta(disk: &Disk) {
    let (_, preview) = two(disk, None);
    declare(
        &disk.root,
        &Declared {
            intel: Limit::NotChecked(NO_INTEL_CODE.into()),
            ..Declared::default()
        },
    );
    keep_more_shaders(&disk.engine(), &preview, ShaderCacheSize::Gb10);
}

/// 8 GB free, less than the size picked first: off in CrossOver Preview,
/// and in CrossOver on with a size Cuvee never writes.
pub(super) fn low_space(disk: &Disk) {
    let (crossover, _) = two(disk, None);
    keep_more_shaders(&disk.engine(), &crossover, ShaderCacheSize::Gb5);
    disk.write(&CrossOverAt(&crossover).unix("cuvee.conf"), OTHER_SIZE);
    declare(
        &disk.root,
        &Declared {
            free_bytes: LITTLE_SPACE,
            ..Declared::default()
        },
    );
}

#[cfg(test)]
mod tests;

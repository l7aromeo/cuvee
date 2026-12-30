//! The scenarios that are typical with one thing changed: no bottles, no
//! DXMT bottle, no answer from GitHub, a main build of DXMT in CrossOver
//! Preview with or without Direct3D 12 or released since, a second CrossOver
//! beside it, and CrossOver Preview's CPU features filled in, or its in-game
//! videos fixed, but no longer signed or by an earlier version.

use super::put_back::keep_gptk;
use super::*;
use crate::apple::AppleCookies;
use crate::testing::AcceptApple;

/// The main build the scenarios install: the newest GitHub lists.
const MAIN_BUILD: &str = DXMT_MAIN_BUILDS[0].0;

/// typical with no bottle.
pub(super) fn no_bottles(disk: &Disk) {
    typical_with(disk, &[]);
}

/// typical with its D3DMetal bottle alone.
pub(super) fn no_dxmt_bottle(disk: &Disk) {
    typical_with(disk, &TYPICAL_BOTTLES[..1]);
}

/// typical, with CrossOver Preview's CPU features filled in and its
/// ntdll.so then left unsigned, on a runner that is not running, so the
/// switch can be turned on again to sign it.
pub(super) fn cpu_not_signed(disk: &Disk) {
    let preview = typical_preview(disk);
    fill_in_cpu_features(&disk.engine(), &preview);
    let ntdll = CrossOverAt(&preview).unix("ntdll.so");
    std::fs::write(&ntdll, unsigned(&std::fs::read(&ntdll).unwrap())).unwrap();
}

/// typical, with in-game videos fixed in CrossOver Preview and its
/// x86_64 decoder then left under a signature that no longer fits, on a
/// runner that is not running, so the switch can be turned on again to
/// finish it.
pub(super) fn video_not_signed(disk: &Disk) {
    let preview = typical_preview(disk);
    fix_videos(&disk.engine(), &preview);
    let unsigned = video_decoder::testing::x86_64_changed_in_place();
    video_decoder::testing::put(&preview, X86_64_WINDOWS, &unsigned);
}

/// typical, with in-game videos fixed in CrossOver Preview as a Cuvee
/// without the WMV and WMA decoder did: its DLLs changed, but no plugin and
/// no line for it, so the switch reads as an earlier version's and turns on
/// to add them.
pub(super) fn video_earlier(disk: &Disk) {
    let preview = typical_preview(disk);
    let engine = disk.engine();
    fix_videos(&engine, &preview);
    let launcher = preview
        .join(crate::crossover::SHARED_SUPPORT_DIR)
        .join(crate::crossover::LAUNCHER_FILE);
    let line = format!("{}\n", crate::gst_plugin::LAUNCHER_EDIT.lines[0]);
    let text = std::fs::read_to_string(&launcher).unwrap();
    assert_eq!(
        text.matches(&line).count(),
        1,
        "the line is not in the launcher once"
    );
    std::fs::write(&launcher, text.replace(&line, "")).unwrap();
    let plugin = crate::gst_plugin::Plugin::under(&disk.paths.home, None);
    std::fs::remove_dir_all(plugin.folder()).unwrap();
}

/// typical, where GitHub answers nothing, as when offline.
pub(super) fn offline(disk: &Disk) {
    typical(disk);
    disk.offline.set(true);
}

/// typical with `bottles` in place of its own.
fn typical_with(disk: &Disk, bottles: &[BottleSpec]) {
    let typical = Typical::write(disk, bottles);
    let engine = disk.engine();
    typical.patch(&engine);
    let build = disk.keep_dxmt(&engine, &Dll::shipped());
    install_dxmt(&engine, &build, &typical.preview, Card::Rtx5090);
    leftover_drivers(disk);
}

/// typical with the newest main build of DXMT in CrossOver Preview in
/// place of a release, installed without Direct3D 12.
pub(super) fn dxmt_from_main(disk: &Disk) {
    let typical = Typical::write(disk, TYPICAL_BOTTLES);
    let engine = disk.engine();
    typical.patch(&engine);
    let build = disk.keep_main_build(&engine, MAIN_BUILD);
    install_dxmt(&engine, &build, &typical.preview, Card::Rtx5090);
    leftover_drivers(disk);
}

/// dxmtFromMain, where DXMT has since made its newest release of that main
/// build's commit: CrossOver Preview holds the release's code under the
/// commit's name.
pub(super) fn dxmt_same_code(disk: &Disk) {
    dxmt_from_main(disk);
    disk.main_released.set(true);
}

/// typical with a CrossOver beside its Preview, both given DXMT for the
/// RTX 5090: CrossOver's Wine Cuvee's identity and DXMT's release
/// without Direct3D 12, the Preview the newest main build with it.
pub(super) fn dxmt_d3d12(disk: &Disk) {
    let crossover = shipped_crossover(disk, CROSSOVER);
    let preview = with_earlier_wine(disk, CROSSOVER_PREVIEW);
    let typical = Typical::beside(disk, preview, TYPICAL_BOTTLES);
    disk.sign_vendor_files();
    let engine = disk.engine();
    typical.patch(&engine);
    apply_identity(&engine, &crossover, Card::Rtx5090);
    let release = disk.keep_dxmt(&engine, &Dll::shipped());
    install_dxmt(&engine, &release, &crossover, Card::Rtx5090);
    let main = disk.keep_main_build(&engine, MAIN_BUILD);
    install_dxmt_with(&engine, &main, &typical.preview, Card::Rtx5090, true);
    leftover_drivers(disk);
}

/// typical with two CrossOvers, only one of them patched: CrossOver with
/// its own Wine and Cuvee's GPTK, CrossOver Preview with Cuvee's identity
/// and DXMT, WINELOADER hidden, its launcher apps started with the
/// bottle's variables, in-game videos fixed, ray tracing crashes fixed and
/// multi frame generation on. The bottles both
/// share then tell games something different under each. Games keep up to
/// 5 GB of compiled shaders under CrossOver and 20 GB under the Preview.
pub(super) fn two_crossovers(disk: &Disk) {
    let crossover = shipped_crossover(disk, CROSSOVER);
    let preview = shipped_crossover_with(disk, CROSSOVER_PREVIEW, D3dmetalBuild::V4b4);
    let typical = Typical::beside(disk, preview, TYPICAL_BOTTLES);
    disk.sign_vendor_files();
    // The made-up D3DMetal carries no signature of Apple's to check.
    let engine = disk.engine().with_verifier(Box::new(AcceptApple));
    typical.patch(&engine);
    apply_identity(&engine, &typical.preview, Card::Rtx5090);
    let build = disk.keep_dxmt(&engine, &Dll::shipped());
    install_dxmt(&engine, &build, &typical.preview, Card::Rtx5090);
    hide_wineloader(&engine, &typical.preview);
    start_with_variables(&engine, &typical.preview);
    fill_in_cpu_features(&engine, &typical.preview);
    fix_videos(&engine, &typical.preview);
    keep_more_shaders(&engine, &crossover, ShaderCacheSize::Gb5);
    keep_more_shaders(&engine, &typical.preview, ShaderCacheSize::Gb20);
    fix_ray_tracing(&engine, &typical.preview);
    turn_on_frame_generation(disk, &typical.preview);
    let release = keep_gptk(disk, &engine);
    let record = Record::default();
    engine
        .install_gptk(
            &[(crossover, Card::Rtx4090)],
            None,
            &release,
            &mut AppleCookies::default(),
            &record,
            &CancelToken::new(),
        )
        .unwrap();
    record.done("GPTK into CrossOver");
    leftover_drivers(disk);
}

#[cfg(test)]
mod tests;

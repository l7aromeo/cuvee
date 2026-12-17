//! armBottles: CrossOver Preview runs Arm bottles beside Intel ones and
//! loads D3DMetal in them, as CrossOver 27.0.0.41428 does; CrossOver is
//! 26.3, which has no Arm Wine and so runs none, and its page leaves them
//! out. CrossOver Preview ships DXMT with Arm files and has Cuvee's
//! identity and a DXMT release without them, so its Intel bottles run
//! Cuvee's DXMT while its Arm bottles keep CrossOver's own, which tells
//! games another card. The bottles: an Intel and an Arm one on DXMT, an Arm
//! one on D3DMetal, and one on DXVK, which no component changes, so a
//! runner's page gives it no row. CrossOver Preview's launcher holds the
//! launcher variables' block as Cuvee 0.3.0 wrote it, which knew only the
//! Intel launcher apps' helper. Black in-game videos are fixed for its
//! Intel bottles; its arm64 video decoder is one Cuvee does not know yet.
//! The games of both kinds of its bottles keep up to 10 GB of compiled
//! shaders.

use super::*;
use crate::dxmt::payload::AARCH64_WINDOWS;
use crate::dxmt::payload::testing::write_arm64;
use crate::gptk::install::CROSS_DIR;
use crate::gptk::install::testing::write_cross;
use crate::jobs::DxmtBottles;

/// The bottles, named for their processor and backend.
pub(super) const INTEL_DXMT: &str = "Intel DXMT";
pub(super) const ARM_DXMT: &str = "Arm DXMT";
pub(super) const ARM_D3DMETAL: &str = "Arm D3DMetal";
pub(super) const ARM_DXVK: &str = "Arm DXVK";
/// What CrossOver's DXVK backend writes in a bottle's settings.
const DXVK_ENV: &str = "\"CX_GRAPHICS_BACKEND\" = \"dxvk\"\n";
/// What a bottle's settings name an Arm bottle's processor, as CrossOver
/// writes it.
const ARM_WINE_ARCH: &str = "arm64";

pub(super) fn arm_bottles(disk: &Disk) {
    disk.crossover(&CrossOverSpec {
        name: CROSSOVER,
        version: RELEASE_VERSION,
        wine: RELEASE_WINE,
        known_wine: true,
        gptk: &[(APPLE_GPTK, D3dmetal::Known(D3dmetalBuild::V3))],
        dxmt: Some(Dll::shipped()),
    });
    let preview = shipped_crossover_with(disk, CROSSOVER_PREVIEW, D3dmetalBuild::V4b4);
    disk.arm_wine(&preview, None);
    d3dmetal_in_arm(&preview);
    video_decoder::testing::put_in(&preview, true);
    disk.vendor_dxmt_arm64(&CrossOverAt(&preview).lib().join("dxmt"));
    let intel = disk.crossover_bottle(INTEL_DXMT, &[DXMT_ENV, NVEXT_ENV].concat());
    let arm = disk.crossover_bottle_on(ARM_WINE_ARCH, ARM_DXMT, &[DXMT_ENV, NVEXT_ENV].concat());
    let d3dmetal = disk.crossover_bottle_on(ARM_WINE_ARCH, ARM_D3DMETAL, D3DMETAL_ENV);
    disk.crossover_bottle_on(ARM_WINE_ARCH, ARM_DXVK, DXVK_ENV);
    disk.yaagl_edition(YAAGL_OS, true);
    disk.sign_vendor_files();
    let engine = disk.engine();
    apply_identity(&engine, &preview, Card::Rtx5090);
    for bottle in [&intel, &arm, &d3dmetal] {
        set_bottle_identity(&engine, bottle, Card::Rtx5090);
    }
    let build = disk.keep_dxmt(&engine, &Dll::shipped());
    install_dxmt(&engine, &build, &preview, Card::Rtx5090);
    start_with_variables(&engine, &preview);
    fix_black_videos(&engine, &preview);
    keep_more_shaders(&engine, &preview, ShaderCacheSize::Gb10);
    as_0_3_0_left_it(disk, &preview);
    let record = Record::default();
    engine
        .install_dxmt(
            None,
            &[],
            Some(DxmtBottles {
                source: &preview,
                bottles: &[intel],
            }),
            false,
            &record,
            &CancelToken::new(),
        )
        .unwrap();
    record.done("DXMT into the Intel bottle");
}

/// Puts the launcher variables' block Cuvee 0.3.0 wrote in place of the
/// current one in the launcher of the CrossOver at `app`, whose original
/// is kept, as a launcher 0.3.0 patched reads.
fn as_0_3_0_left_it(disk: &Disk, app: &Path) {
    let launcher = app
        .join(crate::crossover::SHARED_SUPPORT_DIR)
        .join(crate::crossover::LAUNCHER_FILE);
    let edit = &crate::launcher_env::LAUNCHER_EDIT;
    let text = crate::fsx::fs::read_to_string(&launcher).unwrap();
    let current = edit.lines.join("\n");
    assert_eq!(text.matches(&current).count(), 1, "{}", launcher.display());
    disk.write(
        &launcher,
        text.replace(&current, &edit.earlier[0].join("\n"))
            .as_bytes(),
    );
}

/// Makes the CrossOver at `app` load D3DMetal in Arm bottles, as
/// CrossOver 27.0.0.41428 does: its arm64 Wine names GPTK, its GPTK
/// folder holds Arm DLLs, and CrossArchitecture is beside it, all as
/// CodeWeavers ships them.
pub(super) fn d3dmetal_in_arm(app: &Path) {
    crate::testing::arm_wine(app, true);
    let lib = CrossOverAt(app).lib();
    shipped_gptk(&D3dmetal::Known(D3dmetalBuild::V4b4)).write_arm(&lib.join(APPLE_GPTK), false);
    write_cross(&lib.join(CROSS_DIR), Some(foreign_identity()), 1);
}

impl Disk {
    /// The Arm files of a DXMT folder as CrossOver 27 ships them: ARM64
    /// DLLs, its NVAPI an ARM64X build signed by the vendor, and an arm64
    /// winemetal.so.
    fn vendor_dxmt_arm64(&self, dir: &Path) {
        write_arm64(dir);
        let nvapi =
            crate::authenticode::sign_pe(&Dll::arm64x().bytes(), foreign_identity()).unwrap();
        self.write(&dir.join(AARCH64_WINDOWS).join("nvapi64.dll"), &nvapi);
    }
}

#[cfg(test)]
mod tests;

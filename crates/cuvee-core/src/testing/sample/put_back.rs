//! putBack and putBackWaiting: a D3DMetal and a DXMT bottle that took
//! Cuvee's GPTK and DXMT from CrossOver 26.3, whose copies CrossOver then
//! put its own placeholders over when it updated the bottles. In putBack
//! the CrossOver still has Cuvee's builds, so ticking a bottle's row copies
//! them again; in putBackWaiting its own are back, so the row says which
//! Component to tick first.

use super::*;
use crate::gptk::mirror::MIRRORED;

/// The bottles, named for the backend each runs.
const D3DMETAL_BOTTLE: &str = "D3DMetal";
const DXMT_BOTTLE: &str = "DXMT";

pub(super) fn put_back(disk: &Disk) {
    copied_then_put_back(disk, false);
}

pub(super) fn put_back_waiting(disk: &Disk) {
    copied_then_put_back(disk, true);
}

/// CrossOver 26.3 given Cuvee's DXMT, which the DXMT bottle copies; its
/// own put back first when `restored`; then CrossOver's update of both
/// bottles.
fn copied_then_put_back(disk: &Disk, restored: bool) {
    let crossover = disk.crossover(&CrossOverSpec {
        name: CROSSOVER,
        version: RELEASE_VERSION,
        wine: RELEASE_WINE,
        known_wine: true,
        gptk: &[(APPLE_GPTK, D3dmetal::Known(D3dmetalBuild::V3))],
        dxmt: Some(Dll::shipped()),
    });
    let bottles = [
        disk.crossover_bottle(D3DMETAL_BOTTLE, D3DMETAL_ENV),
        disk.crossover_bottle(DXMT_BOTTLE, &format!("{DXMT_ENV}{NVEXT_ENV}")),
    ];
    disk.sign_vendor_files();
    let engine = disk.engine();
    let build = disk.keep_dxmt(&engine, &Dll::shipped());
    let record = Record::default();
    engine
        .install_dxmt(
            Some(&build),
            &[(crossover.clone(), Card::Rtx4090)],
            &bottles[1..],
            false,
            &record,
            &CancelToken::new(),
        )
        .unwrap();
    record.done("DXMT into CrossOver and its DXMT bottle");
    if restored {
        let record = Record::default();
        engine.restore_dxmt(&[crossover], &[], &record).unwrap();
        record.done("CrossOver's own DXMT");
    }
    for bottle in &bottles {
        crossover_update(disk, bottle);
    }
}

/// What CrossOver does to a bottle when it updates it for another Wine:
/// every NVIDIA DLL in its system32 becomes Wine's placeholder again.
fn crossover_update(disk: &Disk, bottle: &Path) {
    for dll in MIRRORED {
        let path = system32(bottle).join(dll);
        if path.exists() {
            disk.write(&path, &placeholder());
        }
    }
}

#[cfg(test)]
mod tests;

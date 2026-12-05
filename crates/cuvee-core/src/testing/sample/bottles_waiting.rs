//! bottlesWaiting: CrossOver 26.3 as it ships, with only its own GPTK and
//! DXMT, and a D3DMetal and a DXMT bottle. No CrossOver has Cuvee's GPTK
//! or DXMT, so neither bottle has a copy to take: each row says which
//! Component to tick first.

use super::*;

/// The bottles, named for the backend each runs.
const D3DMETAL_BOTTLE: &str = "D3DMetal";
const DXMT_BOTTLE: &str = "DXMT";

pub(super) fn bottles_waiting(disk: &Disk) {
    disk.crossover(&CrossOverSpec {
        name: CROSSOVER,
        version: RELEASE_VERSION,
        wine: RELEASE_WINE,
        known_wine: true,
        gptk: &[(APPLE_GPTK, D3dmetal::Known(D3dmetalBuild::V3))],
        dxmt: Some(Dll::shipped()),
    });
    disk.crossover_bottle(D3DMETAL_BOTTLE, D3DMETAL_ENV);
    disk.crossover_bottle(DXMT_BOTTLE, &format!("{DXMT_ENV}{NVEXT_ENV}"));
    disk.sign_vendor_files();
}

#[cfg(test)]
mod tests;

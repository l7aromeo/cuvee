//! The scenarios with no CrossOver: a Mac with nothing installed, and one
//! with Yaagl's editions alone. Both still run the two drivers a removed
//! CrossOver left behind, as the developer Mac does.

use super::*;

/// Nothing installed.
pub(super) fn empty(disk: &Disk) {
    leftover_drivers(disk);
}

/// Three Yaagl editions: one running DXMT with Cuvee's identity, one
/// running DXMT without a DXMT folder in its Wine, one running D3DMetal.
pub(super) fn yaagl_only(disk: &Disk) {
    let patched = disk.yaagl_edition(YAAGL_OS, true);
    let without = disk.yaagl_edition(YAAGL_HSR, true);
    std::fs::remove_dir_all(without.join("dxmt")).unwrap();
    disk.yaagl_edition(YAAGL_ZZZ, false);
    disk.sign_vendor_files();
    apply_identity(&disk.engine(), &patched, Card::Rtx4090);
    leftover_drivers(disk);
}

#[cfg(test)]
mod tests;

//! dxmtUnlisted: CrossOver 26.3 holding a DXMT commit build Cuvee
//! installed, which DXMT's listing no longer has. Its Build picker starts
//! on "Choose a build", since the build it holds is not among those it
//! offers. It holds Direct3D 12, which commit builds carry, so the line
//! under the picker says how to change it.

use super::*;

/// The commit whose build the CrossOver holds: the newest of the main
/// builds GitHub listed, which it lists no longer.
const COMMIT: &str = "f0f9000c3a41d2be97f0e8a6d1c5b4a3e2f10987";

pub(super) fn dxmt_unlisted(disk: &Disk) {
    let crossover = disk.crossover(&CrossOverSpec {
        name: CROSSOVER,
        version: RELEASE_VERSION,
        wine: RELEASE_WINE,
        known_wine: true,
        gptk: &[(APPLE_GPTK, D3dmetal::Known(D3dmetalBuild::V3))],
        dxmt: Some(Dll::shipped()),
    });
    disk.sign_vendor_files();
    let engine = disk.engine();
    let build = keep_commit_build(disk, &engine);
    let record = Record::default();
    engine
        .install_dxmt(
            Some(&build),
            &[(crossover.clone(), Card::Rtx4090)],
            &[],
            true,
            &record,
            &CancelToken::new(),
        )
        .unwrap();
    record.done(&format!("DXMT into {}", crossover.display()));
    disk.unlist(COMMIT);
}

/// COMMIT's build, its NVAPI as DXMT ships it, kept in Downloads by
/// `engine` as an install that downloaded it keeps it.
fn keep_commit_build(disk: &Disk, engine: &Engine) -> DxmtBuild {
    let (x86_64, x86) = disk.commit_archives();
    let &row = DXMT_MAIN_BUILDS
        .iter()
        .find(|(sha, ..)| *sha == COMMIT)
        .unwrap();
    let build = DxmtBuild::Commit(main_build(row, &x86_64, &x86));
    engine.keep_dxmt(&build, &[x86_64, x86]).unwrap();
    build
}

#[cfg(test)]
mod tests;

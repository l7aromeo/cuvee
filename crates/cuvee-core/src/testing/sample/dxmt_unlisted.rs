//! dxmtUnlisted: CrossOver 26.3 holding a DXMT commit build Cuvee
//! installed, which DXMT's listing no longer has. Its Build picker starts
//! on "Choose a build", since the build it holds is not among those it
//! offers. It holds Direct3D 12, which commit builds carry, so the line
//! under the picker says how to change it.

use super::*;
use crate::github::{DxmtCommitBuild, RunArtifact};

/// The commit whose build the CrossOver holds: the newest of the main
/// builds GitHub listed, which it lists no longer.
const COMMIT: &str = "f0f9000c3a41d2be97f0e8a6d1c5b4a3e2f10987";
/// When DXMT's own copy of each artifact expires: 90 days after the run.
const ARTIFACT_EXPIRES: &str = "2027-01-31T06:58:10Z";
/// The folder an artifact's zip holds, as meson installs it.
const ARTIFACT_ROOT: &str = "install";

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
    let x86_64 = artifact_zip(disk, "x86_64", |root| {
        write_64(root, true);
        disk.write(
            &root.join(X86_64_WINDOWS).join("nvapi64.dll"),
            &Dll::shipped().bytes(),
        );
        disk.write(&root.join(X86_64_UNIX).join("winemetal.so"), &winemetal());
    });
    let x86 = artifact_zip(disk, "x86", write_32);
    std::fs::remove_dir_all(&disk.scratch).unwrap();
    let &(sha, title, date, run_id) = DXMT_MAIN_BUILDS
        .iter()
        .find(|(sha, ..)| *sha == COMMIT)
        .unwrap();
    let build = DxmtBuild::Commit(DxmtCommitBuild {
        sha: sha.into(),
        title: title.into(),
        date: date.into(),
        run_id,
        x86_64: listed(&x86_64),
        x86: listed(&x86),
    });
    engine.keep_dxmt(&build, &[x86_64, x86]).unwrap();
    build
}

/// One half of a commit build as DXMT's CI uploads it: a zip of meson's
/// install folder, which `tree` fills.
fn artifact_zip(disk: &Disk, half: &str, tree: impl FnOnce(&Path)) -> Vec<u8> {
    let dir = disk.scratch.join(half);
    let root = dir.join(ARTIFACT_ROOT);
    std::fs::create_dir_all(&root).unwrap();
    tree(&root);
    let zip = dir.join(format!("{half}.zip"));
    let status = Command::new("/usr/bin/ditto")
        .arg("-c")
        .arg("-k")
        .arg(&root)
        .arg(&zip)
        .status()
        .unwrap();
    assert!(status.success(), "ditto packed no zip");
    std::fs::read(zip).unwrap()
}

/// How the listing writes an artifact the mirror holds as `zip`.
fn listed(zip: &[u8]) -> RunArtifact {
    RunArtifact {
        size: zip.len() as u64,
        sha256: digest::sha256_hex(zip),
        expired: false,
        expires: ARTIFACT_EXPIRES.into(),
    }
}

#[cfg(test)]
mod tests;

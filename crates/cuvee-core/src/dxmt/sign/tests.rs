//! Signing made-up builds with throwaway chains and a stand-in signer.

use std::path::{Path, PathBuf};

use super::*;
use crate::authenticode::SignatureState;
use crate::dxmt::payload::testing::{write_32, write_64, write_arm64};
use crate::patch::testing::FakeSigner;
use crate::signing::testing::{foreign_identity, identity};
use crate::testing::tempdir;

struct Build {
    _dir: tempfile::TempDir,
    payload: DxmtPayload,
}

fn build(d3d12: bool) -> Build {
    let dir = tempdir();
    let source = dir.path().join("source");
    write_64(&source, d3d12);
    write_32(&source);
    let payload = DxmtPayload::gather(&[&source], &dir.path().join("gathered"), "v0.80").unwrap();
    Build { _dir: dir, payload }
}

fn state(path: &Path) -> SignatureState {
    authenticode::pe_signature(&fs::read(path).unwrap(), identity().root()).unwrap()
}

fn label(build: &Build, path: &Path) -> String {
    path.strip_prefix(build.payload.root())
        .unwrap()
        .display()
        .to_string()
}

/// A signer whose check always fails.
struct Unverified;

impl Signer for Unverified {
    fn sign(&self, _: &Path, _: Option<&str>) -> Result<(), String> {
        Ok(())
    }

    fn verify(&self, _: &Path) -> Result<(), String> {
        Err("code does not match its signature".into())
    }
}

#[test]
fn unsigned_dlls_are_signed_with_cuvee_s_chain_and_the_library_ad_hoc() {
    let build = build(true);
    let signer = FakeSigner::default();
    sign(&build.payload, identity(), &signer).unwrap();
    let dlls = build.payload.dlls();
    // Five 64-bit DLLs and d3d12.dll, four 32-bit ones, and NVAPI for
    // each runner kind and card.
    assert_eq!(dlls.len(), 10 + 2 * 4);
    for dll in &dlls {
        assert_eq!(state(dll), SignatureState::Ours, "{}", dll.display());
    }
    assert_eq!(*signer.identifiers.lock().unwrap(), vec![None]);
    assert_eq!(
        *signer.contents.lock().unwrap(),
        vec![fs::read(&build.payload.unix_libs()[0]).unwrap()]
    );
}

#[test]
fn a_dll_already_signed_is_left_as_it_is() {
    let build = build(false);
    let dlls: Vec<PathBuf> = build.payload.dlls();
    let theirs = &dlls[0];
    let ours = &dlls[1];
    for (path, by) in [(theirs, foreign_identity()), (ours, identity())] {
        let signed = authenticode::sign_pe(&fs::read(path).unwrap(), by).unwrap();
        fs::write(path, signed).unwrap();
    }
    let before = [fs::read(theirs).unwrap(), fs::read(ours).unwrap()];
    sign(&build.payload, identity(), &FakeSigner::default()).unwrap();
    assert_eq!(fs::read(theirs).unwrap(), before[0]);
    assert_eq!(fs::read(ours).unwrap(), before[1]);
    assert_eq!(state(theirs), SignatureState::Others);
}

#[test]
fn a_signature_of_cuvee_s_that_does_not_hold_refuses_the_build() {
    let build = build(false);
    let dll = build.payload.dlls()[2].clone();
    let mut signed = authenticode::sign_pe(&fs::read(&dll).unwrap(), identity()).unwrap();
    signed[0x300] ^= 1;
    fs::write(&dll, signed).unwrap();
    let signer = FakeSigner::default();
    let error = sign(&build.payload, identity(), &signer).unwrap_err();
    assert!(
        matches!(&error, DxmtError::BrokenSignature { file, .. } if *file == label(&build, &dll)),
        "{error:?}"
    );
    assert!(signer.contents.lock().unwrap().is_empty());
}

#[test]
fn a_dll_that_cannot_be_read_as_pe_is_named() {
    let build = build(false);
    let dll = build.payload.dlls()[3].clone();
    fs::write(&dll, b"MZ but nothing else").unwrap();
    let error = sign(&build.payload, identity(), &FakeSigner::default()).unwrap_err();
    assert!(
        matches!(&error, DxmtError::WrongFile { file, .. } if *file == label(&build, &dll)),
        "{error:?}"
    );
}

#[test]
fn a_library_that_cannot_be_signed_or_checked_refuses_the_build() {
    let build = build(false);
    let lib = label(&build, &build.payload.unix_libs()[0]);
    let failing = FakeSigner {
        fail: true,
        ..FakeSigner::default()
    };
    assert_eq!(
        sign(&build.payload, identity(), &failing).unwrap_err(),
        DxmtError::Signing {
            file: lib.clone(),
            why: "signing refused".into(),
        }
    );
    assert_eq!(
        sign(&build.payload, identity(), &Unverified).unwrap_err(),
        DxmtError::Signing {
            file: lib,
            why: "code does not match its signature".into(),
        }
    );
}

#[test]
fn a_dll_that_cannot_be_written_back_is_named() {
    use std::os::unix::fs::PermissionsExt;
    let build = build(false);
    let dll = build.payload.dlls()[0].clone();
    fs::set_permissions(&dll, fs::Permissions::from_mode(0o444)).unwrap();
    let error = sign(&build.payload, identity(), &FakeSigner::default()).unwrap_err();
    assert!(
        matches!(&error, DxmtError::Io { path, .. } if *path == dll.display().to_string()),
        "{error:?}"
    );
}

#[test]
fn an_arm64_half_is_signed_with_the_x86_one() {
    let dir = tempdir();
    let source = dir.path().join("source");
    write_64(&source, false);
    write_32(&source);
    write_arm64(&source);
    let payload = DxmtPayload::gather(&[&source], &dir.path().join("gathered"), "v0.81").unwrap();
    let signer = FakeSigner::default();
    sign(&payload, identity(), &signer).unwrap();
    let arm64: Vec<PathBuf> = payload
        .dlls()
        .into_iter()
        .filter(|dll| dll.to_string_lossy().contains("aarch64-windows"))
        .collect();
    // Five arm64 DLLs, and NVAPI for each runner kind and card.
    assert_eq!(arm64.len(), 5 + 2 * 4);
    for dll in &arm64 {
        assert_eq!(state(dll), SignatureState::Ours, "{}", dll.display());
    }
    let libs: Vec<Vec<u8>> = payload
        .unix_libs()
        .iter()
        .map(|lib| fs::read(lib).unwrap())
        .collect();
    assert_eq!(libs.len(), 2);
    assert_eq!(*signer.contents.lock().unwrap(), libs);
}

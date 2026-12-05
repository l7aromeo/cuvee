//! Made-up DXMT builds in temporary folders: byte-built DLLs with Wine's
//! mark and a stand-in winemetal.so. No file of DXMT's is used.

use std::path::Path;

use super::*;
use crate::authenticode::testing::{FILE_ALIGNMENT, PE_HEADER, pe};
use crate::dxmt::NvapiIdentity;
use crate::testing::tempdir;

/// Where the made-up DLLs put their PE header, leaving room for Wine's
/// mark after the DOS header, as Wine's builtin DLLs do.
const MARKED_HEADER: usize = 0x80;

/// A DLL for `machine` carrying Wine's builtin mark.
pub(crate) fn builtin_dll(machine: u16) -> Vec<u8> {
    let mut data = pe(machine, 2, 0);
    // The headers fit in the first file-aligned block either way.
    data.copy_within(
        PE_HEADER..PE_HEADER + (FILE_ALIGNMENT - MARKED_HEADER),
        MARKED_HEADER,
    );
    data[PE_HEADER..MARKED_HEADER].fill(0);
    data[PE_POINTER_AT..PE_POINTER_AT + 4].copy_from_slice(&(MARKED_HEADER as u32).to_le_bytes());
    data[BUILTIN_MARK_AT..BUILTIN_MARK_AT + BUILTIN_MARK.len()].copy_from_slice(BUILTIN_MARK);
    data
}

/// A stand-in for winemetal.so: a 64-bit Intel Mach-O header and filler.
pub(crate) fn unix_lib() -> Vec<u8> {
    let mut data = vec![0; 64];
    data[..4].copy_from_slice(&MH_MAGIC_64.to_le_bytes());
    data[4..8].copy_from_slice(&CPU_TYPE_X86_64.to_le_bytes());
    data.extend(b"winemetal");
    data
}

fn write(path: &Path, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

/// The 64-bit half of a build under `dir`: DLLs and winemetal.so.
pub(crate) fn write_64(dir: &Path, d3d12: bool) {
    for name in DLLS_64 {
        write(&dir.join(X86_64_WINDOWS).join(name), &builtin_dll(AMD64));
    }
    if d3d12 {
        write(&dir.join(X86_64_WINDOWS).join(D3D12), &builtin_dll(AMD64));
    }
    write(&dir.join(X86_64_UNIX).join(UNIX_LIB), &unix_lib());
}

/// The 32-bit half of a build under `dir`.
pub(crate) fn write_32(dir: &Path) {
    for name in DLLS_32 {
        write(&dir.join(I386_WINDOWS).join(name), &builtin_dll(I386));
    }
}

/// A release as its archive unpacks: everything under `v0.80/`, with
/// files Cuvee does not install beside it.
pub(crate) fn write_release(dir: &Path) {
    let top = dir.join("v0.80");
    write_64(&top, false);
    write_32(&top);
    write(
        &top.join(X86_64_WINDOWS).join("d3d11.dll.a"),
        b"import library",
    );
    write(&top.join("README.md"), b"not installed");
}

struct Build {
    dir: tempfile::TempDir,
}

impl Build {
    fn new() -> Build {
        Build { dir: tempdir() }
    }

    fn source(&self, name: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn gathered(&self) -> PathBuf {
        self.dir.path().join("gathered")
    }

    fn gather(&self, sources: &[&Path]) -> Result<DxmtPayload, DxmtError> {
        DxmtPayload::gather(sources, &self.gathered(), "v0.80")
    }
}

/// Every file under `dir`, relative, sorted.
fn listing(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                out.push(path.strip_prefix(root).unwrap().display().to_string());
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

fn expected(d3d12: bool) -> Vec<String> {
    let mut out: Vec<String> = DLLS_64
        .iter()
        .filter(|&&name| name != NVAPI)
        .chain(d3d12.then_some(&D3D12))
        .map(|name| format!("{X86_64_WINDOWS}/{name}"))
        .chain(DLLS_32.iter().map(|name| format!("{I386_WINDOWS}/{name}")))
        .chain([format!("{X86_64_UNIX}/{UNIX_LIB}")])
        .chain(["crossover", "yaagl"].into_iter().flat_map(|kind| {
            ["rtx4090", "rtx5090", "rtx4070", "rtx4080"]
                .map(|card| format!("{NVAPI_DIR}/{kind}/{card}/{NVAPI}"))
        }))
        .collect();
    out.sort();
    out
}

#[test]
fn a_release_s_files_are_gathered_and_nothing_else() {
    let build = Build::new();
    let release = build.source("release");
    write_release(&release);
    let payload = build.gather(&[&release]).unwrap();
    assert_eq!(payload.root(), build.gathered());
    assert_eq!(payload.build(), "v0.80");
    assert!(!payload.has_d3d12());
    assert_eq!(listing(payload.root()), expected(false));
    assert_eq!(fs::read(payload.unix_lib()).unwrap(), unix_lib());
    // NVAPI once per runner kind and card instead of in x86_64-windows.
    assert_eq!(
        payload.dlls().len(),
        DLLS_64.len() - 1 + DLLS_32.len() + RunnerKind::ALL.len() * Card::ALL.len()
    );
    assert!(payload.dlls().iter().all(|dll| dll.is_file()));
    let mode = fs::metadata(payload.root()).unwrap().permissions();
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777,
        0o700
    );
}

#[test]
fn a_commit_s_two_artifacts_make_one_build_with_d3d12() {
    let build = Build::new();
    let x86_64 = build.source("x86_64");
    let x86 = build.source("x86");
    write_64(&x86_64, true);
    write_32(&x86);
    let payload = build.gather(&[&x86_64, &x86]).unwrap();
    assert!(payload.has_d3d12());
    assert_eq!(listing(payload.root()), expected(true));
    assert!(
        payload
            .dlls()
            .contains(&payload.root().join("x86_64-windows/d3d12.dll"))
    );
}

#[test]
fn a_missing_folder_or_file_is_named() {
    let build = Build::new();
    let half = build.source("half");
    write_64(&half, false);
    assert_eq!(
        build.gather(&[&half]).unwrap_err(),
        DxmtError::Missing {
            file: "i386-windows/".into()
        }
    );
    for (folder, name) in [
        (X86_64_WINDOWS, "nvngx.dll"),
        (I386_WINDOWS, "winemetal.dll"),
        (X86_64_UNIX, UNIX_LIB),
    ] {
        let build = Build::new();
        let release = build.source("release");
        write_release(&release);
        fs::remove_file(release.join("v0.80").join(folder).join(name)).unwrap();
        assert_eq!(
            build.gather(&[&release]).unwrap_err(),
            DxmtError::Missing {
                file: format!("{folder}/{name}")
            }
        );
        assert!(!build.gathered().exists());
    }
}

#[test]
fn a_folder_found_twice_or_too_deep_is_refused() {
    let build = Build::new();
    let release = build.source("release");
    write_release(&release);
    write_32(&release);
    assert_eq!(
        build.gather(&[&release]).unwrap_err(),
        DxmtError::Ambiguous {
            folder: I386_WINDOWS.into()
        }
    );
    let build = Build::new();
    let x86_64 = build.source("x86_64");
    let x86 = build.source("x86");
    write_64(&x86_64, false);
    write_32(&x86);
    write_32(&x86_64);
    assert_eq!(
        build.gather(&[&x86_64, &x86]).unwrap_err(),
        DxmtError::Ambiguous {
            folder: I386_WINDOWS.into()
        }
    );
    let build = Build::new();
    let deep = build.source("deep");
    write_release(&deep.join("one"));
    assert_eq!(
        build.gather(&[&deep]).unwrap_err(),
        DxmtError::Missing {
            file: "x86_64-windows/".into()
        }
    );
}

#[test]
fn a_file_that_is_not_dxmt_s_is_refused_with_why() {
    let mut unmarked = builtin_dll(AMD64);
    unmarked[BUILTIN_MARK_AT] = b'w';
    let mut not_pe = builtin_dll(AMD64);
    not_pe[MARKED_HEADER] = b'X';
    let mut far_pointer = builtin_dll(AMD64);
    far_pointer[PE_POINTER_AT..PE_POINTER_AT + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    let mut no_mz = builtin_dll(AMD64);
    no_mz[0] = b'Z';
    let mut arm_lib = unix_lib();
    arm_lib[4..8].copy_from_slice(&0x0100_000cu32.to_le_bytes());
    let mut thin_lib = unix_lib();
    thin_lib[..4].copy_from_slice(&0xfeed_faceu32.to_le_bytes());
    let not_dll = "it is not a Windows DLL";
    let not_lib = "it is not a 64-bit Intel Mach-O library";
    for (file, data, why) in [
        (
            "x86_64-windows/dxgi.dll",
            builtin_dll(I386),
            "it is built for another processor",
        ),
        (
            "i386-windows/dxgi.dll",
            builtin_dll(AMD64),
            "it is built for another processor",
        ),
        (
            "x86_64-windows/d3d11.dll",
            unmarked,
            "it lacks Wine's builtin mark, so Wine would not load it as DXMT's",
        ),
        ("x86_64-windows/d3d11.dll", not_pe, not_dll),
        ("x86_64-windows/d3d11.dll", far_pointer, not_dll),
        ("x86_64-windows/d3d11.dll", no_mz, not_dll),
        ("x86_64-windows/d3d11.dll", b"MZ".to_vec(), not_dll),
        ("x86_64-windows/d3d12.dll", Vec::new(), not_dll),
        ("x86_64-unix/winemetal.so", arm_lib, not_lib),
        ("x86_64-unix/winemetal.so", thin_lib, not_lib),
        ("x86_64-unix/winemetal.so", vec![0xcf, 0xfa], not_lib),
    ] {
        let build = Build::new();
        let release = build.source("release");
        write_release(&release);
        write(&release.join("v0.80").join(file), &data);
        assert_eq!(
            build.gather(&[&release]).unwrap_err(),
            DxmtError::WrongFile {
                file: file.into(),
                why: why.into(),
            },
            "{file}"
        );
        assert!(!build.gathered().exists());
    }
}

#[test]
fn a_link_in_place_of_a_file_or_folder_is_not_followed() {
    let build = Build::new();
    let release = build.source("release");
    write_release(&release);
    let dll = release.join("v0.80/x86_64-windows/dxgi.dll");
    let elsewhere = build.source("elsewhere").join("dxgi.dll");
    fs::rename(&dll, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &dll).unwrap();
    assert_eq!(
        build.gather(&[&release]).unwrap_err(),
        DxmtError::Missing {
            file: "x86_64-windows/dxgi.dll".into()
        }
    );
    let build = Build::new();
    let release = build.source("release");
    let real = build.source("real");
    write_release(&real);
    std::os::unix::fs::symlink(real.join("v0.80"), release.join("v0.80")).unwrap();
    assert_eq!(
        build.gather(&[&release]).unwrap_err(),
        DxmtError::Missing {
            file: "x86_64-windows/".into()
        }
    );
}

#[test]
fn a_gathered_build_is_never_written_over() {
    let build = Build::new();
    let release = build.source("release");
    write_release(&release);
    fs::create_dir(build.gathered()).unwrap();
    assert!(matches!(
        build.gather(&[&release]).unwrap_err(),
        DxmtError::Io { path, .. } if path == build.gathered().display().to_string()
    ));
    assert!(listing(&build.gathered()).is_empty());
}

#[test]
fn a_source_that_cannot_be_read_is_named() {
    let build = Build::new();
    let gone = build.dir.path().join("gone");
    assert!(matches!(
        build.gather(&[&gone]).unwrap_err(),
        DxmtError::Io { path, .. } if path == gone.display().to_string()
    ));
}

/// A release whose `nvapi64.dll` is `nvapi`.
fn release_with_nvapi(build: &Build, nvapi: &[u8]) -> DxmtPayload {
    let release = build.source("release");
    write_release(&release);
    write(
        &release.join("v0.80").join(X86_64_WINDOWS).join(NVAPI),
        nvapi,
    );
    build.gather(&[&release]).unwrap()
}

/// What the NVAPI `payload` keeps for `runner` and `card` tells that
/// runner, read from the file as the engine reads an installed one.
fn told(payload: &DxmtPayload, runner: RunnerKind, card: Card) -> NvapiIdentity {
    let written = fs::read(payload.nvapi_dll(runner, card)).unwrap();
    nvapi::tells(&written, runner.identities())
}

#[test]
fn dxmt_s_nvapi_is_kept_once_per_runner_kind_and_card_at_its_identity() {
    let build = Build::new();
    let shipped = crate::dxmt::nvapi::tests::pe::Dll::shipped().bytes();
    let payload = release_with_nvapi(&build, &shipped);
    for runner in RunnerKind::ALL {
        for card in Card::ALL {
            assert_eq!(
                told(&payload, runner, card),
                NvapiIdentity::Patched { card }
            );
            assert_eq!(
                fs::read(payload.nvapi_dll(runner, card)).unwrap(),
                nvapi::patch(&shipped, runner.identity(card)).unwrap()
            );
        }
    }
    assert_ne!(
        fs::read(payload.nvapi_dll(RunnerKind::CrossOver, Card::Rtx4090)).unwrap(),
        shipped
    );
    // DXMT already answers as Yaagl's RTX 4090.
    assert_eq!(
        fs::read(payload.nvapi_dll(RunnerKind::Yaagl, Card::Rtx4090)).unwrap(),
        shipped
    );
    assert_ne!(
        fs::read(payload.nvapi_dll(RunnerKind::Yaagl, Card::Rtx5090)).unwrap(),
        shipped
    );
    assert!(!payload.root().join(X86_64_WINDOWS).join(NVAPI).exists());
    assert_eq!(listing(payload.root()), expected(false));
}

#[test]
fn an_nvapi_one_runner_kind_cannot_take_is_kept_as_shipped_for_that_kind_only() {
    use crate::dxmt::nvapi::tests::pe::{Dll, RDATA};
    // A second string that reads as CrossOver's branch: CrossOver's patch
    // finds its branch twice, while Yaagl keeps DXMT's own branch.
    let mut dll = Dll::shipped();
    dll.put(RDATA, 32, b"r999_99\0");
    let shipped = dll.bytes();
    let build = Build::new();
    let payload = release_with_nvapi(&build, &shipped);
    for card in Card::ALL {
        assert_eq!(
            fs::read(payload.nvapi_dll(RunnerKind::CrossOver, card)).unwrap(),
            shipped
        );
        assert_eq!(
            told(&payload, RunnerKind::CrossOver, card),
            NvapiIdentity::AsShipped {
                why: "its branch is found 2 times".into()
            }
        );
        assert_eq!(
            fs::read(payload.nvapi_dll(RunnerKind::Yaagl, card)).unwrap(),
            nvapi::patch(&shipped, RunnerKind::Yaagl.identity(card)).unwrap()
        );
        assert_eq!(
            told(&payload, RunnerKind::Yaagl, card),
            NvapiIdentity::Patched { card }
        );
    }
}

#[test]
fn an_nvapi_cuvee_cannot_patch_is_kept_as_shipped_for_every_runner_with_why() {
    let build = Build::new();
    let payload = release_with_nvapi(&build, &builtin_dll(AMD64));
    for runner in RunnerKind::ALL {
        for card in Card::ALL {
            assert_eq!(
                told(&payload, runner, card),
                NvapiIdentity::AsShipped {
                    why: "its card name is not there".into()
                }
            );
            assert_eq!(
                fs::read(payload.nvapi_dll(runner, card)).unwrap(),
                builtin_dll(AMD64)
            );
        }
    }
}

#[test]
fn an_nvapi_that_names_no_card_is_kept_as_shipped_as_telling_no_card() {
    use crate::dxmt::nvapi::tests::pe::{ARCH_INFO, Dll, FULL_NAME, TEXT};
    let mut dll = Dll::shipped();
    dll.put(
        TEXT,
        ARCH_INFO.start,
        &[0xcc; (ARCH_INFO.end - ARCH_INFO.start) as usize],
    );
    dll.put(
        TEXT,
        FULL_NAME.start,
        &[0xcc; (FULL_NAME.end - FULL_NAME.start) as usize],
    );
    let shipped = dll.bytes();
    let build = Build::new();
    let payload = release_with_nvapi(&build, &shipped);
    for runner in RunnerKind::ALL {
        for card in Card::ALL {
            assert_eq!(told(&payload, runner, card), NvapiIdentity::NoCard);
            assert_eq!(fs::read(payload.nvapi_dll(runner, card)).unwrap(), shipped);
        }
    }
}

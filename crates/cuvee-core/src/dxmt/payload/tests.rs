//! Gathering made-up DXMT builds in temporary folders.

use std::path::Path;

use super::testing::{
    MARKED_HEADER, arm64_unix_lib, builtin_dll, unix_lib, write, write_32, write_64, write_arm64,
    write_release,
};
use super::*;
use crate::authenticode::testing::{FILE_ALIGNMENT, PE_HEADER, pe};
use crate::dxmt::NvapiIdentity;
use crate::testing::tempdir;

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

/// What a gathered build holds, with `d3d12.dll` in the halves `d3d12`
/// names and its arm64 half when `arm64`.
fn expected(d3d12: &[Arch], arm64: bool) -> Vec<String> {
    let dlls = |folder: &str| -> Vec<String> {
        DLLS_64
            .iter()
            .filter(|&&name| name != NVAPI)
            .map(|name| format!("{folder}/{name}"))
            .collect()
    };
    let mut windows = vec![X86_64_WINDOWS];
    let mut out: Vec<String> = dlls(X86_64_WINDOWS)
        .into_iter()
        .chain(
            d3d12
                .iter()
                .map(|&arch| format!("{}/{D3D12}", windows_folder(arch))),
        )
        .chain(DLLS_32.iter().map(|name| format!("{I386_WINDOWS}/{name}")))
        .chain([format!("{X86_64_UNIX}/{UNIX_LIB}")])
        .collect();
    if arm64 {
        out.extend(dlls(AARCH64_WINDOWS));
        out.push(format!("{AARCH64_UNIX}/{UNIX_LIB}"));
        windows.push(AARCH64_WINDOWS);
    }
    for arch in windows {
        for kind in ["crossover", "yaagl"] {
            for card in ["rtx4090", "rtx5090", "rtx4070", "rtx4080"] {
                out.push(format!("{NVAPI_DIR}/{arch}/{kind}/{card}/{NVAPI}"));
            }
        }
    }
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
    assert!(!payload.has_arm64());
    assert_eq!(listing(payload.root()), expected(&[], false));
    assert_eq!(fs::read(&payload.unix_libs()[0]).unwrap(), unix_lib());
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

/// From v0.81 a release also holds ARM64 builds, which CrossOver 27's
/// arm64 bottles load.
#[test]
fn a_release_s_arm64_builds_are_gathered_beside_its_x86_ones() {
    let build = Build::new();
    let release = build.source("release");
    write_release(&release);
    let top = release.join("v0.80");
    write_arm64(&top);
    let payload = build.gather(&[&release]).unwrap();
    assert!(payload.has_arm64());
    assert!(!payload.has_d3d12());
    assert_eq!(listing(payload.root()), expected(&[], true));
    let libs: Vec<Vec<u8>> = payload
        .unix_libs()
        .iter()
        .map(|lib| fs::read(lib).unwrap())
        .collect();
    assert_eq!(libs, [unix_lib(), arm64_unix_lib()]);
    let copies = RunnerKind::ALL.len() * Card::ALL.len();
    assert_eq!(
        payload.dlls().len(),
        2 * (DLLS_64.len() - 1 + copies) + DLLS_32.len()
    );
    assert!(payload.dlls().iter().all(|dll| dll.is_file()));
}

/// A commit's arm64 artifact unpacks into a source of its own.
#[test]
fn a_commit_s_arm64_artifact_joins_its_x86_ones() {
    let build = Build::new();
    let x86_64 = build.source("x86_64");
    let x86 = build.source("x86");
    let arm64 = build.source("arm64");
    write_64(&x86_64, true);
    write_32(&x86);
    write_arm64(&arm64);
    let payload = build.gather(&[&x86_64, &x86, &arm64]).unwrap();
    assert!(payload.has_arm64());
    assert!(payload.has_d3d12_for(Arch::Intel));
    assert!(!payload.has_d3d12_for(Arch::Arm));
    assert_eq!(listing(payload.root()), expected(&[Arch::Intel], true));
}

/// Direct3D 12 is optional in each half on its own: an arm64 build with
/// d3d12.dll brings it, whether or not the x86_64 one does.
#[test]
fn an_arm64_half_s_d3d12_is_gathered_on_its_own() {
    for x86_d3d12 in [false, true] {
        let build = Build::new();
        let x86_64 = build.source("x86_64");
        let x86 = build.source("x86");
        let arm64 = build.source("arm64");
        write_64(&x86_64, x86_d3d12);
        write_32(&x86);
        write_arm64(&arm64);
        write(
            &arm64.join(AARCH64_WINDOWS).join(D3D12),
            &builtin_dll(ARM64),
        );
        let payload = build.gather(&[&x86_64, &x86, &arm64]).unwrap();
        assert!(payload.has_d3d12());
        assert!(payload.has_d3d12_for(Arch::Arm));
        assert_eq!(payload.has_d3d12_for(Arch::Intel), x86_d3d12);
        let d3d12: Vec<Arch> = Arch::ALL
            .into_iter()
            .filter(|&arch| arch == Arch::Arm || x86_d3d12)
            .collect();
        assert_eq!(listing(payload.root()), expected(&d3d12, true));
        assert!(
            payload
                .dlls()
                .contains(&payload.root().join("aarch64-windows/d3d12.dll"))
        );
    }
    // An arm64 d3d12.dll is checked like the others.
    let build = Build::new();
    let release = build.source("release");
    write_release(&release);
    write_arm64(&release.join("v0.80"));
    write(
        &release.join("v0.80/aarch64-windows/d3d12.dll"),
        &builtin_dll(AMD64),
    );
    assert_eq!(
        build.gather(&[&release]).unwrap_err(),
        DxmtError::WrongFile {
            file: "aarch64-windows/d3d12.dll".into(),
            why: "it is built for another processor".into(),
        }
    );
}

#[test]
fn a_build_with_half_its_arm64_folders_is_refused() {
    for (gone, kept) in [
        (AARCH64_UNIX, AARCH64_WINDOWS),
        (AARCH64_WINDOWS, AARCH64_UNIX),
    ] {
        let build = Build::new();
        let release = build.source("release");
        write_release(&release);
        let top = release.join("v0.80");
        write_arm64(&top);
        fs::remove_dir_all(top.join(gone)).unwrap();
        assert_eq!(
            build.gather(&[&release]).unwrap_err(),
            DxmtError::Missing {
                file: format!("{gone}/")
            },
            "with {kept} alone"
        );
        assert!(!build.gathered().exists());
    }
}

#[test]
fn an_arm64_file_that_is_not_dxmt_s_is_refused_with_why() {
    for (file, data, why) in [
        (
            "aarch64-windows/dxgi.dll",
            builtin_dll(AMD64),
            "it is built for another processor",
        ),
        (
            "x86_64-windows/dxgi.dll",
            builtin_dll(ARM64),
            "it is built for another processor",
        ),
        (
            "aarch64-unix/winemetal.so",
            unix_lib(),
            "it is not a 64-bit arm64 Mach-O library",
        ),
        (
            "x86_64-unix/winemetal.so",
            arm64_unix_lib(),
            "it is not a 64-bit Intel Mach-O library",
        ),
    ] {
        let build = Build::new();
        let release = build.source("release");
        write_release(&release);
        write_arm64(&release.join("v0.80"));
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
    // A missing arm64 file is named like any other.
    let build = Build::new();
    let release = build.source("release");
    write_release(&release);
    write_arm64(&release.join("v0.80"));
    fs::remove_file(release.join("v0.80/aarch64-windows/nvngx.dll")).unwrap();
    assert_eq!(
        build.gather(&[&release]).unwrap_err(),
        DxmtError::Missing {
            file: "aarch64-windows/nvngx.dll".into()
        }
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
    assert_eq!(listing(payload.root()), expected(&[Arch::Intel], false));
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
    let written = fs::read(payload.nvapi_dll(Arch::Intel, runner, card)).unwrap();
    nvapi::tells(&written, runner.identities())
}

#[test]
fn dxmt_s_nvapi_is_kept_once_per_runner_kind_and_card_at_its_identity() {
    let build = Build::new();
    let shipped = crate::dxmt::nvapi::testing::Dll::shipped().bytes();
    let payload = release_with_nvapi(&build, &shipped);
    for runner in RunnerKind::ALL {
        for card in Card::ALL {
            assert_eq!(
                told(&payload, runner, card),
                NvapiIdentity::Patched { card }
            );
            assert_eq!(
                fs::read(payload.nvapi_dll(Arch::Intel, runner, card)).unwrap(),
                nvapi::patch(&shipped, runner.identity(card)).unwrap()
            );
            assert_eq!(payload.nvapi_why(Arch::Intel, runner, card), None);
        }
    }
    assert_ne!(
        fs::read(payload.nvapi_dll(Arch::Intel, RunnerKind::CrossOver, Card::Rtx4090)).unwrap(),
        shipped
    );
    // DXMT already answers as Yaagl's RTX 4090.
    assert_eq!(
        fs::read(payload.nvapi_dll(Arch::Intel, RunnerKind::Yaagl, Card::Rtx4090)).unwrap(),
        shipped
    );
    assert_ne!(
        fs::read(payload.nvapi_dll(Arch::Intel, RunnerKind::Yaagl, Card::Rtx5090)).unwrap(),
        shipped
    );
    assert!(!payload.root().join(X86_64_WINDOWS).join(NVAPI).exists());
    assert_eq!(listing(payload.root()), expected(&[], false));
}

#[test]
fn an_nvapi_one_runner_kind_cannot_take_is_kept_as_shipped_for_that_kind_only() {
    use crate::dxmt::nvapi::testing::{Dll, RDATA};
    // A second string that reads as CrossOver's branch: CrossOver's patch
    // finds its branch twice, while Yaagl keeps DXMT's own branch.
    let mut dll = Dll::shipped();
    dll.put(RDATA, 32, b"r999_99\0");
    let shipped = dll.bytes();
    let build = Build::new();
    let payload = release_with_nvapi(&build, &shipped);
    for card in Card::ALL {
        assert_eq!(
            fs::read(payload.nvapi_dll(Arch::Intel, RunnerKind::CrossOver, card)).unwrap(),
            shipped
        );
        assert_eq!(
            told(&payload, RunnerKind::CrossOver, card),
            NvapiIdentity::AsShipped {
                why: "its branch is found 2 times".into()
            }
        );
        assert_eq!(
            payload.nvapi_why(Arch::Intel, RunnerKind::CrossOver, card),
            Some("its branch is found 2 times")
        );
        assert_eq!(
            payload.nvapi_why(Arch::Intel, RunnerKind::Yaagl, card),
            None
        );
        assert_eq!(
            fs::read(payload.nvapi_dll(Arch::Intel, RunnerKind::Yaagl, card)).unwrap(),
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
                fs::read(payload.nvapi_dll(Arch::Intel, runner, card)).unwrap(),
                builtin_dll(AMD64)
            );
            assert_eq!(
                payload.nvapi_why(Arch::Intel, runner, card),
                Some("its card name is not there")
            );
        }
    }
}

#[test]
fn a_card_dxmt_does_not_answer_keeps_why_though_dxmt_answers_another() {
    use crate::dxmt::nvapi::testing::{Dll, NAME_COPY_AT, RDATA};
    // "RTX 5090" in .rdata too: Yaagl's RTX 4090 is what DXMT answers,
    // while its RTX 5090 name would be found twice.
    let mut dll = Dll::shipped();
    dll.put(RDATA, NAME_COPY_AT, b"RTX 5090");
    let build = Build::new();
    let payload = release_with_nvapi(&build, &dll.bytes());
    assert_eq!(
        payload.nvapi_why(Arch::Intel, RunnerKind::Yaagl, Card::Rtx4090),
        None
    );
    assert_eq!(
        payload.nvapi_why(Arch::Intel, RunnerKind::Yaagl, Card::Rtx5090),
        Some("its card name is found 2 times")
    );
}

#[test]
fn a_signed_nvapi_is_kept_as_shipped_with_why_though_its_places_are_found() {
    use crate::dxmt::nvapi::testing::Dll;
    let mut dll = Dll::shipped();
    dll.signed = true;
    let shipped = dll.bytes();
    let build = Build::new();
    let payload = release_with_nvapi(&build, &shipped);
    assert_eq!(
        payload.nvapi_why(Arch::Intel, RunnerKind::CrossOver, Card::Rtx5090),
        Some("it is signed, and a change would break its signature")
    );
    assert_eq!(
        told(&payload, RunnerKind::CrossOver, Card::Rtx5090),
        NvapiIdentity::AsShipped {
            why: "it answers as DXMT ships it".into()
        }
    );
    // DXMT already answers as Yaagl's RTX 4090, so nothing needed writing.
    assert_eq!(
        payload.nvapi_why(Arch::Intel, RunnerKind::Yaagl, Card::Rtx4090),
        None
    );
}

#[test]
fn an_nvapi_that_names_no_card_is_kept_as_shipped_as_telling_no_card() {
    use crate::dxmt::nvapi::testing::Dll;
    let shipped = Dll::names_no_card().bytes();
    let build = Build::new();
    let payload = release_with_nvapi(&build, &shipped);
    for runner in RunnerKind::ALL {
        for card in Card::ALL {
            assert_eq!(told(&payload, runner, card), NvapiIdentity::NoCard);
            assert_eq!(
                fs::read(payload.nvapi_dll(Arch::Intel, runner, card)).unwrap(),
                shipped
            );
            assert_eq!(payload.nvapi_why(Arch::Intel, runner, card), None);
        }
    }
}

#[test]
fn a_made_up_builtin_dll_moves_only_its_headers() {
    let plain = pe(AMD64, 2, 0);
    let marked = builtin_dll(AMD64);
    assert_eq!(marked.len(), plain.len());
    let headers = FILE_ALIGNMENT - MARKED_HEADER;
    assert_eq!(
        marked[MARKED_HEADER..FILE_ALIGNMENT],
        plain[PE_HEADER..PE_HEADER + headers]
    );
    assert_eq!(marked[FILE_ALIGNMENT..], plain[FILE_ALIGNMENT..]);
}

#[test]
fn dxmt_s_arm64_nvapi_is_kept_once_per_runner_kind_and_card_at_its_identity() {
    let build = Build::new();
    let release = build.source("release");
    write_release(&release);
    let top = release.join("v0.80");
    write_arm64(&top);
    let shipped = crate::dxmt::nvapi::testing::Dll::arm64x().bytes();
    write(&top.join(AARCH64_WINDOWS).join(NVAPI), &shipped);
    // The x86_64 one is not a build Cuvee can tell.
    let payload = build.gather(&[&release]).unwrap();
    for runner in RunnerKind::ALL {
        for card in Card::ALL {
            let written = fs::read(payload.nvapi_dll(Arch::Arm, runner, card)).unwrap();
            assert_eq!(
                written,
                nvapi::patch(&shipped, runner.identity(card)).unwrap()
            );
            assert_eq!(
                nvapi::tells(&written, runner.identities()),
                NvapiIdentity::Patched { card }
            );
            assert_eq!(payload.nvapi_why(Arch::Arm, runner, card), None);
            assert!(payload.nvapi_why(Arch::Intel, runner, card).is_some());
        }
    }
    assert!(!payload.root().join(AARCH64_WINDOWS).join(NVAPI).exists());
}

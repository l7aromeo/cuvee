//! Recognising a DXMT build: the files Cuvee installs, found in the
//! unpacked archive or artifacts, checked to be what DXMT ships, and
//! gathered in one layout whatever the archive's.
//!
//! The rules, each tested in `payload::tests`:
//!
//! 1. Each of the three x86 folders is found exactly once: at the top of an
//!    unpacked source, or one folder down (a release's `v0.80/`). The two
//!    arm64 folders, `aarch64-windows` and `aarch64-unix`, are found so
//!    too, or not at all: a build with one and not the other is refused
//!    whole, and a build with neither is an x86 build.
//! 2. Every file the layout lists is there; `d3d12.dll` alone is optional,
//!    in each 64-bit Windows folder on its own.
//! 3. Each DLL is a PE for its folder's processor and carries Wine's
//!    builtin mark, so CrossOver loads it from its own DLL folder.
//!    `winemetal.so` is a 64-bit Mach-O for its folder's processor.
//! 4. Only those files are gathered; nothing else in the archive is kept.
//! 5. `nvapi64.dll` is kept once per processor, runner kind and card, under
//!    `nvapi64/<windows folder>/<kind>/<card>/` and never in the build's
//!    Windows folders, patched to that kind's identity for the card when
//!    `nvapi::patch` can and as shipped otherwise. The reason a copy is as
//!    shipped is kept with the build, unless the file names no card, which
//!    leaves nothing to tell. So an install takes the copy for its runner
//!    and card, and the folders it copies whole hold none.

use crate::fsx::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use super::error::{DxmtError, io_at};
use super::nvapi::{self, NvapiIdentity};
use crate::identity::Card;
use crate::macho::{CPU_TYPE_ARM64, CPU_TYPE_X86_64, MH_MAGIC_64, read_u32};
use crate::runner::{Arch, RunnerKind};

/// The folders a DXMT build installs, as meson names them.
pub(crate) const X86_64_WINDOWS: &str = "x86_64-windows";
pub(crate) const I386_WINDOWS: &str = "i386-windows";
pub(crate) const X86_64_UNIX: &str = "x86_64-unix";
pub(crate) const AARCH64_WINDOWS: &str = "aarch64-windows";
pub(crate) const AARCH64_UNIX: &str = "aarch64-unix";
/// DXMT's NVAPI, which tells a card and so is kept once per runner kind
/// and card.
const NVAPI: &str = "nvapi64.dll";
/// The folder holding those copies, one folder per kind and in it one per
/// card.
const NVAPI_DIR: &str = "nvapi64";
/// The 64-bit DLLs every build has.
const DLLS_64: [&str; 6] = [
    "d3d10core.dll",
    "d3d11.dll",
    "dxgi.dll",
    NVAPI,
    "nvngx.dll",
    "winemetal.dll",
];
/// The 32-bit DLLs; DXMT builds no 32-bit NVAPI or NGX.
const DLLS_32: [&str; 4] = ["d3d10core.dll", "d3d11.dll", "dxgi.dll", "winemetal.dll"];
/// Built only by the CI's clang job, with Direct3D 12 turned on.
const D3D12: &str = "d3d12.dll";
/// The 64-bit half of winemetal that runs on macOS.
const UNIX_LIB: &str = "winemetal.so";
/// Wine's mark on a builtin DLL: this text, with its terminator, right
/// after the 64-byte DOS header. Wine loads a marked file from its own DLL
/// folders, which is where CrossOver keeps DXMT.
const BUILTIN_MARK: &[u8; 17] = b"Wine builtin DLL\0";
const BUILTIN_MARK_AT: usize = 0x40;
/// Where a PE file stores the offset of its header, and that header's
/// signature; the machine field follows the signature.
const PE_POINTER_AT: usize = 0x3c;
const PE_SIGNATURE: &[u8; 4] = b"PE\0\0";
/// `IMAGE_FILE_MACHINE_AMD64`, `IMAGE_FILE_MACHINE_I386` and
/// `IMAGE_FILE_MACHINE_ARM64`; an ARM64X image has the last.
const AMD64: u16 = 0x8664;
const I386: u16 = 0x014c;
const ARM64: u16 = 0xAA64;
/// The gathered build is this user's alone.
const PRIVATE: u32 = 0o700;

/// A recognised DXMT build in Cuvee's layout: `x86_64-windows`,
/// `i386-windows` and `x86_64-unix` under one folder, and
/// `aarch64-windows` and `aarch64-unix` when it has an arm64 half.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DxmtPayload {
    root: PathBuf,
    build: String,
    /// The processors whose half has Direct3D 12.
    d3d12: Vec<Arch>,
    arm64: bool,
    /// Why the NVAPI kept for a processor, runner kind and card does not
    /// tell the card, for each copy kept as shipped although it names one.
    nvapi_why: Vec<(Arch, RunnerKind, Card, String)>,
}

impl DxmtPayload {
    /// Finds the build's files under `sources`, the folders its archives
    /// were unpacked into, checks them and copies them into `into`, which
    /// must not exist yet. `build` names the build as people read it: a
    /// release's tag or a commit's short id.
    pub(crate) fn gather(
        sources: &[&Path],
        into: &Path,
        build: &str,
    ) -> Result<DxmtPayload, DxmtError> {
        let x86_64 = folder(sources, X86_64_WINDOWS)?;
        let i386 = folder(sources, I386_WINDOWS)?;
        let unix = folder(sources, X86_64_UNIX)?;
        let arm64 = match (
            maybe_folder(sources, AARCH64_WINDOWS)?,
            maybe_folder(sources, AARCH64_UNIX)?,
        ) {
            (Some(windows), Some(unix)) => Some((windows, unix)),
            (None, None) => None,
            (Some(_), None) => return Err(missing_folder(AARCH64_UNIX)),
            (None, Some(_)) => return Err(missing_folder(AARCH64_WINDOWS)),
        };
        let mut picked: Vec<(PathBuf, &str, &str, Kind)> = Vec::new();
        for name in DLLS_64 {
            picked.push((x86_64.join(name), X86_64_WINDOWS, name, Kind::Dll(AMD64)));
        }
        let mut d3d12 = Vec::new();
        if is_file(&x86_64.join(D3D12)) {
            picked.push((x86_64.join(D3D12), X86_64_WINDOWS, D3D12, Kind::Dll(AMD64)));
            d3d12.push(Arch::Intel);
        }
        for name in DLLS_32 {
            picked.push((i386.join(name), I386_WINDOWS, name, Kind::Dll(I386)));
        }
        picked.push((
            unix.join(UNIX_LIB),
            X86_64_UNIX,
            UNIX_LIB,
            Kind::MachO(CPU_TYPE_X86_64),
        ));
        let mut windows = vec![(Arch::Intel, x86_64)];
        let mut folders = vec![X86_64_WINDOWS, I386_WINDOWS, X86_64_UNIX];
        if let Some((arm64_windows, arm64_unix)) = &arm64 {
            for name in DLLS_64 {
                picked.push((
                    arm64_windows.join(name),
                    AARCH64_WINDOWS,
                    name,
                    Kind::Dll(ARM64),
                ));
            }
            if is_file(&arm64_windows.join(D3D12)) {
                picked.push((
                    arm64_windows.join(D3D12),
                    AARCH64_WINDOWS,
                    D3D12,
                    Kind::Dll(ARM64),
                ));
                d3d12.push(Arch::Arm);
            }
            picked.push((
                arm64_unix.join(UNIX_LIB),
                AARCH64_UNIX,
                UNIX_LIB,
                Kind::MachO(CPU_TYPE_ARM64),
            ));
            windows.push((Arch::Arm, arm64_windows.clone()));
            folders.extend([AARCH64_WINDOWS, AARCH64_UNIX]);
        }

        for (path, folder, name, kind) in &picked {
            let label = format!("{folder}/{name}");
            if !is_file(path) {
                return Err(DxmtError::Missing { file: label });
            }
            let data = fs::read(path).map_err(io_at(path))?;
            kind.check(&data)
                .map_err(|why| DxmtError::WrongFile { file: label, why })?;
        }
        fs::create_dir_with(into, |b| b.mode(PRIVATE)).map_err(io_at(into))?;
        for folder in &folders {
            let dir = into.join(folder);
            fs::create_dir_with(&dir, |b| b.mode(PRIVATE)).map_err(io_at(&dir))?;
        }
        for (path, folder, name, _) in &picked {
            if *name == NVAPI {
                continue;
            }
            let to = into.join(folder).join(name);
            fs::copy(path, &to).map_err(io_at(&to))?;
        }
        let nvapi_dir = into.join(NVAPI_DIR);
        fs::create_dir_with(&nvapi_dir, |b| b.mode(PRIVATE)).map_err(io_at(&nvapi_dir))?;
        let mut nvapi_why = Vec::new();
        for (arch, folder) in windows {
            nvapi_why.extend(nvapi_copies(&folder.join(NVAPI), into, arch)?);
        }
        Ok(DxmtPayload {
            root: into.to_path_buf(),
            build: build.to_owned(),
            d3d12,
            arm64: arm64.is_some(),
            nvapi_why,
        })
    }

    /// The folder holding the build's three folders.
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// The build as people read it: a release's tag, such as `v0.80`, or a
    /// commit's short id.
    pub(crate) fn build(&self) -> &str {
        &self.build
    }

    /// Whether any half of the build has Direct3D 12.
    pub(crate) fn has_d3d12(&self) -> bool {
        !self.d3d12.is_empty()
    }

    /// Whether `arch`'s half of the build has Direct3D 12.
    pub(crate) fn has_d3d12_for(&self, arch: Arch) -> bool {
        self.d3d12.contains(&arch)
    }

    /// Whether the build has an arm64 half, for Arm bottles.
    pub(crate) fn has_arm64(&self) -> bool {
        self.arm64
    }

    /// The processors the build has a half for, Intel first.
    fn arches(&self) -> Vec<Arch> {
        Arch::ALL
            .into_iter()
            .filter(|&arch| arch == Arch::Intel || self.arm64)
            .collect()
    }

    /// The `nvapi64.dll` to install for `arch` bottles of runners of
    /// `runner`'s kind made to report `card`.
    pub(crate) fn nvapi_dll(&self, arch: Arch, runner: RunnerKind, card: Card) -> PathBuf {
        nvapi_dll(&self.root, arch, runner, card)
    }

    /// Why the NVAPI for `arch` bottles of runners of `runner`'s kind could
    /// not be made to report `card`; `None` when it reports it, or names no
    /// card at all.
    pub(crate) fn nvapi_why(&self, arch: Arch, runner: RunnerKind, card: Card) -> Option<&str> {
        self.nvapi_why
            .iter()
            .find(|(of, kind, picked, _)| (*of, *kind, *picked) == (arch, runner, card))
            .map(|(_, _, _, why)| why.as_str())
    }

    /// Every DLL of the build, each processor's and runner kind's NVAPI
    /// included.
    pub(crate) fn dlls(&self) -> Vec<PathBuf> {
        let built = |folder: &str| -> Vec<PathBuf> {
            DLLS_64
                .iter()
                .filter(|&&name| name != NVAPI)
                .map(|name| self.root.join(folder).join(name))
                .collect()
        };
        let mut dlls = built(X86_64_WINDOWS);
        dlls.extend(
            self.d3d12
                .iter()
                .map(|&arch| self.root.join(windows_folder(arch)).join(D3D12)),
        );
        dlls.extend(
            DLLS_32
                .iter()
                .map(|name| self.root.join(I386_WINDOWS).join(name)),
        );
        if self.arm64 {
            dlls.extend(built(AARCH64_WINDOWS));
        }
        for arch in self.arches() {
            for runner in RunnerKind::ALL {
                dlls.extend(Card::ALL.map(|card| self.nvapi_dll(arch, runner, card)));
            }
        }
        dlls
    }

    /// The build's `winemetal.so` for each processor, Intel first.
    pub(crate) fn unix_libs(&self) -> Vec<PathBuf> {
        self.arches()
            .into_iter()
            .map(|arch| self.root.join(unix_folder(arch)).join(UNIX_LIB))
            .collect()
    }
}

/// Keeps the NVAPI at `shipped` once per runner kind and card for `arch`
/// under `into`; returns why each copy that names a card could not be
/// patched. Each copy's kind and card folders are made as they are
/// needed. A copy Cuvee cannot patch, or one that names no card, is kept
/// as DXMT ships it. What each tells is read from the file it installs
/// (`install::view`); only why a copy could not be patched is kept here,
/// since signing the copies changes what a later patch says.
fn nvapi_copies(
    shipped: &Path,
    into: &Path,
    arch: Arch,
) -> Result<Vec<(Arch, RunnerKind, Card, String)>, DxmtError> {
    let data = fs::read(shipped).map_err(io_at(shipped))?;
    let mut why_not = Vec::new();
    for runner in RunnerKind::ALL {
        let shipped_tells = nvapi::tells(&data, runner.identities());
        for card in Card::ALL {
            let copy = match nvapi::patch(&data, runner.identity(card)) {
                Ok(copy) => copy,
                Err(why) => {
                    // Nothing needed writing when DXMT already answers as
                    // the card, or names none.
                    match shipped_tells {
                        NvapiIdentity::Patched { card: told } if told == card => {}
                        NvapiIdentity::NoCard => {}
                        _ => why_not.push((arch, runner, card, why)),
                    }
                    data.clone()
                }
            };
            let to = nvapi_dll(into, arch, runner, card);
            if let Some(dir) = to.parent() {
                fs::create_dir_with(dir, |b| b.mode(PRIVATE).recursive(true))
                    .map_err(io_at(dir))?;
            }
            fs::write(&to, copy).map_err(io_at(&to))?;
        }
    }
    Ok(why_not)
}

/// The build's folder of 64-bit Windows DLLs for `arch`.
pub(crate) fn windows_folder(arch: Arch) -> &'static str {
    match arch {
        Arch::Intel => X86_64_WINDOWS,
        Arch::Arm => AARCH64_WINDOWS,
    }
}

/// The build's folder of macOS libraries for `arch`.
pub(crate) fn unix_folder(arch: Arch) -> &'static str {
    match arch {
        Arch::Intel => X86_64_UNIX,
        Arch::Arm => AARCH64_UNIX,
    }
}

/// Where a build under `root` keeps the NVAPI for `arch`, `runner`'s kind
/// and `card`.
fn nvapi_dll(root: &Path, arch: Arch, runner: RunnerKind, card: Card) -> PathBuf {
    root.join(NVAPI_DIR)
        .join(windows_folder(arch))
        .join(runner_folder(runner))
        .join(card_folder(card))
        .join(NVAPI)
}

fn card_folder(card: Card) -> &'static str {
    match card {
        Card::Rtx4090 => "rtx4090",
        Card::Rtx5090 => "rtx5090",
        Card::Rtx4070 => "rtx4070",
        Card::Rtx4080 => "rtx4080",
    }
}

fn runner_folder(runner: RunnerKind) -> &'static str {
    match runner {
        RunnerKind::CrossOver => "crossover",
        RunnerKind::Yaagl => "yaagl",
    }
}

/// What a file must be.
#[derive(Debug, Clone, Copy)]
enum Kind {
    /// A Wine builtin DLL for this machine.
    Dll(u16),
    /// A 64-bit Mach-O for this CPU type.
    MachO(u32),
}

impl Kind {
    fn check(self, data: &[u8]) -> Result<(), String> {
        match self {
            Kind::Dll(machine) => {
                let header = read_u32(data, PE_POINTER_AT)
                    .and_then(|at| usize::try_from(at).ok())
                    .filter(|&at| {
                        data.starts_with(b"MZ") && data.get(at..at + 4) == Some(PE_SIGNATURE)
                    })
                    .ok_or("it is not a Windows DLL")?;
                let found = data
                    .get(header + 4..header + 6)
                    .and_then(|bytes| <[u8; 2]>::try_from(bytes).ok())
                    .map(u16::from_le_bytes)
                    .ok_or("it is not a Windows DLL")?;
                if found != machine {
                    return Err("it is built for another processor".into());
                }
                if data.get(BUILTIN_MARK_AT..BUILTIN_MARK_AT + BUILTIN_MARK.len())
                    != Some(BUILTIN_MARK.as_slice())
                {
                    return Err(
                        "it lacks Wine's builtin mark, so Wine would not load it as DXMT's".into(),
                    );
                }
                Ok(())
            }
            Kind::MachO(cpu) => {
                if read_u32(data, 0) == Some(MH_MAGIC_64) && read_u32(data, 4) == Some(cpu) {
                    Ok(())
                } else if cpu == CPU_TYPE_ARM64 {
                    Err("it is not a 64-bit arm64 Mach-O library".into())
                } else {
                    Err("it is not a 64-bit Intel Mach-O library".into())
                }
            }
        }
    }
}

/// The one `name` folder at the top of a source or one folder down.
fn folder(sources: &[&Path], name: &str) -> Result<PathBuf, DxmtError> {
    maybe_folder(sources, name)?.ok_or_else(|| missing_folder(name))
}

/// Why a build without the `name` folder is refused.
fn missing_folder(name: &str) -> DxmtError {
    DxmtError::Missing {
        file: format!("{name}/"),
    }
}

/// The one `name` folder at the top of a source or one folder down, or
/// `None` when no source has it.
fn maybe_folder(sources: &[&Path], name: &str) -> Result<Option<PathBuf>, DxmtError> {
    let mut found = Vec::new();
    for source in sources {
        let top = source.join(name);
        if is_dir(&top) {
            found.push(top);
        }
        for entry in fs::read_dir(source).map_err(io_at(source))? {
            let child = entry.map_err(io_at(source))?.path();
            // Through plain folders only: a link here would lead outside.
            let below = child.join(name);
            if is_dir(&child) && is_dir(&below) {
                found.push(below);
            }
        }
    }
    match found.len() {
        0 => Ok(None),
        1 => Ok(Some(found.remove(0))),
        _ => Err(DxmtError::Ambiguous {
            folder: name.into(),
        }),
    }
}

/// A plain file, not through a link.
fn is_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file())
}

/// A plain folder, not through a link.
fn is_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_dir())
}

/// Made-up DXMT builds, for tests and the sample disks.
#[cfg(any(test, feature = "test-support"))]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test support: a panic is the test's failure"
)]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "some parts serve only core's own tests")
)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;

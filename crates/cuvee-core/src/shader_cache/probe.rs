//! What this Mac says about its shader cache: whether the limit is found
//! in Metal's code, for Intel and for Arm programs, and how much space is
//! free. Nothing here compares a macOS version, and nothing is kept between
//! two reads: a macOS update may move the limit at any time.

use std::cell::OnceCell;
use std::path::{Path, PathBuf};

use crate::fsx;
use crate::runner::Arch;

/// The folder macOS keeps each user's compiled shaders below, on the
/// volume whose free space they fill.
const CACHES: &str = "/private/var/folders";
/// What the check program exits with when it looked and found no limit,
/// having printed why. It exits with 0 when it found it.
const NOT_FOUND: i32 = 1;

/// Why a copy of Cuvee without the check program cannot tell.
const NO_PROGRAM: &str = "the program that looks for the shader limit is not in this copy of Cuvee";

/// Whether Metal's limit can be raised in programs of one kind. Each
/// reason is a clause.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Limit {
    Found,
    NotFound(String),
    NotChecked(String),
}

/// What tells it: this Mac, or a sample disk.
pub(crate) trait Probe: Send + Sync {
    fn limit(&self, arch: Arch) -> Limit;
    /// Bytes free where the compiled shaders are kept.
    fn free_bytes(&self) -> Option<u64>;
}

/// One read's answers, each asked for when it is first needed and once.
pub(crate) struct Limits<'a> {
    probe: &'a dyn Probe,
    intel: OnceCell<Limit>,
    arm: OnceCell<Limit>,
}

impl<'a> Limits<'a> {
    pub(crate) fn new(probe: &'a dyn Probe) -> Limits<'a> {
        Limits {
            probe,
            intel: OnceCell::new(),
            arm: OnceCell::new(),
        }
    }

    pub(crate) fn of(&self, arch: Arch) -> Limit {
        match arch {
            Arch::Intel => &self.intel,
            Arch::Arm => &self.arm,
        }
        .get_or_init(|| self.probe.limit(arch))
        .clone()
    }
}

/// This Mac, asked through the app's check program.
#[derive(Debug, Default)]
pub(crate) struct ThisMac {
    /// `cuvee-metal-check` in the app, when it holds one.
    pub program: Option<PathBuf>,
}

impl Probe for ThisMac {
    fn limit(&self, arch: Arch) -> Limit {
        match &self.program {
            Some(program) if program.exists() => ask(program, arch),
            _ => Limit::NotChecked(NO_PROGRAM.into()),
        }
    }

    fn free_bytes(&self) -> Option<u64> {
        free(Path::new(CACHES))
    }
}

/// Bytes free on the volume `path` is on.
fn free(path: &Path) -> Option<u64> {
    let stat = rustix::fs::statvfs(path).ok()?;
    Some(stat.f_bavail.saturating_mul(stat.f_frsize))
}

/// Runs `program` as `arch`'s code and reads its answer. On a Mac without
/// Rosetta the Intel half does not start, and says nothing.
fn ask(program: &Path, arch: Arch) -> Limit {
    let ran = match fsx::metal_check(program, arch).and_then(fsx::Program::output) {
        Ok(ran) => ran,
        Err(e) => return Limit::NotChecked(format!("looking for the shader limit failed: {e}")),
    };
    let said = String::from_utf8_lossy(&ran.stdout).trim().to_owned();
    match ran.status.code() {
        Some(0) => Limit::Found,
        Some(NOT_FOUND) if !said.is_empty() => Limit::NotFound(said),
        _ => Limit::NotChecked(format!(
            "the program that looks for the shader limit did not run as {} code",
            match arch {
                Arch::Intel => "Intel",
                Arch::Arm => "Arm",
            }
        )),
    }
}

mod sample;

pub(crate) use sample::Declared;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use sample::testing as sample_testing;

#[cfg(test)]
mod tests;

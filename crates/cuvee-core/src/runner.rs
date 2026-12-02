//! Runners as the app shows them: everything about one runner in one value,
//! with the identity chosen by its kind.

use std::fs;
use std::path::{Path, PathBuf};

use crate::bottle::Backend;
use crate::error::Blocker;
use crate::gptk::{DllSignature, GptkKind, GptkSource};
use crate::identity::GpuIdentity;
use crate::report::Report;

/// The kinds of runner the engine knows. Bottles belong to a kind's family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunnerKind {
    CrossOver,
    Yaagl,
}

impl RunnerKind {
    /// Every kind, for what is prepared once per kind.
    pub const ALL: [RunnerKind; 2] = [RunnerKind::CrossOver, RunnerKind::Yaagl];

    /// The identity runners of this kind are made to report.
    pub fn identity(self) -> &'static GpuIdentity {
        match self {
            RunnerKind::CrossOver => &GpuIdentity::CROSSOVER,
            RunnerKind::Yaagl => &GpuIdentity::YAAGL,
        }
    }
}

/// One GPTK folder of a runner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GptkView {
    pub dir: PathBuf,
    pub d3dmetal_version: Option<String>,
    /// D3DMetal's NVAPI identity; Unsupported for D3DMetal builds the engine
    /// has no sites for (the reason says so).
    pub identity: Report,
    /// Whether this is the folder Cuvee installs GPTK into.
    pub kind: GptkKind,
    pub source: GptkSource,
    /// Whether CrossOver's own GPTK is kept for this version, so restore can
    /// put it back.
    pub original_kept: bool,
    /// Whose signature each Windows DLL carries.
    pub dlls: Vec<DllSignature>,
}

/// Everything the window shows about one runner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Runner {
    pub kind: RunnerKind,
    pub name: String,
    pub path: PathBuf,
    /// The runner's own version (CrossOver's CFBundleVersion); `None` where
    /// the runner states none.
    pub version: Option<String>,
    /// Wine's version from its build id, as `wine --version` prints it
    /// without the `wine-` prefix and build suffix; `None` when the build id
    /// cannot be read unambiguously.
    pub wine_version: Option<String>,
    /// The runner's own identity files: Wine's libraries, and for Yaagl
    /// also dxmt.conf and DXMT's NVIDIA mode.
    pub wine: Report,
    pub gptk: Vec<GptkView>,
    pub dxmt_present: bool,
    /// The backend the runner runs every game with, where the runner
    /// chooses one: Yaagl's launcher does, per Wine build. Only under DXMT
    /// do games see the identity in DXGI and NVAPI; under another backend
    /// they see it in Wine alone. `None` for CrossOver, whose bottles each
    /// choose (see [`crate::Bottle::backend`]), and when the launcher's
    /// choice cannot be read unambiguously.
    pub render_backend: Option<Backend>,
    /// Reasons a job on this runner would be refused right now.
    pub blockers: Vec<Blocker>,
}

/// Prefix of Wine's build id, which ntdll.so carries as a string and
/// returns from wine_get_build_id.
const BUILD_ID_PREFIX: &[u8] = b"wine-";

/// Wine's version from the build id in `<unix dir>/ntdll.so`, such as
/// `11.21` from `wine-11.21-8943-gabe093fc436`. Only a build id that occurs
/// with one version is trusted.
pub(crate) fn wine_version(wine_unix_dir: &Path) -> Option<String> {
    let data = fs::read(wine_unix_dir.join("ntdll.so")).ok()?;
    let mut found: Vec<String> = Vec::new();
    for (at, _) in data
        .windows(BUILD_ID_PREFIX.len())
        .enumerate()
        .filter(|(_, w)| *w == BUILD_ID_PREFIX)
    {
        let rest = &data[at + BUILD_ID_PREFIX.len()..];
        let len = rest
            .iter()
            .position(|&b| !(b.is_ascii_digit() || b == b'.'))
            .unwrap_or(rest.len());
        let version = String::from_utf8_lossy(&rest[..len])
            .trim_end_matches('.')
            .to_owned();
        let looks_like_version =
            version.split('.').count() >= 2 && version.split('.').all(|p| !p.is_empty());
        if looks_like_version && !found.contains(&version) {
            found.push(version);
        }
    }
    match found.as_slice() {
        [version] => Some(version.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ntdll(content: &[u8]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("ntdll.so"), content).unwrap();
        dir
    }

    #[test]
    fn version_comes_from_the_build_id() {
        let dir = ntdll(b"\0\0wine-11.21-8943-gabe093fc436\0wine-%s\0");
        assert_eq!(wine_version(dir.path()).as_deref(), Some("11.21"));
        let dir = ntdll(b"xx\0wine-11.8\0");
        assert_eq!(wine_version(dir.path()).as_deref(), Some("11.8"));
    }

    #[test]
    fn a_number_without_a_dot_is_no_version() {
        let dir = ntdll(b"wine-1\0wine-11.8-1-gabc\0");
        assert_eq!(wine_version(dir.path()).as_deref(), Some("11.8"));
    }

    #[test]
    fn two_different_versions_or_none_give_no_answer() {
        assert_eq!(wine_version(ntdll(b"wine-11.8\0wine-10.0\0").path()), None);
        assert_eq!(wine_version(ntdll(b"wine-staging\0").path()), None);
        assert_eq!(wine_version(tempfile::tempdir().unwrap().path()), None);
    }

    #[test]
    fn each_kind_has_its_identity() {
        assert_eq!(RunnerKind::CrossOver.identity().device_id, 0x2B85);
        assert_eq!(RunnerKind::Yaagl.identity().device_id, 0x2684);
    }
}

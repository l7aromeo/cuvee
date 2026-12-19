//! Runners as the app shows them: everything about one runner in one value,
//! with the identity chosen by its kind.

use crate::fsx::fs;
use std::path::{Path, PathBuf};

use crate::bottle::Backend;
use crate::error::Blocker;
use crate::frame_generation::FrameGenerationView;
use crate::gptk::{DllSignature, GptkKind, GptkSource};
use crate::identity::{
    CROSSOVER_EARLIER, CROSSOVER_IDENTITIES, Card, EarlierIdentity, GpuIdentity, YAAGL_IDENTITIES,
};
use crate::ray_tracing::RayTracingView;
use crate::reach::Reaches;
use crate::report::Report;
use crate::shader_cache::ShaderCacheView;

/// What a bottle runs Windows programs as. An Intel bottle runs x86_64
/// Wine, and 32-bit programs on its i386 side. An Arm bottle runs arm64
/// Wine, CrossOver 27's, whose x86 programs run through its emulator on
/// the ARM64X DLLs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    Intel,
    Arm,
}

impl Arch {
    /// Every one, Intel first.
    pub const ALL: [Arch; 2] = [Arch::Intel, Arch::Arm];
}

/// The kinds of runner the engine knows. Bottles belong to a kind's family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunnerKind {
    CrossOver,
    Yaagl,
}

impl RunnerKind {
    /// Every kind, for what is prepared once per kind.
    pub const ALL: [RunnerKind; 2] = [RunnerKind::CrossOver, RunnerKind::Yaagl];

    /// The identity runners of this kind report as `card`.
    pub fn identity(self, card: Card) -> &'static GpuIdentity {
        &self.identities()[card.index()]
    }

    /// This kind's identity for every card, in the order of [`Card::ALL`].
    pub fn identities(self) -> &'static [GpuIdentity; 4] {
        match self {
            RunnerKind::CrossOver => &CROSSOVER_IDENTITIES,
            RunnerKind::Yaagl => &YAAGL_IDENTITIES,
        }
    }

    /// The forms a file patched to `identity` may hold instead: what
    /// earlier tools wrote, and this kind's other cards, so moving a runner
    /// to another card patches a file the engine knows.
    pub(crate) fn earlier(self, identity: &GpuIdentity) -> Vec<EarlierIdentity> {
        let tools: &[EarlierIdentity] = match self {
            RunnerKind::CrossOver => CROSSOVER_EARLIER,
            RunnerKind::Yaagl => &[],
        };
        tools
            .iter()
            .cloned()
            .chain(self.earlier_own(identity))
            .collect()
    }

    /// The card the identities earlier tools wrote into this kind's Wine
    /// name, when they all name the same card Cuvee offers. A file holding
    /// one of them does not say which, so with tools naming different
    /// cards none is known.
    pub(crate) fn earlier_card(self) -> Option<Card> {
        match self {
            RunnerKind::CrossOver => card_named_by(CROSSOVER_EARLIER),
            RunnerKind::Yaagl => None,
        }
    }

    /// This kind's other cards, as forms a file patched to `identity` may
    /// hold: for a build no earlier tool is known to have patched.
    pub(crate) fn earlier_own(self, identity: &GpuIdentity) -> Vec<EarlierIdentity> {
        self.identities()
            .iter()
            .filter(|other| *other != identity)
            .map(|other| EarlierIdentity {
                identity: other.clone(),
                untouched: &[],
            })
            .collect()
    }
}

/// The card every identity of `tools` names, when they name one card
/// Cuvee offers.
fn card_named_by(tools: &[EarlierIdentity]) -> Option<Card> {
    let first = tools.first()?.card()?;
    tools
        .iter()
        .all(|tool| tool.card() == Some(first))
        .then_some(first)
}

/// One GPTK folder of a runner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GptkView {
    pub dir: PathBuf,
    pub d3dmetal_version: Option<String>,
    /// D3DMetal's NVAPI identity; Unsupported for D3DMetal builds the engine
    /// has no sites for (the reason says so).
    pub identity: Report,
    /// The card D3DMetal reports, as `card` of [`Runner`].
    pub card: Option<Card>,
    /// Whether this is the folder Cuvee installs GPTK into.
    pub kind: GptkKind,
    pub source: GptkSource,
    /// Whether CrossOver's own GPTK is kept for this version, so restore can
    /// put it back.
    pub original_kept: bool,
    /// Whose signature each Windows DLL carries.
    pub dlls: Vec<DllSignature>,
    /// Whether it holds the DLLs Arm bottles take.
    pub serves_arm: bool,
    /// The CrossArchitecture folder beside the folder Cuvee installs into,
    /// which an install changes with it; `None` for another GPTK folder
    /// and where CrossOver has none.
    pub cross_architecture: Option<CrossArchitectureView>,
}

/// CrossOver's `apple_crossarchitecture`, as found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrossArchitectureView {
    pub dir: PathBuf,
    /// Whose it is, judged as a GPTK folder is.
    pub source: GptkSource,
    /// Whether CrossOver's own is kept for this version, so Restore can
    /// put it back.
    pub original_kept: bool,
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
    /// The card Wine reports, judged against that card's identity, when
    /// every file holds one; `wine` is judged against the default card
    /// otherwise.
    pub card: Option<Card>,
    /// The card an earlier tool's identity in Wine names, when Wine holds
    /// one and every earlier tool of the kind names the same card.
    pub earlier_card: Option<Card>,
    pub gptk: Vec<GptkView>,
    pub dxmt_present: bool,
    /// Whether the runner runs Arm bottles beside Intel ones: CrossOver 27
    /// with its arm64 Wine.
    pub arm_bottles: bool,
    /// Whether its Arm bottles may run D3DMetal: its arm64 Wine loads it,
    /// read from disk.
    pub d3dmetal_in_arm: bool,
    /// The backend the runner runs every game with, where the runner
    /// chooses one: Yaagl's launcher does, per Wine build. Only under DXMT
    /// do games see the identity in DXGI and NVAPI; under another backend
    /// they see it in Wine alone. `None` for CrossOver, whose bottles each
    /// choose (see [`crate::Bottle::backend`]), and when the launcher's
    /// choice cannot be read unambiguously.
    pub render_backend: Option<Backend>,
    /// The files that hide WINELOADER from games, judged as one patch;
    /// `None` for Yaagl, whose Wine Cuvee does not change for it.
    pub wineloader: Option<Report>,
    /// The launcher script's patch that starts launcher apps with the
    /// bottle's variables; absent for Yaagl, which has no launcher apps.
    pub launcher_env: Option<Report>,
    /// Wine's ntdll.so with Cuvee's library and its settings beside it,
    /// which fill in the CPU features Rosetta lacks for Intel bottles;
    /// absent for Yaagl.
    pub cpu_features: Option<Report>,
    /// The same files for each kind of bottle, as they have Metal keep
    /// more compiled shaders; absent for Yaagl.
    pub shader_cache: Option<ShaderCacheView>,
    /// The same files for each kind of bottle, with the one D3DMetal is
    /// opened through, as they keep ray tracing from stopping games; absent
    /// for Yaagl.
    pub ray_tracing: Option<RayTracingView>,
    /// Each build of Wine's winegstreamer.dll, then Cuvee's WMV and WMA
    /// decoder and its line in `bin/wine`, which together fix in-game
    /// videos; absent for Yaagl. A build Cuvee does not know yet beside the
    /// x86_64 one reads as unrecognised, and the summary leaves it out; so
    /// does the decoder's part where it is left as it is, with a note.
    pub video_decoder: Option<Report>,
    /// The line in `bin/wine` that has Cuvee's D3DMetal library make 3x and
    /// 4x frame generation, and which kinds of bottle can use it; absent for
    /// Yaagl.
    pub frame_generation: Option<FrameGenerationView>,
    /// The kinds of bottle and the graphics layer each of the switches above
    /// reaches; absent for Yaagl.
    pub reach: Option<Reaches>,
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
    use crate::testing::tempdir;

    fn ntdll(content: &[u8]) -> tempfile::TempDir {
        let dir = tempdir();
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
        assert_eq!(wine_version(tempdir().path()), None);
    }

    #[test]
    fn each_kind_has_its_identity() {
        assert_eq!(
            RunnerKind::CrossOver.identity(Card::Rtx5090).device_id,
            0x2B85
        );
        assert_eq!(RunnerKind::Yaagl.identity(Card::Rtx4090).device_id, 0x2684);
    }

    #[test]
    fn the_earlier_scripts_identity_names_the_rtx_5090() {
        assert_eq!(RunnerKind::CrossOver.earlier_card(), Some(Card::Rtx5090));
        // No earlier tool is known to have patched Yaagl.
        assert_eq!(RunnerKind::Yaagl.earlier_card(), None);
    }

    #[test]
    fn earlier_tools_name_a_card_only_when_they_all_name_the_same_one() {
        let named = |card| EarlierIdentity {
            identity: RunnerKind::CrossOver.identity(card).clone(),
            untouched: &[],
        };
        assert_eq!(card_named_by(&[]), None);
        assert_eq!(
            card_named_by(&[named(Card::Rtx4080), named(Card::Rtx4080)]),
            Some(Card::Rtx4080)
        );
        // A file holding one of them does not say which.
        assert_eq!(
            card_named_by(&[named(Card::Rtx4080), named(Card::Rtx5090)]),
            None
        );
        let mut unknown = named(Card::Rtx4090);
        unknown.identity.device_id = UNOFFERED_DEVICE_ID;
        assert_eq!(card_named_by(&[unknown.clone()]), None);
        assert_eq!(card_named_by(&[named(Card::Rtx4090), unknown]), None);
    }

    /// A PCI device id no card Cuvee offers has: the RTX 3090's.
    const UNOFFERED_DEVICE_ID: u16 = 0x2204;

    #[test]
    fn a_runner_s_own_earlier_forms_are_its_other_cards_alone() {
        let kind = RunnerKind::CrossOver;
        let identity = kind.identity(Card::Rtx5090);
        let own = kind.earlier_own(identity);
        assert_eq!(own.len(), kind.identities().len() - 1);
        assert!(own.iter().all(|e| e.identity != *identity));
        assert!(own.iter().all(|e| e.untouched.is_empty()));
        assert!(own.iter().all(|e| !CROSSOVER_EARLIER.contains(e)));
        // The other tools' forms come first, then the same cards.
        let all = kind.earlier(identity);
        assert_eq!(all[..CROSSOVER_EARLIER.len()], *CROSSOVER_EARLIER);
        assert_eq!(all[CROSSOVER_EARLIER.len()..], *own);
    }
}

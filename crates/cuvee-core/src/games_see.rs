//! What a game is told about the GPU in each layer of a runner, read from
//! the runner's files as they are now.
//!
//! The rules, each tested in `games_see::tests`:
//!
//! 1. A value comes only from bytes or settings in a file, never from
//!    Cuvee's records. A patched binary is matched site by site against
//!    every form the engine knows: the vendor's original, each runner
//!    kind's identity and each identity earlier tools wrote. Every site
//!    must hold the same one; a binary whose sites mix forms is partly
//!    patched and tells no card, whichever form is closest. DXMT's NVAPI,
//!    whose card is a name in it, is read by rule 8 instead.
//! 2. Where the file names no card, the card is unknown and `why_unknown`
//!    says why: original Wine and DXMT name the Apple GPU as Metal
//!    does, at run time, which `mac_gpu` marks; D3DMetal's DXGI depends on
//!    each bottle (rule 10). A DXMT NVAPI built before GetFullName names no
//!    card at all, which `no_card` marks. Every row says in `tells`, in a
//!    few words, what it reports: the card's short name, the Apple GPU, no
//!    card, or its PCI ids.
//! 3. The layers come in order: Wine's device list, then DXGI, then NVAPI.
//!    DXGI and NVAPI have one row per backend that can serve a game: on
//!    CrossOver, D3DMetal and then DXMT; on Yaagl, DXMT. D3DMetal's GPTK
//!    folders that read the same share a row, whose `folders` names them
//!    all; folders that read apart each have their own, named in its
//!    sentence (rule 6).
//! 4. What DXMT tells follows its source at commit f0f9000, the same in
//!    v0.80: DXGI's name, vendor and device id are dxmt.conf's
//!    `dxgi.customDeviceDesc`, `dxgi.customVendorId` and
//!    `dxgi.customDeviceId`, else Metal's name for the Apple GPU, Apple's
//!    vendor id (NVIDIA's with DXMT_ENABLE_NVEXT=1) and device 0; NVAPI
//!    finds no NVIDIA GPU unless DXMT_ENABLE_NVEXT=1. On CrossOver every
//!    one of these is a bottle's setting, so the runner's DXMT DXGI row
//!    defers to the bottle.
//! 5. A bottle names no CrossOver, and every CrossOver can run it, so it
//!    is read as run by one CrossOver, the one asked about: that one's
//!    Wine, D3DMetal and DXMT. Another CrossOver's files never show in it.
//!    Its DXGI and NVAPI are those of its own backend, with the bottle's
//!    settings on top: those of rule 10 for D3DMetal, read from the current
//!    GPTK folder; DXMT_CONFIG and
//!    DXMT_ENABLE_NVEXT for DXMT. Its NVAPI is what its `system32` copy of
//!    nvapi64.dll makes Wine load (see [`bottle_nvapi`]).
//! 6. Every row, Wine's included, is judged in `verdict` against the
//!    identity of the card picked for the runner, in the runner kind's
//!    form; a bottle against the card picked for the CrossOver it is read
//!    as run by. A row naming the Apple GPU or no card, or reporting a
//!    vendor, device, name or driver other than the identity's, is `Other`,
//!    and `short_of_card` says what it reports instead, naming the backend
//!    that serves it; one off by its driver alone is also `old_driver`.
//!    NVAPI rows carry no ids: DXMT's NVAPI takes its PCI
//!    id from DXGI at run time (its `parsePciId`), and where D3DMetal's
//!    takes its id is not known. So NVAPI is judged by the short name it
//!    gives. Drivers are compared as NVIDIA's number, whichever form a row
//!    writes it in: 621.24 is 32.0.16.2124. A row whose values are all the
//!    identity's is `Tells`. A row that read nothing is `Unread`, except a
//!    runner's DXGI row whose answer each bottle decides, which is
//!    `PerBottle` while nothing it reads is another card's. A bottle's Wine
//!    row is the runner's, marked `runner_wide`: it keeps its verdict, so a
//!    bottle never reads as done while Wine is not, but its sentence and
//!    remedies are the runner's to show.
//! 7. An `Other` row names in `remedies` what makes it tell the picked
//!    card, derived from what the engine read, never guessed. A Wine that
//!    tells another identity, or the Apple GPU, is fixed by the GPU
//!    identity.
//!    Each value of the row that is not the runner kind's identity is fixed
//!    by whatever gives the row that value: the GPU identity for Wine's and
//!    D3DMetal's binaries, Yaagl's dxmt.conf and NVIDIA mode; the runner's
//!    DXMT for an NVAPI in its DXMT folder; a bottle's DXMT step for the
//!    nvapi64.dll in its `system32` and for DXMT's NVIDIA switch; the GPU
//!    identity with the bottle ticked for DXMT_CONFIG's id and name. A
//!    value a setting holds that Cuvee did not write, and does not
//!    overwrite, is named with its file instead.
//! 8. A DXMT `nvapi64.dll` Cuvee cannot patch, whatever place's rule
//!    refuses it, still tells games the card it names: the one card name
//!    Cuvee knows that it holds, however many times, with the driver of
//!    the one branch Cuvee knows that it holds. Its row says in
//!    `left_as_is` why Cuvee leaves it. When it is `Other`, its remedies are
//!    picking the card it tells and installing a DXMT build whose NVAPI
//!    Cuvee can patch, since Cuvee's DXMT steps would put the same file
//!    back. Only a file naming several cards Cuvee knows, or none, tells no
//!    card.
//! 9. A row read from a build the engine does not know says so in
//!    `unsupported`, with the file and the engine's reason: a Wine library
//!    or D3DMetal whose sites are not each found exactly once, a DXMT
//!    NVAPI rule 8 refuses, and a win32u.so of that kind beside any
//!    winemac.so, since Wine is one build. A file that is missing,
//!    unreadable or partly patched is not one.
//! 10. D3DMetal's DXGI, read from its disassembly in 4.0b3 and 3.0, reports
//!     a vendor per bottle: NVIDIA's where D3DM_ENABLE_METALFX is on, as C's
//!     `atoi` reads it, and nvngx.dll is found, by D3DM_NVNGX_PATH or in the
//!     bottle's `system32`; else AMD's; D3DM_VENDOR_ID over both. 4.0b3
//!     keeps a device, driver and name per vendor, AMD's for a vendor it
//!     has none for; 3.0 one of each for every vendor. D3DM_DEVICE_ID and
//!     D3DM_DEVICE_DESCRIPTION replace the device and name. So a runner's
//!     D3DMetal DXGI row tells only what no bottle changes: 3.0's device and
//!     driver. A bottle's row tells what its settings pick. Where its vendor
//!     is not NVIDIA's, the remedy is the setting that picks it: the bottle's
//!     D3DM_VENDOR_ID, or its own D3DM_ENABLE_METALFX of 0, which Cuvee
//!     leaves; else the bottle's GPTK step, which turns DLSS on and copies
//!     nvngx.dll. D3DMetal's own name is fixed by the bottle's identity.
//!     The games D3DMetal names itself get their own vendor while DLSS is
//!     off. DLSS's switch to NVIDIA reaches them too: 4.0b3 then gives them
//!     NVIDIA's device and name like any game, while 3.0 keeps each game's
//!     own unless the bottle sets D3DM_DEVICE_ID and D3DM_DEVICE_DESCRIPTION.
//!     The runner's reading lists them for the Log.

use crate::fsx::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::bottle::{
    Backend, D3DMETAL_ID_KEY, D3DMETAL_NAME_KEY, D3DMETAL_VENDOR_KEY, DXMT_CONFIG_KEY,
    DXMT_NVIDIA_SWITCH, GpuSettings, METALFX_KEY,
};
use crate::crossover::{ARM64_LABEL, CrossOverInstall, GptkDir};
use crate::dxmt::install::Place;
use crate::dxmt::nvapi::{self, NvapiState};
use crate::gptk::install as gptk_install;
use crate::gptk::mirror::{self as gptk_mirror, NVAPI_DLL};
use crate::identity::{
    CROSSOVER_EARLIER, Card, DriverVersion, EarlierIdentity, Field, GpuIdentity, NVIDIA_VENDOR_ID,
};
use crate::patch::{Held, Inspection, Site, Target};
use crate::paths::Paths;
use crate::runner::{Arch, RunnerKind};
use crate::sites::{self, D3DMETAL_TABLE_DEVICE, d3dmetal_3_original, d3dmetal_original};
use crate::yaagl::YaaglInstall;
use crate::yaagl::settings::{
    DEVICE_OPTION, DxgiOptions, DxmtConf, NAME_OPTION, NvidiaMode, VENDOR_OPTION,
};

/// Apple's PCI vendor id, which DXMT's DXGI reports when neither dxmt.conf
/// nor its NVIDIA switch says otherwise.
const APPLE_VENDOR_ID: u16 = 0x106B;
/// The device id DXMT's DXGI reports when dxmt.conf sets none.
const DXMT_DEFAULT_DEVICE_ID: u16 = 0;
/// What separates the options in DXMT_CONFIG.
const DXMT_CONFIG_SEPARATOR: char = ';';
/// Hex digits in a PCI id DXMT accepts from dxmt.conf; any other length
/// it ignores.
const PCI_ID_DIGITS: usize = 4;

const WINE_NAMES_MAC: &str = "Wine reports the Apple GPU, as Metal names it.";
/// What a row naming the Apple GPU tells, in a few words.
const MAC_GPU: &str = "Apple GPU";
/// What a row naming no card tells, in a few words.
const NO_CARD: &str = "no card";
const DXMT_NAMES_MAC: &str = "DXMT reports the Apple GPU, as Metal names it.";
/// Why a runner's D3DMetal DXGI row tells no card: each bottle's DLSS
/// switch picks the vendor (rule 10).
const D3DMETAL_PER_BOTTLE: &str = "What D3DMetal reports depends on each bottle's DLSS switch.";
/// Where a bottle with DLSS on looks for nvngx.dll unless
/// D3DM_NVNGX_PATH says otherwise.
const NVNGX_DLL: &str = "nvngx.dll";
const DXMT_PER_BOTTLE: &str =
    "Each bottle sets what DXMT reports, in DXMT_CONFIG and DXMT_ENABLE_NVEXT.";
const NVAPI_OFF: &str = "NVAPI finds no NVIDIA GPU, because DXMT's NVIDIA mode is off.";
const NO_D3DMETAL: &str = "This CrossOver has no D3DMetal.";
const NO_DXMT: &str = "This runner has no DXMT.";
/// Why an Arm bottle's D3DMetal rows are not read where its CrossOver's Arm
/// Wine does not load D3DMetal.
const NO_D3DMETAL_ARM: &str = "D3DMetal does not run in Arm bottles.";
/// Why they are not read where it does, but its GPTK has no Arm DLLs.
const NO_D3DMETAL_ARM_FILES: &str =
    "This CrossOver's GPTK has no Arm files, so D3DMetal does not run in Arm bottles.";
/// Why an Arm bottle's DXMT NVAPI is not read when its CrossOver's DXMT
/// folder has no `aarch64-windows`.
const NO_DXMT_ARM: &str = "This CrossOver's DXMT has no Arm files.";
/// Why the arm64 NVAPI of a CrossOver holding Cuvee's x86-only DXMT is as
/// CrossOver ships it.
const ARM_KEPT: &str = "Cuvee leaves this nvapi64.dll as CrossOver ships it, because the DXMT build in this CrossOver has no Arm files.";
const NO_WINE: &str = "This runner's Wine libraries were not found.";
const NO_BACKEND: &str = "This bottle sets no graphics backend.";
const NO_NVAPI_IN_BOTTLE: &str = "nvapi64.dll is not in the bottle, so games find no NVAPI.";
const NOT_GPTK_NVAPI: &str =
    "The bottle's nvapi64.dll is not a GPTK folder's, so what it answers is unknown.";
/// Dot-separated groups in Windows' form of a driver, `32.0.19.9999`.
const WINDOWS_DRIVER_GROUPS: usize = 4;
/// Digits of NVIDIA's number in the last group of Windows' form; the one
/// before them ends the group before.
const WINDOWS_DRIVER_LAST_DIGITS: usize = 4;
/// Digits after the point in NVAPI's form of a driver, `999.99`.
const NVAPI_DRIVER_DECIMALS: usize = 2;
const WINEMAC: &str = "winemac.so";
const WIN32U: &str = "win32u.so";

/// Where a game learns about the GPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    /// Wine's device list, registry and WMI.
    WineDevices,
    Dxgi,
    Nvapi,
}

/// How a row stands against the identity of the card picked for the
/// runner (rule 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Every value it reports is the picked card's.
    Tells,
    /// A value it reports is not the picked card's: another card, another
    /// vendor, the Apple GPU or another driver.
    Other,
    /// Nothing could be read.
    Unread,
    /// A runner's row whose answer each bottle decides, and nothing it
    /// reports is another card's.
    PerBottle,
}

/// What one layer tells a game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerReport {
    pub layer: Layer,
    /// The backend serving the layer; `None` for Wine's device list, which
    /// every backend shares.
    pub backend: Option<Backend>,
    /// The file the answer was read from.
    pub source: Option<PathBuf>,
    /// The card's name as the layer gives it: NVAPI's short form, such as
    /// `RTX 5090`, stays short.
    pub card: Option<String>,
    pub vendor_id: Option<u16>,
    pub device_id: Option<u16>,
    /// The driver as the layer writes it: Windows' `32.0.19.9999` form for
    /// Wine and DXGI, NVAPI's `999.99 (r999_99)`.
    pub driver: Option<String>,
    /// Why the card is unknown; set whenever `card` is `None`.
    pub why_unknown: Option<String>,
    /// How the row stands against the picked card (rule 6).
    pub verdict: Verdict,
    /// The engine's sentence on what an `Other` row reports instead of the
    /// picked card (rule 6), naming the backend that serves the row, as in
    /// "DXMT's NVAPI reports RTX 4090, not the RTX 5090."; `None` on every
    /// other row.
    pub short_of_card: Option<String>,
    /// What makes an `Other` row tell the picked card, in the order to
    /// apply them (rule 7); empty on every other row.
    pub remedies: Vec<Remedy>,
    /// Whether the row is the runner's own reading, shown on a bottle: the
    /// runner says what it reports and fixes it, so the row keeps its
    /// verdict but carries no sentence or remedies.
    pub runner_wide: bool,
    /// The folders of the row's backend it was read in, such as
    /// `apple_gptk` and `apple_gptk3`, where a runner has several: every
    /// folder that reads the same as this row (rule 3). Empty where the
    /// backend has one folder.
    pub folders: Vec<String>,
    /// Why Cuvee leaves the file the row was read from as it is, when it
    /// cannot patch it but still reads the card it names (rule 8).
    pub left_as_is: Option<String>,
    /// Whether the layer names the Apple GPU, as Metal names it
    /// (rule 2).
    pub mac_gpu: bool,
    /// Whether the layer names no card at all, as an NVAPI without
    /// GetFullName does: games then take the card from DXGI (rule 2).
    pub no_card: bool,
    /// Whether the row is off the picked card by its driver alone: no other
    /// value it reports differs from the card's. Cuvee's driver is the
    /// highest a driver's digits hold, so the row's is older.
    pub old_driver: bool,
    /// What the layer reports, in a few words (rule 2); `None` when nothing
    /// could be read.
    pub tells: Option<String>,
    /// The file of a build Cuvee does not know, which it leaves as the
    /// vendor shipped it; `None` for a file that is missing, unreadable or
    /// partly patched.
    pub unsupported: Option<Unsupported>,
    /// On D3DMetal's DXGI rows, the games D3DMetal names itself, with what
    /// it gives them while DLSS is off (rule 10); `None` on other rows and
    /// where the list could not be read.
    pub named_games: Option<Vec<NamedGame>>,
    /// The bottles the row holds for, where a runner's Intel and Arm
    /// bottles read different files that tell different things; `None`
    /// where it holds for every bottle the runner runs.
    pub arch: Option<Arch>,
}

/// A file of a build Cuvee does not know, so it does not patch it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsupported {
    /// The file's name, such as `winemac.so`.
    pub file: String,
    /// Why the engine does not know it, in its own words, for the log.
    pub detail: String,
}

/// A game D3DMetal names in its own list, by its executable, with the
/// vendor and, in 3.0, the device it reports for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedGame {
    pub exe: String,
    pub vendor: u16,
    pub device: Option<u16>,
}

/// What makes a row tell the picked card (rule 7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Remedy {
    /// Applying the runner's GPU identity.
    GpuIdentity,
    /// Applying the runner's GPU identity with the bottle at `bottle`
    /// ticked, which writes its DXMT_CONFIG.
    BottleIdentity { bottle: PathBuf },
    /// Installing Cuvee's DXMT on the runner, whose NVAPI tells the
    /// runner's card.
    Dxmt,
    /// The DXMT step of the bottle at `bottle`, which turns DXMT's NVIDIA
    /// switch on and puts Cuvee's DXMT DLLs in its `system32`.
    BottleDxmt { bottle: PathBuf },
    /// Nothing Cuvee changes: `setting` in `file` sets the value.
    Setting { setting: String, file: PathBuf },
    /// Picking `card` for the runner, the card a layer Cuvee cannot patch
    /// tells, and applying its GPU identity.
    Card { card: Card },
    /// Installing a DXMT build whose NVAPI Cuvee can patch.
    OtherDxmtBuild,
    /// The GPTK step of the bottle at `bottle`, which turns DLSS's switch
    /// on and puts GPTK's nvngx.dll in its `system32`, so D3DMetal reports
    /// NVIDIA.
    BottleGptk { bottle: PathBuf },
}

/// What each layer of a runner tells a game, in the order of rule 3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GamesSee {
    pub layers: Vec<LayerReport>,
}

impl LayerReport {
    fn unknown(
        layer: Layer,
        backend: Option<Backend>,
        source: Option<PathBuf>,
        why: impl Into<String>,
    ) -> LayerReport {
        LayerReport {
            layer,
            backend,
            source,
            card: None,
            vendor_id: None,
            device_id: None,
            driver: None,
            why_unknown: Some(why.into()),
            verdict: Verdict::Unread,
            short_of_card: None,
            runner_wide: false,
            folders: Vec::new(),
            remedies: Vec::new(),
            left_as_is: None,
            mac_gpu: false,
            no_card: false,
            old_driver: false,
            tells: None,
            unsupported: None,
            named_games: None,
            arch: None,
        }
    }

    /// The row of a file of a build Cuvee does not know.
    fn unsupported(
        layer: Layer,
        backend: Option<Backend>,
        source: Option<PathBuf>,
        unsupported: Unsupported,
    ) -> LayerReport {
        LayerReport {
            unsupported: Some(unsupported.clone()),
            ..LayerReport::unknown(layer, backend, source, unsupported.why())
        }
    }
}

impl Unsupported {
    /// The row's reason, in the form of every other unknown row's.
    fn why(&self) -> String {
        format!("{}: {}.", self.file, self.detail)
    }
}

/// What a binary's sites hold, read by rule 1.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Seen {
    Original,
    /// An identity, with the fields its writer left as the vendor shipped
    /// them.
    Identity {
        identity: GpuIdentity,
        untouched: &'static [Field],
    },
    /// A build Cuvee does not know.
    Unsupported(Unsupported),
    Unknown(String),
}

/// Builds a binary's sites for an identity and the other forms it accepts.
type SitesFor = fn(&GpuIdentity, &[EarlierIdentity]) -> crate::error::Result<Vec<Site>>;

/// Every identity a binary built by `sites_for` may hold besides `own`:
/// each runner kind's for every card, then each in `earlier`. One that cannot be
/// written into the binary, such as Yaagl's branch into D3DMetal, is none
/// of its forms.
fn other_forms(
    sites_for: SitesFor,
    own: &GpuIdentity,
    earlier: &[EarlierIdentity],
) -> Vec<EarlierIdentity> {
    all_identities()
        .filter(|identity| identity != own)
        .map(|identity| EarlierIdentity {
            identity,
            untouched: &[],
        })
        .chain(earlier.iter().cloned())
        .filter(|form| sites_for(&form.identity, &[]).is_ok())
        .collect()
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// The file at `path`, or a sentence saying why it cannot be read.
fn read(path: &Path) -> Result<Vec<u8>, String> {
    let name = file_name(path);
    fs::read(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("{name} is missing."),
        _ => format!("{name} could not be read: {e}."),
    })
}

/// One build of a binary: how its sites are built, and the identities
/// earlier tools wrote into it.
type Build<'a> = (SitesFor, &'a [EarlierIdentity]);

/// A binary as read by rule 1, with the bytes and the sites of the build
/// it was judged by, where it could be.
struct Read {
    seen: Seen,
    judged: Option<Judged>,
}

/// A binary that one build's sites were found in.
struct Judged {
    data: Vec<u8>,
    sites: Vec<Site>,
    ranges: Vec<Range<usize>>,
}

fn seen(path: &Path, builds: &[Build], own: &GpuIdentity) -> Read {
    let unknown = |why: String| Read {
        seen: Seen::Unknown(why),
        judged: None,
    };
    let name = file_name(path);
    let data = match read(path) {
        Ok(data) => data,
        Err(why) => return unknown(why),
    };
    let mut layouts = Vec::with_capacity(builds.len());
    let mut forms = Vec::with_capacity(builds.len());
    for (sites_for, earlier) in builds {
        let these = other_forms(*sites_for, own, earlier);
        match sites_for(own, &these) {
            Ok(sites) => layouts.push(sites),
            Err(e) => return unknown(e.to_string()),
        }
        forms.push(these);
    }
    let inspection = Inspection::of_layouts(data, &layouts);
    let forms = forms.get(inspection.layout).map_or(&[][..], Vec::as_slice);
    let seen = match inspection.held() {
        Ok(Held::Original) => Seen::Original,
        Ok(Held::Current) => Seen::Identity {
            identity: own.clone(),
            untouched: &[],
        },
        Ok(Held::Earlier(e)) => match forms.get(e) {
            Some(form) => Seen::Identity {
                identity: form.identity.clone(),
                untouched: form.untouched,
            },
            None => Seen::Unknown(format!("{name} holds a form the engine did not ask for.")),
        },
        Ok(Held::Mixed) => Seen::Unknown(format!("{name} is partly patched.")),
        Err(reason) => {
            return Read {
                seen: Seen::Unsupported(Unsupported {
                    file: name,
                    detail: reason.to_owned(),
                }),
                judged: None,
            };
        }
    };
    let ranges = inspection.site_ranges();
    let sites = layouts.swap_remove(inspection.layout);
    Read {
        seen,
        judged: Some(Judged {
            data: inspection.data,
            sites,
            ranges,
        }),
    }
}

/// `text` up to its first terminator.
fn until_nul(text: &[u8]) -> String {
    let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
    String::from_utf8_lossy(&text[..end]).into_owned()
}

/// NVAPI's way of writing a driver: `999.99 (r999_99)`.
fn nvapi_driver(driver: DriverVersion, branch: &str) -> String {
    let hundredths = driver.nvapi();
    format!("{}.{:02} ({branch})", hundredths / 100, hundredths % 100)
}

/// Each build of CrossOver's winemac.so the engine knows for `arch`
/// bottles: Preview 27.0's, then 26.3's, for Intel; Preview 27.0's for Arm.
fn crossover_winemac(arch: Arch, earlier: &[EarlierIdentity]) -> Vec<Build<'_>> {
    match arch {
        Arch::Intel => vec![(sites::winemac, earlier), (sites::winemac_26, earlier)],
        Arch::Arm => vec![(sites::winemac_arm64, earlier)],
    }
}

/// The Wine files of `targets` that `arch` bottles run, named as the
/// x86_64 ones are.
fn wine_for(
    targets: crate::error::Result<Vec<Target>>,
    arch: Arch,
) -> crate::error::Result<Vec<Target>> {
    Ok(targets?
        .into_iter()
        .filter_map(|target| {
            let label = match (arch, target.label.strip_suffix(ARM64_LABEL)) {
                (Arch::Arm, Some(label)) => label.to_owned(),
                (Arch::Intel, None) => target.label.clone(),
                _ => return None,
            };
            Some(Target { label, ..target })
        })
        .collect())
}

/// The Wine row CrossOver's `install` gives `arch` bottles.
fn crossover_wine(
    paths: &Paths,
    install: &CrossOverInstall,
    own: &GpuIdentity,
    arch: Arch,
) -> LayerReport {
    wine_devices(
        wine_for(install.wine_targets(paths, own), arch),
        &crossover_winemac(arch, CROSSOVER_EARLIER),
        own,
        CROSSOVER_EARLIER,
    )
}

/// `intel`, the row Intel bottles get, made the row of every bottle when
/// `arm`, the row of Arm bottles, reads the same or there is none; else
/// both, each naming its bottles.
fn per_arch(intel: LayerReport, arm: Option<LayerReport>) -> Vec<LayerReport> {
    match arm {
        Some(arm) if !same_reading(&intel, &arm) => vec![
            LayerReport {
                arch: Some(Arch::Intel),
                ..intel
            },
            LayerReport {
                arch: Some(Arch::Arm),
                ..arm
            },
        ],
        _ => vec![intel],
    }
}

/// Wine's device list: the card from winemac.so, judged by the one of
/// `winemac` it holds, the driver from win32u.so, both where the runner's
/// `targets` place them.
fn wine_devices(
    targets: crate::error::Result<Vec<Target>>,
    winemac: &[Build],
    own: &GpuIdentity,
    earlier: &[EarlierIdentity],
) -> LayerReport {
    let targets = match targets {
        Ok(targets) => targets,
        Err(e) => return LayerReport::unknown(Layer::WineDevices, None, None, e.to_string()),
    };
    let binary = |label: &str| {
        targets
            .iter()
            .find(|t| t.label == label)
            .map(|t| t.installed.binary.clone())
    };
    let (Some(winemac_path), Some(win32u)) = (binary(WINEMAC), binary(WIN32U)) else {
        return LayerReport::unknown(Layer::WineDevices, None, None, NO_WINE);
    };
    let (winemac_path, win32u) = (winemac_path.as_path(), win32u.as_path());
    let source = Some(winemac_path.to_path_buf());
    let driver_seen = seen(win32u, &[(sites::win32u, earlier)], own).seen;
    // Wine is one build: a win32u.so Cuvee does not know leaves it all as
    // shipped, whatever winemac.so tells.
    let win32u_unsupported = match &driver_seen {
        Seen::Unsupported(unsupported) => Some(unsupported.clone()),
        _ => None,
    };
    let identity = match seen(winemac_path, winemac, own).seen {
        Seen::Identity { identity, .. } => identity,
        Seen::Original => {
            return LayerReport {
                mac_gpu: true,
                unsupported: win32u_unsupported,
                ..LayerReport::unknown(Layer::WineDevices, None, source, WINE_NAMES_MAC)
            };
        }
        Seen::Unsupported(unsupported) => {
            return LayerReport::unsupported(Layer::WineDevices, None, source, unsupported);
        }
        Seen::Unknown(why) => return LayerReport::unknown(Layer::WineDevices, None, source, why),
    };
    // win32u.so writes its string for NVIDIA cards only, which Wine reports
    // only once winemac.so names one.
    let driver = match driver_seen {
        Seen::Original => Some(until_nul(sites::WIN32U_ORIGINAL_DRIVER)),
        Seen::Identity { identity, .. } => identity.driver.windows_string().ok(),
        Seen::Unsupported(_) | Seen::Unknown(_) => None,
    };
    LayerReport {
        layer: Layer::WineDevices,
        backend: None,
        source,
        card: Some(identity.name.to_owned()),
        vendor_id: Some(identity.vendor_id),
        device_id: Some(identity.device_id),
        driver,
        why_unknown: None,
        verdict: Verdict::Unread,
        short_of_card: None,
        runner_wide: false,
        folders: Vec::new(),
        remedies: Vec::new(),
        left_as_is: None,
        mac_gpu: false,
        no_card: false,
        old_driver: false,
        tells: None,
        unsupported: win32u_unsupported,
        named_games: None,
        arch: None,
    }
}

/// What a D3DMetal binary's NVAPI answers, by the form its sites hold.
struct D3dmetalAnswers {
    nvapi_name: String,
    driver: DriverVersion,
    branch: String,
}

impl D3dmetalAnswers {
    /// What the build whose sites are `sites` ships with.
    fn original(sites: &[Site]) -> D3dmetalAnswers {
        if sites.iter().any(|site| site.label == D3DMETAL_TABLE_DEVICE) {
            use d3dmetal_original as og;
            D3dmetalAnswers {
                nvapi_name: until_nul(og::NVAPI_NAME),
                driver: DriverVersion(og::DRIVER),
                branch: until_nul(og::BRANCH),
            }
        } else {
            use d3dmetal_3_original as og;
            D3dmetalAnswers {
                nvapi_name: until_nul(og::NVAPI_NAME),
                driver: DriverVersion(og::DRIVER),
                branch: until_nul(&[&og::BRANCH_HEAD[..], og::BRANCH_TAIL].concat()),
            }
        }
    }

    /// `identity`'s answers, with the vendor's where its writer left a field.
    fn of(identity: &GpuIdentity, untouched: &[Field], sites: &[Site]) -> D3dmetalAnswers {
        D3dmetalAnswers {
            nvapi_name: identity.nvapi_name.to_owned(),
            driver: identity.driver,
            branch: if untouched.contains(&Field::D3DMetalBranch) {
                D3dmetalAnswers::original(sites).branch
            } else {
                identity.branch.to_owned()
            },
        }
    }
}

/// What a GPTK folder's D3DMetal tells, read once for its rows.
struct D3dmetalRead {
    source: PathBuf,
    nvapi: D3dmetalAnswers,
    /// What its DXGI reports by vendor, or why that could not be read.
    dxgi: Result<d3dmetal::Dxgi, String>,
    named_games: Option<Vec<NamedGame>>,
}

/// Why a GPTK folder's D3DMetal was not read.
enum D3dmetalMiss {
    /// It could not be, with the file where one was found.
    Unknown(Option<PathBuf>, String),
    /// It is a build the engine does not know (rule 9).
    Unsupported(PathBuf, Unsupported),
}

/// Reads the D3DMetal of `gptk`, or says why it was not read.
fn read_d3dmetal(
    paths: &Paths,
    install: &CrossOverInstall,
    gptk: &GptkDir,
) -> Result<D3dmetalRead, D3dmetalMiss> {
    let own = &GpuIdentity::CROSSOVER;
    let target = install
        .d3dmetal_target(paths, gptk, own)
        .map_err(|e| D3dmetalMiss::Unknown(None, e.to_string()))?;
    let binary = target.installed.binary;
    // 4.0b3, which earlier tools patched, then 3.0 and 4.0b4, which none
    // did, in the order of [`CrossOverInstall::d3dmetal_target`].
    let builds: [Build; 3] = [
        (sites::d3dmetal, CROSSOVER_EARLIER),
        (sites::d3dmetal_3, &[]),
        (sites::d3dmetal_4b4, &[]),
    ];
    let read = seen(&binary, &builds, own);
    let (nvapi, judged) = match (read.seen, read.judged) {
        (Seen::Unknown(why), _) => return Err(D3dmetalMiss::Unknown(Some(binary), why)),
        (Seen::Unsupported(unsupported), _) => {
            return Err(D3dmetalMiss::Unsupported(binary, unsupported));
        }
        (Seen::Original, Some(judged)) => (D3dmetalAnswers::original(&judged.sites), judged),
        (
            Seen::Identity {
                identity,
                untouched,
            },
            Some(judged),
        ) => (
            D3dmetalAnswers::of(&identity, untouched, &judged.sites),
            judged,
        ),
        (_, None) => {
            let why = format!("{} could not be read.", file_name(&binary));
            return Err(D3dmetalMiss::Unknown(Some(binary), why));
        }
    };
    let dxgi = d3dmetal::dxgi(&judged.data, &judged.sites, &judged.ranges);
    let named_games = dxgi
        .as_ref()
        .ok()
        .and_then(|dxgi| d3dmetal::named_games(&judged.data, dxgi).ok());
    Ok(D3dmetalRead {
        source: binary,
        nvapi,
        dxgi,
        named_games,
    })
}

/// D3DMetal's DXGI and NVAPI rows for the GPTK folder `gptk`: `dxgi` makes
/// the DXGI row from what was read.
fn d3dmetal(
    paths: &Paths,
    install: &CrossOverInstall,
    gptk: &GptkDir,
    dxgi: impl FnOnce(&D3dmetalRead) -> LayerReport,
) -> [LayerReport; 2] {
    let backend = Some(Backend::D3DMetal);
    let read = match read_d3dmetal(paths, install, gptk) {
        Ok(read) => read,
        Err(D3dmetalMiss::Unknown(source, why)) => {
            return [
                LayerReport::unknown(Layer::Dxgi, backend.clone(), source.clone(), why.clone()),
                LayerReport::unknown(Layer::Nvapi, backend, source, why),
            ];
        }
        Err(D3dmetalMiss::Unsupported(binary, unsupported)) => {
            let source = Some(binary);
            return [
                LayerReport::unsupported(
                    Layer::Dxgi,
                    backend.clone(),
                    source.clone(),
                    unsupported.clone(),
                ),
                LayerReport::unsupported(Layer::Nvapi, backend, source, unsupported),
            ];
        }
    };
    let answers = &read.nvapi;
    [
        dxgi(&read),
        LayerReport {
            card: Some(answers.nvapi_name.clone()),
            driver: Some(nvapi_driver(answers.driver, &answers.branch)),
            why_unknown: None,
            ..LayerReport::unknown(Layer::Nvapi, backend, Some(read.source.clone()), "")
        },
    ]
}

/// A runner's D3DMetal DXGI row: what it reports depends on each bottle,
/// so only what no bottle changes is told (rule 10).
fn runner_d3dmetal_dxgi(read: &D3dmetalRead) -> LayerReport {
    let unknown = |why: &str| {
        LayerReport::unknown(
            Layer::Dxgi,
            Some(Backend::D3DMetal),
            Some(read.source.clone()),
            why,
        )
    };
    match &read.dxgi {
        Ok(dxgi) => {
            let shared = dxgi.shared();
            LayerReport {
                device_id: shared.map(|entry| entry.device),
                driver: shared.map(|entry| entry.driver.clone()),
                named_games: read.named_games.clone(),
                verdict: Verdict::PerBottle,
                ..unknown(D3DMETAL_PER_BOTTLE)
            }
        }
        // Without the DXGI's layout the list it names is not read either.
        Err(why) => unknown(why),
    }
}

/// Whether D3DMetal reads `text` as on: C's `atoi`, not zero.
fn atoi_on(text: &str) -> bool {
    let text = text.trim_start();
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    digits
        .chars()
        .take_while(char::is_ascii_digit)
        .any(|c| c != '0')
}

/// The vendor a bottle with `settings` gets from D3DMetal, before
/// D3DM_VENDOR_ID: NVIDIA where its DLSS switch is on and it finds
/// nvngx.dll, by D3DM_NVNGX_PATH or in the bottle's `system32`; else what
/// D3DMetal gives a game it does not name.
fn d3dmetal_found_vendor(bottle: &Path, settings: &GpuSettings) -> u16 {
    let dlss_on = settings.metalfx.as_deref().is_some_and(atoi_on);
    let nvngx = settings
        .d3dmetal_nvngx_path
        .as_deref()
        .is_some_and(|path| !path.is_empty())
        || gptk_mirror::in_bottle(bottle, NVNGX_DLL).is_file();
    if dlss_on && nvngx {
        NVIDIA_VENDOR_ID
    } else {
        d3dmetal::UNKNOWN_APP_VENDOR
    }
}

/// A bottle's D3DMetal DXGI row: the vendor D3DMetal picks for it or
/// D3DM_VENDOR_ID, that vendor's device, driver and name, and the device
/// and name the bottle sets (rule 10).
fn bottle_d3dmetal_dxgi(read: &D3dmetalRead, bottle: &Path, settings: &GpuSettings) -> LayerReport {
    let backend = Some(Backend::D3DMetal);
    let dxgi = match &read.dxgi {
        Ok(dxgi) => dxgi,
        Err(why) => {
            return LayerReport::unknown(Layer::Dxgi, backend, Some(read.source.clone()), why);
        }
    };
    let vendor = match &settings.d3dmetal_vendor {
        Some(text) => d3dmetal_device_id(text),
        None => Some(d3dmetal_found_vendor(bottle, settings)),
    };
    // A vendor D3DMetal has no entry for, or none read, takes the first.
    let entry = dxgi.under(vendor.unwrap_or_default());
    let name = settings.d3dmetal_name.clone().filter(|n| !n.is_empty());
    let card = name.or_else(|| entry.map(|e| e.description.clone()));
    let sets_any = settings.d3dmetal_vendor.is_some()
        || settings.d3dmetal_id.is_some()
        || settings.d3dmetal_name.is_some()
        || settings.metalfx.is_some()
        || settings.d3dmetal_nvngx_path.is_some();
    LayerReport {
        layer: Layer::Dxgi,
        backend,
        source: Some(if sets_any {
            settings.config.clone()
        } else {
            read.source.clone()
        }),
        why_unknown: card.is_none().then(|| D3DMETAL_PER_BOTTLE.to_owned()),
        card,
        vendor_id: vendor,
        device_id: match &settings.d3dmetal_id {
            Some(text) => d3dmetal_device_id(text),
            None => entry.map(|e| e.device),
        },
        driver: entry.map(|e| e.driver.clone()),
        verdict: Verdict::Unread,
        short_of_card: None,
        runner_wide: false,
        folders: Vec::new(),
        remedies: Vec::new(),
        left_as_is: None,
        mac_gpu: false,
        no_card: false,
        old_driver: false,
        tells: None,
        unsupported: None,
        named_games: read.named_games.clone(),
        arch: None,
    }
}

/// The NVAPI row of the arm64 `nvapi64.dll` in `place`, the CrossOver
/// DXMT folder Arm bottles load; `None` when it has none. When the build
/// Cuvee installed there had no Arm files, the row names it as CrossOver's.
fn arm_dxmt_nvapi(place: &Place, nvidia: Option<Result<bool, String>>) -> Option<LayerReport> {
    let row = dxmt_nvapi(&place.dll_for(Arch::Arm, NVAPI_DLL)?, nvidia);
    Some(
        if row.card.is_some() && crate::dxmt::install::arm64_left_as_shipped(place) {
            LayerReport {
                left_as_is: Some(ARM_KEPT.to_owned()),
                ..row
            }
        } else {
            row
        },
    )
}

/// The NVAPI row of DXMT's `nvapi64.dll` at `path`; `nvidia` is whether its
/// NVIDIA switch is on, where the runner decides it.
fn dxmt_nvapi(path: &Path, nvidia: Option<Result<bool, String>>) -> LayerReport {
    let backend = Some(Backend::Dxmt);
    let source = Some(path.to_path_buf());
    let unknown =
        |why: String| LayerReport::unknown(Layer::Nvapi, backend.clone(), source.clone(), why);
    let name = file_name(path);
    let data = match read(path) {
        Ok(data) => data,
        Err(why) => return unknown(why),
    };
    match nvidia {
        Some(Ok(false)) => return unknown(NVAPI_OFF.to_owned()),
        Some(Err(why)) => return unknown(why),
        Some(Ok(true)) | None => {}
    }
    let shipped = || {
        (
            until_nul(nvapi::SHIPPED_NAME),
            nvapi_driver(nvapi::SHIPPED_DRIVER, nvapi::SHIPPED_BRANCH),
        )
    };
    // A file Cuvee cannot patch still tells the card its bytes name (rule 8).
    let left_alone = |data: &[u8], why: &str, unsupported: Option<Unsupported>| {
        left_as_is(data).map(|(card, driver)| LayerReport {
            card: Some(card),
            driver,
            why_unknown: None,
            left_as_is: Some(format!("Cuvee leaves this {name} as it is, because {why}.")),
            unsupported,
            ..unknown(String::new())
        })
    };
    let first = nvapi::inspect(&data, &GpuIdentity::CROSSOVER);
    let patched =
        all_identities().find(|identity| nvapi::inspect(&data, identity) == NvapiState::Patched);
    let (card, driver) = match (first, patched) {
        (NvapiState::Original, _) => shipped(),
        (_, Some(identity)) => (
            identity.nvapi_name.to_owned(),
            nvapi_driver(identity.driver, identity.branch),
        ),
        (NvapiState::PartlyPatched, None) => {
            return left_alone(&data, nvapi::PARTLY_PATCHED, None)
                .unwrap_or_else(|| unknown(format!("{name}: {}.", nvapi::PARTLY_PATCHED)));
        }
        (NvapiState::Unrecognised { why }, None) => {
            let unsupported = Unsupported {
                file: name.clone(),
                detail: why,
            };
            return left_alone(&data, &unsupported.detail, Some(unsupported.clone()))
                .unwrap_or_else(|| {
                    LayerReport::unsupported(
                        Layer::Nvapi,
                        backend.clone(),
                        source.clone(),
                        unsupported,
                    )
                });
        }
        // Nothing names a card: games take it from DXGI, and NVAPI tells
        // only DXMT's driver.
        (NvapiState::TellsNoCard, None) => {
            return LayerReport {
                driver: Some(nvapi_driver(nvapi::SHIPPED_DRIVER, nvapi::SHIPPED_BRANCH)),
                no_card: true,
                ..unknown(NVAPI_NAMES_NO_CARD.to_owned())
            };
        }
        (NvapiState::Patched, None) => (
            GpuIdentity::CROSSOVER.nvapi_name.to_owned(),
            nvapi_driver(GpuIdentity::CROSSOVER.driver, GpuIdentity::CROSSOVER.branch),
        ),
    };
    LayerReport {
        card: Some(card),
        driver: Some(driver),
        why_unknown: None,
        ..unknown(String::new())
    }
}

/// Why an NVAPI row has no card when DXMT's NVAPI names none: such a
/// build has no GetFullName or GetArchInfo, so games read the card from
/// DXGI.
const NVAPI_NAMES_NO_CARD: &str = "This NVAPI names no card, so games take the card from DXGI.";

/// The card and driver of `data`, a DXMT `nvapi64.dll` Cuvee cannot patch,
/// as far as its bytes tell them (rule 8).
fn left_as_is(data: &[u8]) -> Option<(String, Option<String>)> {
    let identities: Vec<GpuIdentity> = all_identities().collect();
    let names: Vec<&str> = identities
        .iter()
        .map(|identity| identity.nvapi_name)
        .collect();
    let card = nvapi::named(data, &names)?;
    let driver =
        nvapi::branch_held(data, &identities).map(|(driver, branch)| nvapi_driver(driver, branch));
    Some((card.to_owned(), driver))
}

/// A PCI id as DXMT reads it from dxmt.conf: exactly four hex digits, in
/// either case, and nothing else.
fn pci_id(text: &str) -> Option<u16> {
    if text.len() == PCI_ID_DIGITS && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        u16::from_str_radix(text, 16).ok()
    } else {
        None
    }
}

/// D3DM_DEVICE_ID as D3DMetal reads it, with `strtoull` in base 0:
/// leading blanks and a `+` skipped, `0x` for hex, a leading `0` for octal,
/// else decimal, up to the first character that is no digit of the base.
/// `None` when no digit is read or the number does not fit a PCI id.
fn d3dmetal_device_id(text: &str) -> Option<u16> {
    let text = text.trim_start();
    let text = text.strip_prefix('+').unwrap_or(text);
    let (radix, digits) = match text.get(..2) {
        Some("0x" | "0X") if text[2..].starts_with(|c: char| c.is_ascii_hexdigit()) => {
            (16, &text[2..])
        }
        _ if text.starts_with('0') => (8, text),
        _ => (10, text),
    };
    let end = digits
        .find(|c: char| !c.is_digit(radix))
        .unwrap_or(digits.len());
    u16::from_str_radix(digits.get(..end)?, radix).ok()
}

/// Yaagl's DXMT DXGI row, from dxmt.conf and the NVIDIA switch (rule 4).
fn yaagl_dxgi(conf: &DxmtConf, nvidia: &Result<bool, String>) -> LayerReport {
    dxmt_dxgi(conf.dxgi_options(), nvidia, &conf.path)
}

/// DXMT's DXGI row from the `options` set in `file` and its NVIDIA switch
/// (rule 4).
fn dxmt_dxgi(
    options: Result<DxgiOptions, String>,
    nvidia: &Result<bool, String>,
    file: &Path,
) -> LayerReport {
    let backend = Some(Backend::Dxmt);
    let options = match options {
        Ok(options) => options,
        Err(why) => {
            return LayerReport::unknown(Layer::Dxgi, backend, Some(file.to_path_buf()), why);
        }
    };
    let sets_any = options.sets_any();
    let DxgiOptions {
        vendor_id,
        device_id,
        name,
    } = options;
    let name = name.filter(|n| !n.is_empty());
    let vendor_id = match vendor_id.as_deref().and_then(pci_id) {
        Some(id) => Some(id),
        None => match nvidia {
            Ok(true) => Some(NVIDIA_VENDOR_ID),
            Ok(false) => Some(APPLE_VENDOR_ID),
            Err(_) => None,
        },
    };
    let device_id = device_id
        .as_deref()
        .and_then(pci_id)
        .or(Some(DXMT_DEFAULT_DEVICE_ID));
    LayerReport {
        layer: Layer::Dxgi,
        backend,
        source: sets_any.then(|| file.to_path_buf()),
        why_unknown: name.is_none().then(|| DXMT_NAMES_MAC.to_owned()),
        mac_gpu: name.is_none(),
        no_card: false,
        old_driver: false,
        card: name,
        vendor_id,
        device_id,
        driver: None,
        verdict: Verdict::Unread,
        short_of_card: None,
        runner_wide: false,
        folders: Vec::new(),
        remedies: Vec::new(),
        left_as_is: None,
        tells: None,
        unsupported: None,
        named_games: None,
        arch: None,
    }
}

/// The DXMT rows of a runner without DXMT.
fn no_dxmt() -> [LayerReport; 2] {
    [
        LayerReport::unknown(Layer::Dxgi, Some(Backend::Dxmt), None, NO_DXMT),
        LayerReport::unknown(Layer::Nvapi, Some(Backend::Dxmt), None, NO_DXMT),
    ]
}

/// Orders rows by rule 3: layer, then D3DMetal before DXMT, keeping the
/// order of GPTK folders.
fn in_order(mut layers: Vec<LayerReport>) -> GamesSee {
    let rank = |r: &LayerReport| (r.layer as u8, matches!(r.backend, Some(Backend::Dxmt)));
    layers.sort_by_key(rank);
    for row in &mut layers {
        row.tells = tells(row);
    }
    GamesSee { layers }
}

/// What `row` reports, in a few words (rule 2): the short name of its
/// card, the Apple GPU, no card, or its PCI ids, named where an identity
/// Cuvee knows has them; one id alone says which it is, as the sentence
/// beside it does.
fn tells(row: &LayerReport) -> Option<String> {
    if let Some(card) = &row.card {
        let short = known_identities().find(|identity| identity.name == card.as_str());
        return Some(short.map_or_else(|| card.clone(), |identity| identity.nvapi_name.to_owned()));
    }
    if row.mac_gpu {
        return Some(MAC_GPU.to_owned());
    }
    if row.no_card {
        return Some(NO_CARD.to_owned());
    }
    let (Some(vendor), Some(device)) = (row.vendor_id, row.device_id) else {
        return one_id(row.vendor_id, row.device_id);
    };
    let known = known_identities().find(|i| i.vendor_id == vendor && i.device_id == device);
    Some(known.map_or_else(
        || format!("{vendor:04X}:{device:04X}"),
        |identity| identity.nvapi_name.to_owned(),
    ))
}

/// A row's PCI id when it read only one of the two, saying which:
/// `vendor 106B` or `device 66AF`; `None` for both or neither.
fn one_id(vendor: Option<u16>, device: Option<u16>) -> Option<String> {
    match (vendor, device) {
        (Some(vendor), None) => Some(format!("vendor {vendor:04X}")),
        (None, Some(device)) => Some(format!("device {device:04X}")),
        (Some(_), Some(_)) | (None, None) => None,
    }
}

/// What each layer of a CrossOver tells, with remedies toward `card`.
pub(crate) fn crossover(paths: &Paths, install: &CrossOverInstall, card: Card) -> GamesSee {
    let own = RunnerKind::CrossOver.identity(card);
    let arm = install.wine_arm64_unix_dir.is_some();
    let mut layers = per_arch(
        crossover_wine(paths, install, own, Arch::Intel),
        arm.then(|| crossover_wine(paths, install, own, Arch::Arm)),
    );
    if install.gptk.is_empty() {
        layers.push(LayerReport::unknown(
            Layer::Dxgi,
            Some(Backend::D3DMetal),
            None,
            NO_D3DMETAL,
        ));
        layers.push(LayerReport::unknown(
            Layer::Nvapi,
            Some(Backend::D3DMetal),
            None,
            NO_D3DMETAL,
        ));
    }
    for gptk in &install.gptk {
        let folder = gptk
            .dir
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        layers.extend(
            d3dmetal(paths, install, gptk, runner_d3dmetal_dxgi).map(|row| LayerReport {
                folders: folder.iter().cloned().collect(),
                ..row
            }),
        );
    }
    match install
        .dxmt_dir
        .as_ref()
        .and(Place::crossover(paths, install))
    {
        Some(place) => {
            layers.push(LayerReport {
                verdict: Verdict::PerBottle,
                ..LayerReport::unknown(Layer::Dxgi, Some(Backend::Dxmt), None, DXMT_PER_BOTTLE)
            });
            layers.extend(per_arch(
                dxmt_nvapi(&place.nvapi_in(&place.dir), None),
                arm_dxmt_nvapi(&place, None).filter(|_| arm),
            ));
        }
        None => layers.extend(no_dxmt()),
    }
    judged(merged(in_order(layers)), own, &Scope::CrossOver)
}

/// `see` with the rows of one layer and backend that read the same, in
/// different folders, made one row that names every folder (rule 3).
fn merged(see: GamesSee) -> GamesSee {
    let mut layers: Vec<LayerReport> = Vec::with_capacity(see.layers.len());
    for row in see.layers {
        match layers.iter_mut().find(|kept| same_reading(kept, &row)) {
            Some(kept) => kept.folders.extend(row.folders),
            None => layers.push(row),
        }
    }
    GamesSee { layers }
}

/// Whether `a` and `b` are one layer of one backend that read the same,
/// wherever each was read.
fn same_reading(a: &LayerReport, b: &LayerReport) -> bool {
    let reading = |row: &LayerReport| LayerReport {
        source: None,
        folders: Vec::new(),
        ..row.clone()
    };
    reading(a) == reading(b)
}

/// What each layer of a Yaagl folder tells, with remedies toward `card`.
pub(crate) fn yaagl(paths: &Paths, install: &YaaglInstall, card: Card) -> GamesSee {
    let own = RunnerKind::Yaagl.identity(card);
    let mut layers = vec![wine_devices(
        install.wine_targets(paths, own),
        &[(sites::yaagl_winemac, &[])],
        own,
        &[],
    )];
    let place = Place::yaagl(paths, install);
    let conf = install.dxmt_conf(paths);
    if place.dir.is_dir() {
        let nvidia = NvidiaMode::on(&install.nvidia_mode(paths));
        layers.push(yaagl_dxgi(&conf, &nvidia));
        layers.push(dxmt_nvapi(&place.nvapi_in(&place.dir), Some(nvidia)));
    } else {
        layers.extend(no_dxmt());
    }
    judged(in_order(layers), own, &Scope::Yaagl { conf: &conf })
}

/// Every identity Cuvee knows a Wine to hold: each runner kind's, then
/// those earlier tools wrote.
fn known_identities() -> impl Iterator<Item = GpuIdentity> {
    all_identities().chain(CROSSOVER_EARLIER.iter().map(|e| e.identity.clone()))
}

/// Every runner kind's identity for every card.
fn all_identities() -> impl Iterator<Item = GpuIdentity> {
    RunnerKind::ALL
        .into_iter()
        .flat_map(|kind| kind.identities().iter().cloned())
}

/// A PCI id as `10DE:2B85`, with the card's short name where an identity
/// Cuvee knows has that id.
fn pci(vendor: u16, device: u16) -> String {
    let name = known_identities()
        .find(|i| i.vendor_id == vendor && i.device_id == device)
        .map(|i| format!(" ({})", i.nvapi_name))
        .unwrap_or_default();
    format!("{vendor:04X}:{device:04X}{name}")
}

/// A driver as the window shows it: NVIDIA's own `621.24` for Windows'
/// `32.0.16.2124`, so one driver never reads two ways on one page;
/// NVAPI's form, and anything not in either shape, as read.
pub fn shown_driver(read: &str) -> String {
    let windows = read.split('.').count() == WINDOWS_DRIVER_GROUPS;
    match driver_number(read) {
        Some(number) if windows => {
            let hundredths = 10u32.pow(NVAPI_DRIVER_DECIMALS as u32);
            format!(
                "{}.{:0width$}",
                number / hundredths,
                number % hundredths,
                width = NVAPI_DRIVER_DECIMALS
            )
        }
        _ => read.to_owned(),
    }
}

/// A driver as NVIDIA numbers it, in hundredths, from NVAPI's
/// `999.99 (r999_99)` or Windows' `32.0.19.9999`.
fn driver_number(text: &str) -> Option<u32> {
    let number = text.split(' ').next()?;
    let groups: Vec<&str> = number.split('.').collect();
    let digits = match groups.as_slice() {
        [whole, decimals] if decimals.len() == NVAPI_DRIVER_DECIMALS => {
            format!("{whole}{decimals}")
        }
        [.., before, last]
            if groups.len() == WINDOWS_DRIVER_GROUPS
                && last.len() == WINDOWS_DRIVER_LAST_DIGITS =>
        {
            format!("{}{last}", before.get(before.len().checked_sub(1)?..)?)
        }
        _ => return None,
    };
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

fn layer_name(layer: Layer) -> &'static str {
    match layer {
        Layer::WineDevices => "Wine",
        Layer::Dxgi => "DXGI",
        Layer::Nvapi => "NVAPI",
    }
}

/// Who tells games what `row` reads: its layer, named after the backend
/// that serves it when it has one. A runner has a row of a layer per
/// backend, and two that tell the same card must still read apart. Where
/// the backend's folders read differently (`apart`), each row also names
/// its folder.
fn subject(row: &LayerReport, apart: bool) -> String {
    let layer = layer_name(row.layer);
    let named = match &row.backend {
        Some(Backend::Dxmt) if row.left_as_is.as_deref() == Some(ARM_KEPT) => {
            format!("CrossOver's own DXMT's {layer}")
        }
        Some(Backend::D3DMetal) => format!("D3DMetal's {layer}"),
        Some(Backend::Dxmt) => format!("DXMT's {layer}"),
        Some(other @ Backend::Other(_)) => format!("{}'s {layer}", other.title()),
        Some(Backend::Unset) | None => layer.to_owned(),
    };
    let named = match row.folders.as_slice() {
        folders if apart && !folders.is_empty() => format!("{named} in {}", folders.join(", ")),
        _ => named,
    };
    match row.arch {
        Some(Arch::Intel) => format!("{named} for Intel bottles"),
        Some(Arch::Arm) => format!("{named} for Arm bottles"),
        None => named,
    }
}

/// What a runner's or a bottle's rows were read under, which says what
/// gives each row its values (rule 7).
enum Scope<'a> {
    CrossOver,
    Yaagl {
        conf: &'a DxmtConf,
    },
    Bottle {
        dir: &'a Path,
        settings: &'a GpuSettings,
        /// Whether the bottle's D3DMetal gives each vendor its own device
        /// and driver.
        per_vendor: bool,
    },
}

/// A value a row tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Told {
    Vendor,
    Device,
    Name,
    Driver,
}

/// The values `row` tells that are not what `own` makes its layer tell.
fn not_own(row: &LayerReport, own: &GpuIdentity) -> Vec<Told> {
    let name = match row.layer {
        Layer::Nvapi => own.nvapi_name,
        _ => own.name,
    };
    [
        (
            Told::Vendor,
            row.vendor_id.is_some_and(|id| id != own.vendor_id),
        ),
        (
            Told::Device,
            row.device_id.is_some_and(|id| id != own.device_id),
        ),
        (
            Told::Name,
            row.card.as_deref().is_some_and(|card| card != name),
        ),
        (
            Told::Driver,
            row.driver
                .as_deref()
                .and_then(driver_number)
                .is_some_and(|n| n != own.driver.0),
        ),
    ]
    .into_iter()
    .filter_map(|(told, differs)| differs.then_some(told))
    .collect()
}

/// `see` with each row judged against `own`, the runner kind's identity
/// of the picked card (rule 6), and each `Other` row's remedies (rule 7).
fn judged(mut see: GamesSee, own: &GpuIdentity, scope: &Scope) -> GamesSee {
    let rows_of = |row: &LayerReport| {
        see.layers
            .iter()
            .filter(|other| other.layer == row.layer && other.backend == row.backend)
            .count()
    };
    let apart: Vec<bool> = see.layers.iter().map(|row| rows_of(row) > 1).collect();
    for (row, apart) in see.layers.iter_mut().zip(apart) {
        let told = not_own(row, own);
        row.verdict = verdict(row, &told);
        row.old_driver = told == [Told::Driver];
        if row.verdict == Verdict::Other && !row.runner_wide {
            row.short_of_card = Some(short_of_card(row, &told, own, apart));
            row.remedies = remedies(row, &told, own, scope);
        }
    }
    see
}

/// How `row`, which tells `told` other than `own`, stands against it.
fn verdict(row: &LayerReport, told: &[Told]) -> Verdict {
    let read = row.card.is_some()
        || row.vendor_id.is_some()
        || row.device_id.is_some()
        || row.driver.is_some();
    if row.mac_gpu || row.no_card || !told.is_empty() {
        Verdict::Other
    } else if row.verdict == Verdict::PerBottle {
        Verdict::PerBottle
    } else if read {
        Verdict::Tells
    } else {
        Verdict::Unread
    }
}

/// What an `Other` row reports instead of `own`'s card, in one sentence
/// naming who reports it: the Apple GPU, or no card, where it names
/// either; else a card Cuvee knows by its name; else its ids where they
/// differ, since a name such as D3DMetal's own goes with any ids; else its
/// name; else its driver, which is all that differs then.
fn short_of_card(row: &LayerReport, told: &[Told], own: &GpuIdentity, apart: bool) -> String {
    let subject = subject(row, apart);
    let card = own.nvapi_name;
    if row.mac_gpu {
        return format!("{subject} reports the Apple GPU, not the {card}.");
    }
    if row.no_card {
        return format!("{subject} names no card, not the {card}.");
    }
    let ids = match (row.vendor_id, row.device_id) {
        (Some(vendor), Some(device)) => Some(format!("device {}", pci(vendor, device))),
        (vendor, device) => one_id(vendor, device),
    };
    let names_a_card = row
        .tells
        .as_deref()
        .is_some_and(|tells| known_identities().any(|i| i.nvapi_name == tells));
    let other = if told.contains(&Told::Name) && names_a_card {
        row.tells.clone()
    } else if told
        .iter()
        .any(|t| matches!(t, Told::Vendor | Told::Device))
    {
        ids
    } else if told.contains(&Told::Name) {
        row.tells.clone()
    } else {
        None
    };
    match (other, &row.driver) {
        (Some(other), _) => format!("{subject} reports {other}, not the {card}."),
        (None, Some(driver)) => format!(
            "{subject} reports driver {}, not the {card}'s.",
            shown_driver(driver)
        ),
        (None, None) => format!("{subject} does not report the {card}."),
    }
}

/// What makes `row`, which tells `told` other than `own`, tell the picked
/// card, each once.
fn remedies(row: &LayerReport, told: &[Told], own: &GpuIdentity, scope: &Scope) -> Vec<Remedy> {
    if row.left_as_is.is_some() {
        // Cuvee's DXMT steps would put the same file back (rule 8).
        return Card::ALL
            .into_iter()
            .find(|card| {
                let name = card.short_name();
                name != own.nvapi_name && row.card.as_deref() == Some(name)
            })
            .map(|card| Remedy::Card { card })
            .into_iter()
            .chain([Remedy::OtherDxmtBuild])
            .collect();
    }
    // A row naming the Apple GPU, or no card, holds no value of its
    // own: what names the card fixes it.
    let told = if told.is_empty() {
        &[Told::Name][..]
    } else {
        told
    };
    let mut remedies = Vec::new();
    for &told in told {
        let remedy = remedy(row, told, scope);
        if !remedies.contains(&remedy) {
            remedies.push(remedy);
        }
    }
    remedies
}

/// What gives `row` the value `told`, which is not the runner kind's.
fn remedy(row: &LayerReport, told: Told, scope: &Scope) -> Remedy {
    match (row.layer, &row.backend, scope) {
        (Layer::Nvapi, Some(Backend::Dxmt), Scope::Bottle { dir, .. })
            if row.source.as_deref() == Some(&gptk_mirror::in_bottle(dir, NVAPI_DLL)) =>
        {
            Remedy::BottleDxmt {
                bottle: dir.to_path_buf(),
            }
        }
        (Layer::Nvapi, Some(Backend::Dxmt), _) => Remedy::Dxmt,
        (Layer::Dxgi, Some(Backend::Dxmt), Scope::Yaagl { conf }) => {
            let options = conf.dxgi_options().unwrap_or_default();
            let added = conf.added().unwrap_or_default();
            match option_for(told, &options) {
                Some(key) if !added.iter().any(|a| a == key) => Remedy::Setting {
                    setting: key.to_owned(),
                    file: conf.path.clone(),
                },
                _ => Remedy::GpuIdentity,
            }
        }
        (Layer::Dxgi, Some(Backend::Dxmt), Scope::Bottle { dir, settings, .. }) => {
            let options = DxgiOptions::of(
                settings
                    .dxmt_config
                    .as_deref()
                    .unwrap_or_default()
                    .split(DXMT_CONFIG_SEPARATOR),
            );
            let setting = |name: String| Remedy::Setting {
                setting: name,
                file: settings.config.clone(),
            };
            let bottle = dir.to_path_buf();
            match (told, option_for(told, &options)) {
                (_, Some(key)) => setting(format!("{key} in {DXMT_CONFIG_KEY}")),
                (Told::Vendor, None) if settings.nvidia_extension_written => {
                    setting(DXMT_NVIDIA_SWITCH.0.to_owned())
                }
                (Told::Vendor, None) => Remedy::BottleDxmt { bottle },
                _ => Remedy::BottleIdentity { bottle },
            }
        }
        (
            Layer::Dxgi,
            Some(Backend::D3DMetal),
            Scope::Bottle {
                dir,
                settings,
                per_vendor,
            },
        ) => d3dmetal_remedy(row, told, dir, settings, *per_vendor),
        _ => Remedy::GpuIdentity,
    }
}

/// What gives a bottle's D3DMetal DXGI `row` the value `told` (rule 10).
/// Under any vendor but NVIDIA's, the vendor decides the device and driver
/// where the bottle's D3DMetal has an entry per vendor; its name is AMD's
/// unless the bottle names the card.
fn d3dmetal_remedy(
    row: &LayerReport,
    told: Told,
    dir: &Path,
    settings: &GpuSettings,
    per_vendor: bool,
) -> Remedy {
    let setting = |key: &str| Remedy::Setting {
        setting: key.to_owned(),
        file: settings.config.clone(),
    };
    let vendor = || {
        if settings.d3dmetal_vendor.is_some() {
            setting(D3DMETAL_VENDOR_KEY)
        } else if settings
            .metalfx
            .as_deref()
            .is_some_and(|value| !atoi_on(value))
        {
            // Cuvee only ever writes "1", so an off value is the bottle's.
            setting(METALFX_KEY)
        } else {
            Remedy::BottleGptk {
                bottle: dir.to_path_buf(),
            }
        }
    };
    let not_nvidia = row.vendor_id != Some(NVIDIA_VENDOR_ID);
    match told {
        Told::Vendor => vendor(),
        Told::Device if settings.d3dmetal_id.is_some() => setting(D3DMETAL_ID_KEY),
        Told::Name
            if settings
                .d3dmetal_name
                .as_deref()
                .is_some_and(|n| !n.is_empty()) =>
        {
            setting(D3DMETAL_NAME_KEY)
        }
        Told::Name => Remedy::BottleIdentity {
            bottle: dir.to_path_buf(),
        },
        Told::Device | Told::Driver if not_nvidia && per_vendor => vendor(),
        Told::Device | Told::Driver => Remedy::GpuIdentity,
    }
}

/// The DXGI option of DXMT that sets `told`, when `options` set it.
fn option_for(told: Told, options: &DxgiOptions) -> Option<&'static str> {
    let (key, value) = match told {
        Told::Vendor => (VENDOR_OPTION, &options.vendor_id),
        Told::Device => (DEVICE_OPTION, &options.device_id),
        Told::Name => (NAME_OPTION, &options.name),
        Told::Driver => return None,
    };
    value.as_ref().map(|_| key)
}

/// `rows` read from each GPTK folder, as one row when they agree apart from
/// the file each was read from.
fn agreed(rows: Vec<LayerReport>) -> Vec<LayerReport> {
    let without_source = |r: &LayerReport| LayerReport {
        source: None,
        ..r.clone()
    };
    if rows
        .windows(2)
        .all(|w| without_source(&w[0]) == without_source(&w[1]))
    {
        rows.into_iter().take(1).collect()
    } else {
        rows
    }
}

/// The DXGI rows of the bottle at `bottle` with `settings`, run by
/// `install`.
/// Also says whether its D3DMetal gives each vendor its own device and
/// driver.
fn bottle_dxgi(
    paths: &Paths,
    install: &CrossOverInstall,
    bottle: &Path,
    settings: &GpuSettings,
) -> (Vec<LayerReport>, bool) {
    let backend = Some(settings.backend.clone());
    let mut per_vendor = false;
    let rows = match &settings.backend {
        Backend::D3DMetal if let Some(why) = no_d3dmetal_for(install, settings.arch) => {
            vec![LayerReport::unknown(Layer::Dxgi, backend, None, why)]
        }
        // An Arm bottle runs the arm64 slice of the same D3DMetal, whose
        // vendor table the identity writes alike; it is read from the
        // x86_64 slice for both.
        Backend::D3DMetal => {
            let rows: Vec<LayerReport> = current_gptk(install)
                .map(|gptk| {
                    let [dxgi, _] = d3dmetal(paths, install, gptk, |read| {
                        per_vendor = matches!(read.dxgi, Ok(d3dmetal::Dxgi::PerVendor(_)));
                        bottle_d3dmetal_dxgi(read, bottle, settings)
                    });
                    dxgi
                })
                .into_iter()
                .collect();
            if rows.is_empty() {
                vec![LayerReport::unknown(
                    Layer::Dxgi,
                    backend,
                    None,
                    NO_D3DMETAL,
                )]
            } else {
                agreed(rows)
            }
        }
        Backend::Dxmt if install.dxmt_dir.is_some() => {
            let options = DxgiOptions::of(
                settings
                    .dxmt_config
                    .as_deref()
                    .unwrap_or_default()
                    .split(DXMT_CONFIG_SEPARATOR),
            );
            let row = dxmt_dxgi(
                Ok(options),
                &Ok(settings.nvidia_extension),
                &settings.config,
            );
            vec![row]
        }
        Backend::Dxmt => vec![LayerReport::unknown(Layer::Dxgi, backend, None, NO_DXMT)],
        other @ Backend::Other(_) => vec![LayerReport::unknown(
            Layer::Dxgi,
            backend.clone(),
            None,
            format!(
                "This bottle runs games with {}, whose DXGI Cuvee does not read.",
                other.title()
            ),
        )],
        Backend::Unset => vec![LayerReport::unknown(Layer::Dxgi, backend, None, NO_BACKEND)],
    };
    (rows, per_vendor)
}

/// Why bottles of `arch` run no D3DMetal under `install`, if they do not:
/// an Arm bottle needs a CrossOver whose Arm Wine loads it and a GPTK with
/// Arm DLLs.
fn no_d3dmetal_for(install: &CrossOverInstall, arch: Arch) -> Option<&'static str> {
    if arch == Arch::Intel {
        return None;
    }
    if !install.d3dmetal_in_arm() {
        return Some(NO_D3DMETAL_ARM);
    }
    let serves = current_gptk(install).is_some_and(|gptk| gptk_mirror::serves_arm(&gptk.dir));
    (!serves).then_some(NO_D3DMETAL_ARM_FILES)
}

/// The install's current GPTK folder, the one a D3DMetal bottle runs.
fn current_gptk(install: &CrossOverInstall) -> Option<&GptkDir> {
    let current = gptk_install::current_dir(install)?;
    install.gptk.iter().find(|gptk| gptk.dir == current)
}

/// The NVAPI rows of the bottle at `bottle`, run by `install`.
///
/// What a game loads is the bottle's `system32` copy of nvapi64.dll. A Wine
/// placeholder there makes Wine's loader take the backend's own builtin
/// instead: DXMT's nvapi64.dll for DXMT, GPTK's for D3DMetal, from the
/// current GPTK folder. A real DLL there is loaded itself, and without one
/// games find no NVAPI. This was checked with a `+loaddll` trace on
/// CrossOver Preview.
fn bottle_nvapi(
    paths: &Paths,
    install: &CrossOverInstall,
    bottle: &Path,
    settings: &GpuSettings,
) -> Vec<LayerReport> {
    let backend = Some(settings.backend.clone());
    let system32 = gptk_mirror::in_bottle(bottle, NVAPI_DLL);
    let unknown = |why: String| {
        LayerReport::unknown(Layer::Nvapi, backend.clone(), Some(system32.clone()), why)
    };
    let data = match fs::read(&system32) {
        Ok(data) => data,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return vec![unknown(NO_NVAPI_IN_BOTTLE.to_owned())];
        }
        Err(e) => return vec![unknown(format!("{NVAPI_DLL} could not be read: {e}."))],
    };
    let placeholder = gptk_mirror::is_wine_placeholder(&data);
    let nvidia = Some(Ok(settings.nvidia_extension));
    match &settings.backend {
        Backend::D3DMetal if let Some(why) = no_d3dmetal_for(install, settings.arch) => {
            vec![LayerReport::unknown(Layer::Nvapi, backend, None, why)]
        }
        Backend::D3DMetal => {
            let nvapi = |gptk: &GptkDir| {
                let [_, row] = d3dmetal(paths, install, gptk, runner_d3dmetal_dxgi);
                row
            };
            let rows: Vec<LayerReport> = if placeholder {
                current_gptk(install).map(nvapi).into_iter().collect()
            } else {
                install
                    .gptk
                    .iter()
                    .filter(|gptk| {
                        fs::read(gptk_mirror::source(&gptk.dir, NVAPI_DLL, settings.arch))
                            .is_ok_and(|own| own == data)
                    })
                    .map(nvapi)
                    .collect()
            };
            match (rows.is_empty(), placeholder) {
                (false, _) => agreed(rows),
                (true, true) => vec![LayerReport::unknown(
                    Layer::Nvapi,
                    backend,
                    None,
                    NO_D3DMETAL,
                )],
                (true, false) => vec![unknown(NOT_GPTK_NVAPI.to_owned())],
            }
        }
        Backend::Dxmt if placeholder => {
            match install
                .dxmt_dir
                .as_ref()
                .and_then(|_| Place::crossover(paths, install))
            {
                Some(place) => match place.dll_for(settings.arch, NVAPI_DLL) {
                    Some(_) if settings.arch == Arch::Arm => {
                        arm_dxmt_nvapi(&place, nvidia).into_iter().collect()
                    }
                    Some(path) => vec![dxmt_nvapi(&path, nvidia)],
                    None => vec![LayerReport::unknown(
                        Layer::Nvapi,
                        backend,
                        None,
                        NO_DXMT_ARM,
                    )],
                },
                None => vec![LayerReport::unknown(Layer::Nvapi, backend, None, NO_DXMT)],
            }
        }
        Backend::Dxmt => vec![dxmt_nvapi(&system32, nvidia)],
        other @ Backend::Other(_) => vec![unknown(format!(
            "This bottle runs games with {}, whose NVAPI Cuvee does not read.",
            other.title()
        ))],
        Backend::Unset => vec![unknown(NO_BACKEND.to_owned())],
    }
}

/// What each layer of the bottle at `bottle`, with `settings`, tells a
/// game when `install` runs it (rule 5).
pub(crate) fn bottle(
    paths: &Paths,
    install: &CrossOverInstall,
    bottle: &Path,
    settings: &GpuSettings,
    card: Card,
) -> GamesSee {
    let own = RunnerKind::CrossOver.identity(card);
    let wine = LayerReport {
        runner_wide: true,
        ..crossover_wine(paths, install, own, settings.arch)
    };
    let (mut layers, per_vendor) = bottle_dxgi(paths, install, bottle, settings);
    layers.extend(bottle_nvapi(paths, install, bottle, settings));
    layers.insert(0, wine);
    judged(
        in_order(layers),
        own,
        &Scope::Bottle {
            dir: bottle,
            settings,
            per_vendor,
        },
    )
}

mod d3dmetal;

/// Made-up binaries holding each known form, for tests and the sample
/// disks.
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

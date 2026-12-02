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
//!    patched and tells no card, whichever form is closest.
//! 2. Where the file names no card, the card is unknown and `why_unknown`
//!    says why: original Wine and DXMT name the Mac's own GPU as Metal
//!    does, at run time; D3DMetal takes its DXGI name from a bottle.
//! 3. The layers come in order: Wine's device list, then DXGI, then NVAPI.
//!    DXGI and NVAPI have one row per backend that can serve a game: on
//!    CrossOver, D3DMetal (one row each per GPTK folder) and then DXMT; on
//!    Yaagl, DXMT.
//! 4. What DXMT tells follows its source at commit f0f9000, the same in
//!    v0.80: DXGI's name, vendor and device id are dxmt.conf's
//!    `dxgi.customDeviceDesc`, `dxgi.customVendorId` and
//!    `dxgi.customDeviceId`, else Metal's name for the Mac's GPU, Apple's
//!    vendor id (NVIDIA's with DXMT_ENABLE_NVEXT=1) and device 0; NVAPI
//!    finds no NVIDIA GPU unless DXMT_ENABLE_NVEXT=1. On CrossOver every
//!    one of these is a bottle's setting, so the runner's DXMT DXGI row
//!    defers to the bottle.
//! 5. A bottle names no CrossOver, so its Wine is read from every one
//!    found, as one row while they agree and one each when they do not.
//!    Its DXGI and NVAPI are those of its own backend, with the bottle's
//!    settings on top: D3DM_DEVICE_ID and D3DM_DEVICE_DESCRIPTION for
//!    D3DMetal, read from the current GPTK folder; DXMT_CONFIG and
//!    DXMT_ENABLE_NVEXT for DXMT. Its NVAPI is what its `system32` copy of
//!    nvapi64.dll makes Wine load (see [`bottle_nvapi`]).
//! 6. A DXGI or NVAPI row that tells games another card or driver than
//!    the Wine device list it runs under says so in `disagreement`. Ids
//!    are compared where both rows have them. NVAPI rows have none: DXMT's
//!    NVAPI takes its PCI id from DXGI at run time (its `parsePciId`), and
//!    where D3DMetal's takes its id is not known. So NVAPI is compared by
//!    the card it names against the short name of the identity Wine's row
//!    holds, among the identities Cuvee knows, earlier ones included.
//!    Drivers are compared as NVIDIA's number, whichever form a row writes
//!    it in: 621.24 agrees with 32.0.16.2124. A bottle's row read from one
//!    CrossOver is compared with that CrossOver's Wine; a row read from the
//!    bottle alone with each one's, saying each distinct disagreement once.
//!    Nothing is compared where either side is unknown.

use std::fs;
use std::path::{Path, PathBuf};

use crate::bottle::{Backend, GpuSettings};
use crate::crossover::{CrossOverInstall, GptkDir};
use crate::dxmt::install::Place;
use crate::dxmt::nvapi::{self, NvapiState};
use crate::gptk::install as gptk_install;
use crate::gptk::mirror as gptk_mirror;
use crate::identity::{
    CROSSOVER_EARLIER, DriverVersion, EarlierIdentity, Field, GpuIdentity, NVIDIA_VENDOR_ID,
};
use crate::patch::{Held, Inspection, Site, Target};
use crate::paths::Paths;
use crate::sites::{self, d3dmetal_original};
use crate::yaagl::YaaglInstall;
use crate::yaagl::settings::{DxgiOptions, DxmtConf, NvidiaMode};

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

const WINE_NAMES_MAC: &str = "Wine reports this Mac's own GPU, as Metal names it.";
const DXMT_NAMES_MAC: &str = "DXMT reports this Mac's own GPU, as Metal names it.";
const D3DMETAL_NAME_FROM_BOTTLE: &str =
    "D3DMetal takes the card's name from a bottle's D3DM_DEVICE_DESCRIPTION.";
const DXMT_PER_BOTTLE: &str =
    "Each bottle sets what DXMT reports, in DXMT_CONFIG and DXMT_ENABLE_NVEXT.";
const NVAPI_OFF: &str = "NVAPI finds no NVIDIA GPU, because DXMT's NVIDIA mode is off.";
const NO_D3DMETAL: &str = "This CrossOver has no D3DMetal.";
const NO_DXMT: &str = "This runner has no DXMT.";
const NO_WINE: &str = "This runner's Wine libraries were not found.";
const NO_CROSSOVER: &str = "No CrossOver was found, so the Wine this bottle runs is unknown.";
const NO_BACKEND: &str = "This bottle sets no graphics backend.";
const NO_NVAPI_IN_BOTTLE: &str = "nvapi64.dll is not in the bottle, so games find no NVAPI.";
const NOT_GPTK_NVAPI: &str =
    "The bottle's nvapi64.dll is not a GPTK folder's, so what it answers is unknown.";
/// NVAPI's library, named the same in a bottle and in each backend.
const NVAPI_DLL: &str = "nvapi64.dll";
/// Where a Wine placeholder DLL carries its mark: in the DOS stub, right
/// after the 64-byte DOS header.
const PLACEHOLDER_AT: usize = 0x40;
const PLACEHOLDER_MARK: &[u8] = b"Wine placeholder DLL";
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
    /// The engine's sentence when this row tells games another card or
    /// driver than the Wine device list it runs under (rule 6). `None` when
    /// they agree, on Wine's row itself and where either side is unknown.
    pub disagreement: Option<String>,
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
            disagreement: None,
        }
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
    Unknown(String),
}

/// Builds a binary's sites for an identity and the other forms it accepts.
type SitesFor = fn(&GpuIdentity, &[EarlierIdentity]) -> crate::error::Result<Vec<Site>>;

/// Every identity a binary built by `sites_for` may hold besides `own`:
/// the other runner kind's, then each in `earlier`. One that cannot be
/// written into the binary, such as Yaagl's branch into D3DMetal, is none
/// of its forms.
fn other_forms(
    sites_for: SitesFor,
    own: &GpuIdentity,
    earlier: &[EarlierIdentity],
) -> Vec<EarlierIdentity> {
    [GpuIdentity::CROSSOVER, GpuIdentity::YAAGL]
        .into_iter()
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

fn seen(path: &Path, sites_for: SitesFor, own: &GpuIdentity, earlier: &[EarlierIdentity]) -> Seen {
    let name = file_name(path);
    let data = match read(path) {
        Ok(data) => data,
        Err(why) => return Seen::Unknown(why),
    };
    let forms = other_forms(sites_for, own, earlier);
    let sites = match sites_for(own, &forms) {
        Ok(sites) => sites,
        Err(e) => return Seen::Unknown(e.to_string()),
    };
    match Inspection::of(data, &sites).held() {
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
        Err(reason) => Seen::Unknown(format!("{name}: {reason}.")),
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

/// Wine's device list: the card from winemac.so, the driver from win32u.so,
/// both where the runner's `targets` place them.
fn wine_devices(
    targets: crate::error::Result<Vec<Target>>,
    winemac_sites: SitesFor,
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
    let (Some(winemac), Some(win32u)) = (binary(WINEMAC), binary(WIN32U)) else {
        return LayerReport::unknown(Layer::WineDevices, None, None, NO_WINE);
    };
    let (winemac, win32u) = (winemac.as_path(), win32u.as_path());
    let source = Some(winemac.to_path_buf());
    let identity = match seen(winemac, winemac_sites, own, earlier) {
        Seen::Identity { identity, .. } => identity,
        Seen::Original => {
            return LayerReport::unknown(Layer::WineDevices, None, source, WINE_NAMES_MAC);
        }
        Seen::Unknown(why) => return LayerReport::unknown(Layer::WineDevices, None, source, why),
    };
    // win32u.so writes its string for NVIDIA cards only, which Wine reports
    // only once winemac.so names one.
    let driver = match seen(win32u, sites::win32u, own, earlier) {
        Seen::Original => Some(until_nul(sites::WIN32U_ORIGINAL_DRIVER)),
        Seen::Identity { identity, .. } => identity.driver.windows_string().ok(),
        Seen::Unknown(_) => None,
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
        disagreement: None,
    }
}

/// What a D3DMetal binary answers, by the form its sites hold.
struct D3dmetalAnswers {
    device_id: Option<u16>,
    nvapi_name: String,
    driver: DriverVersion,
    branch: String,
    driver_string: String,
}

impl D3dmetalAnswers {
    fn original() -> D3dmetalAnswers {
        use d3dmetal_original as og;
        D3dmetalAnswers {
            device_id: u16::try_from(og::TABLE_DEVICE_ID).ok(),
            nvapi_name: until_nul(og::NVAPI_NAME),
            driver: DriverVersion(og::DRIVER),
            branch: until_nul(og::BRANCH),
            driver_string: until_nul(og::DRIVER_STRING),
        }
    }

    /// `identity`'s answers, with the vendor's where its writer left a field.
    fn of(identity: &GpuIdentity, untouched: &[Field]) -> D3dmetalAnswers {
        let original = D3dmetalAnswers::original();
        D3dmetalAnswers {
            device_id: if untouched.contains(&Field::D3DMetalTableDeviceId) {
                original.device_id
            } else {
                Some(identity.device_id)
            },
            nvapi_name: identity.nvapi_name.to_owned(),
            driver: identity.driver,
            branch: if untouched.contains(&Field::D3DMetalBranch) {
                original.branch
            } else {
                identity.branch.to_owned()
            },
            driver_string: identity
                .driver
                .windows_string()
                .unwrap_or(original.driver_string),
        }
    }
}

/// D3DMetal's DXGI and NVAPI rows for the GPTK folder `gptk`.
fn d3dmetal(paths: &Paths, install: &CrossOverInstall, gptk: &GptkDir) -> [LayerReport; 2] {
    let backend = Some(Backend::D3DMetal);
    let own = &GpuIdentity::CROSSOVER;
    let target = match install.d3dmetal_target(paths, gptk, own) {
        Ok(target) => target,
        Err(e) => {
            let why = e.to_string();
            return [
                LayerReport::unknown(Layer::Dxgi, backend.clone(), None, why.clone()),
                LayerReport::unknown(Layer::Nvapi, backend, None, why),
            ];
        }
    };
    let binary = target.installed.binary;
    let source = Some(binary.clone());
    let answers = match seen(&binary, sites::d3dmetal, own, CROSSOVER_EARLIER) {
        Seen::Original => D3dmetalAnswers::original(),
        Seen::Identity {
            identity,
            untouched,
        } => D3dmetalAnswers::of(&identity, untouched),
        Seen::Unknown(why) => {
            return [
                LayerReport::unknown(Layer::Dxgi, backend.clone(), source.clone(), why.clone()),
                LayerReport::unknown(Layer::Nvapi, backend, source, why),
            ];
        }
    };
    [
        LayerReport {
            // DXGIAdapter reports the vendor table's NVIDIA entry.
            vendor_id: Some(NVIDIA_VENDOR_ID),
            device_id: answers.device_id,
            driver: Some(answers.driver_string),
            ..LayerReport::unknown(
                Layer::Dxgi,
                backend.clone(),
                source.clone(),
                D3DMETAL_NAME_FROM_BOTTLE,
            )
        },
        LayerReport {
            layer: Layer::Nvapi,
            backend,
            source,
            card: Some(answers.nvapi_name),
            vendor_id: None,
            device_id: None,
            driver: Some(nvapi_driver(answers.driver, &answers.branch)),
            why_unknown: None,
            disagreement: None,
        },
    ]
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
    let crossover = &GpuIdentity::CROSSOVER;
    let (card, driver) = match nvapi::inspect(&data, crossover) {
        NvapiState::Original => (
            until_nul(nvapi::SHIPPED_NAME),
            nvapi_driver(nvapi::SHIPPED_DRIVER, nvapi::SHIPPED_BRANCH),
        ),
        NvapiState::Patched => (
            crossover.nvapi_name.to_owned(),
            nvapi_driver(crossover.driver, crossover.branch),
        ),
        NvapiState::Unrecognised { why } => return unknown(format!("{name}: {why}.")),
    };
    LayerReport {
        card: Some(card),
        driver: Some(driver),
        why_unknown: None,
        ..unknown(String::new())
    }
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
        card: name,
        vendor_id,
        device_id,
        driver: None,
        disagreement: None,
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
    GamesSee { layers }
}

pub(crate) fn crossover(paths: &Paths, install: &CrossOverInstall) -> GamesSee {
    let own = &GpuIdentity::CROSSOVER;
    let earlier = CROSSOVER_EARLIER;
    let mut layers = vec![wine_devices(
        install.wine_targets(paths, own),
        sites::winemac,
        own,
        earlier,
    )];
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
        layers.extend(d3dmetal(paths, install, gptk));
    }
    match install
        .dxmt_dir
        .as_ref()
        .and(Place::crossover(paths, install))
    {
        Some(place) => {
            layers.push(LayerReport::unknown(
                Layer::Dxgi,
                Some(Backend::Dxmt),
                None,
                DXMT_PER_BOTTLE,
            ));
            layers.push(dxmt_nvapi(&place.nvapi_in(&place.dir), None));
        }
        None => layers.extend(no_dxmt()),
    }
    in_order(judged_by_first(layers))
}

pub(crate) fn yaagl(paths: &Paths, install: &YaaglInstall) -> GamesSee {
    let own = &GpuIdentity::YAAGL;
    let mut layers = vec![wine_devices(
        install.wine_targets(paths, own),
        sites::yaagl_winemac,
        own,
        &[],
    )];
    let place = Place::yaagl(paths, install);
    if place.dir.is_dir() {
        let nvidia = NvidiaMode::on(&install.nvidia_mode(paths));
        layers.push(yaagl_dxgi(&install.dxmt_conf(paths), &nvidia));
        layers.push(dxmt_nvapi(&place.nvapi_in(&place.dir), Some(nvidia)));
    } else {
        layers.extend(no_dxmt());
    }
    in_order(judged_by_first(layers))
}

/// Every identity Cuvee knows a Wine to hold: each runner kind's, then
/// those earlier tools wrote.
fn known_identities() -> impl Iterator<Item = GpuIdentity> {
    [GpuIdentity::CROSSOVER, GpuIdentity::YAAGL]
        .into_iter()
        .chain(CROSSOVER_EARLIER.iter().map(|e| e.identity.clone()))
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

/// How `row` disagrees with `wine`, by rule 6.
fn disagreement(row: &LayerReport, wine: &LayerReport) -> Option<String> {
    if row.layer == Layer::WineDevices {
        return None;
    }
    let wine_card = wine.card.as_deref()?;
    // Wine's row names one of the identities Cuvee knows, and those that
    // share a name share their NVAPI name too.
    let identity = known_identities().find(|i| i.name == wine_card)?;
    let layer = layer_name(row.layer);
    let mut said = Vec::new();
    match (
        row.vendor_id.zip(row.device_id),
        wine.vendor_id.zip(wine.device_id),
    ) {
        (Some(ours), Some(wine_ids)) if ours != wine_ids => said.push(format!(
            "{layer} reports device {}, while Wine reports {}.",
            pci(ours.0, ours.1),
            pci(wine_ids.0, wine_ids.1)
        )),
        _ => {
            let expected = match row.layer {
                Layer::Nvapi => identity.nvapi_name,
                _ => identity.name,
            };
            if let Some(card) = &row.card
                && card != expected
            {
                said.push(format!("{layer} says {card}, while Wine says {expected}."));
            }
        }
    }
    if let (Some(ours), Some(wine_driver)) = (&row.driver, &wine.driver)
        && let (Some(a), Some(b)) = (driver_number(ours), driver_number(wine_driver))
        && a != b
    {
        said.push(format!(
            "{layer} reports driver {ours}, while Wine reports {wine_driver}."
        ));
    }
    (!said.is_empty()).then(|| said.join(" "))
}

/// `row` with what it disagrees with in `wines`, the Wine rows it may run
/// under, each distinct sentence once.
fn judged(row: LayerReport, wines: &[&LayerReport]) -> LayerReport {
    let mut said: Vec<String> = Vec::new();
    for wine in wines {
        if let Some(sentence) = disagreement(&row, wine)
            && !said.contains(&sentence)
        {
            said.push(sentence);
        }
    }
    LayerReport {
        disagreement: (!said.is_empty()).then(|| said.join(" ")),
        ..row
    }
}

/// A runner's `layers`, Wine's row first, each judged against it.
fn judged_by_first(layers: Vec<LayerReport>) -> Vec<LayerReport> {
    let Some(wine) = layers.first().cloned() else {
        return layers;
    };
    layers
        .into_iter()
        .map(|row| judged(row, &[&wine]))
        .collect()
}

/// Each CrossOver's Wine row, by its app.
struct Wines<'a>(Vec<(&'a Path, LayerReport)>);

impl Wines<'_> {
    /// `row` judged against the Wine of the CrossOver at `app`, or of each
    /// one for a row read from the bottle alone.
    fn judge(&self, row: LayerReport, app: Option<&Path>) -> LayerReport {
        let wines: Vec<&LayerReport> = self
            .0
            .iter()
            .filter(|(own, _)| app.is_none_or(|app| *own == app))
            .map(|(_, wine)| wine)
            .collect();
        judged(row, &wines)
    }
}

/// `rows` read from each CrossOver, as one row when they agree apart from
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

/// D3DMetal's DXGI `row` with the bottle's D3DM_DEVICE_ID and
/// D3DM_DEVICE_DESCRIPTION, which D3DMetal takes over its own.
fn with_d3dmetal_settings(row: LayerReport, settings: &GpuSettings) -> LayerReport {
    let name = settings.d3dmetal_name.clone().filter(|n| !n.is_empty());
    if settings.d3dmetal_id.is_none() && name.is_none() {
        return row;
    }
    LayerReport {
        source: Some(settings.config.clone()),
        device_id: match &settings.d3dmetal_id {
            Some(text) => d3dmetal_device_id(text),
            None => row.device_id,
        },
        why_unknown: if name.is_some() {
            None
        } else {
            row.why_unknown.clone()
        },
        card: name.or_else(|| row.card.clone()),
        ..row
    }
}

/// The DXGI rows of a bottle with `settings`, run by one of `installs`.
fn bottle_dxgi(
    paths: &Paths,
    installs: &[CrossOverInstall],
    settings: &GpuSettings,
    wines: &Wines,
) -> Vec<LayerReport> {
    let backend = Some(settings.backend.clone());
    match &settings.backend {
        Backend::D3DMetal => {
            let rows: Vec<LayerReport> = current_gptk(installs)
                .map(|(install, gptk)| {
                    let [dxgi, _] = d3dmetal(paths, install, gptk);
                    wines.judge(with_d3dmetal_settings(dxgi, settings), Some(&install.app))
                })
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
        Backend::Dxmt if installs.iter().any(|i| i.dxmt_dir.is_some()) => {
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
            vec![wines.judge(row, None)]
        }
        Backend::Dxmt => vec![LayerReport::unknown(Layer::Dxgi, backend, None, NO_DXMT)],
        Backend::Other(name) => vec![LayerReport::unknown(
            Layer::Dxgi,
            backend.clone(),
            None,
            format!("This bottle runs games with {name}, whose DXGI Cuvee does not read."),
        )],
        Backend::Unset => vec![LayerReport::unknown(Layer::Dxgi, backend, None, NO_BACKEND)],
    }
}

/// Each install's current GPTK folder, the one a D3DMetal bottle runs.
fn current_gptk(
    installs: &[CrossOverInstall],
) -> impl Iterator<Item = (&CrossOverInstall, &GptkDir)> {
    installs.iter().filter_map(|install| {
        let current = gptk_install::current_dir(install)?;
        install
            .gptk
            .iter()
            .find(|gptk| gptk.dir == current)
            .map(|gptk| (install, gptk))
    })
}

/// The NVAPI rows of the bottle at `bottle`.
///
/// What a game loads is the bottle's `system32` copy of nvapi64.dll. A Wine
/// placeholder there makes Wine's loader take the backend's own builtin
/// instead: DXMT's nvapi64.dll for DXMT, GPTK's for D3DMetal, from the
/// current GPTK folder. A real DLL there is loaded itself, and without one
/// games find no NVAPI. This was checked with a `+loaddll` trace on
/// CrossOver Preview.
fn bottle_nvapi(
    paths: &Paths,
    installs: &[CrossOverInstall],
    bottle: &Path,
    settings: &GpuSettings,
    wines: &Wines,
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
    let placeholder =
        data.get(PLACEHOLDER_AT..PLACEHOLDER_AT + PLACEHOLDER_MARK.len()) == Some(PLACEHOLDER_MARK);
    let nvidia = Some(Ok(settings.nvidia_extension));
    match &settings.backend {
        Backend::D3DMetal => {
            let nvapi = |install: &CrossOverInstall, gptk: &GptkDir| {
                let [_, row] = d3dmetal(paths, install, gptk);
                wines.judge(row, Some(&install.app))
            };
            let rows: Vec<LayerReport> = if placeholder {
                current_gptk(installs)
                    .map(|(install, gptk)| nvapi(install, gptk))
                    .collect()
            } else {
                installs
                    .iter()
                    .flat_map(|install| install.gptk.iter().map(move |gptk| (install, gptk)))
                    .filter(|(_, gptk)| {
                        fs::read(gptk_mirror::source(&gptk.dir, NVAPI_DLL))
                            .is_ok_and(|own| own == data)
                    })
                    .map(|(install, gptk)| nvapi(install, gptk))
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
            let rows: Vec<LayerReport> = installs
                .iter()
                .filter(|install| install.dxmt_dir.is_some())
                .filter_map(|install| Some((install, Place::crossover(paths, install)?)))
                .map(|(install, place)| {
                    let row = dxmt_nvapi(&place.nvapi_in(&place.dir), nvidia.clone());
                    wines.judge(row, Some(&install.app))
                })
                .collect();
            if rows.is_empty() {
                vec![LayerReport::unknown(Layer::Nvapi, backend, None, NO_DXMT)]
            } else {
                agreed(rows)
            }
        }
        Backend::Dxmt => vec![wines.judge(dxmt_nvapi(&system32, nvidia), None)],
        Backend::Other(name) => vec![unknown(format!(
            "This bottle runs games with {name}, whose NVAPI Cuvee does not read."
        ))],
        Backend::Unset => vec![unknown(NO_BACKEND.to_owned())],
    }
}

/// What each layer of the bottle at `bottle`, with `settings`, tells a
/// game. A bottle names no CrossOver, so Wine is read from every one of
/// `installs`, as one row while they agree.
pub(crate) fn bottle(
    paths: &Paths,
    installs: &[CrossOverInstall],
    bottle: &Path,
    settings: &GpuSettings,
) -> GamesSee {
    let own = &GpuIdentity::CROSSOVER;
    let wines = Wines(
        installs
            .iter()
            .map(|install| {
                let wine = wine_devices(
                    install.wine_targets(paths, own),
                    sites::winemac,
                    own,
                    CROSSOVER_EARLIER,
                );
                (install.app.as_path(), wine)
            })
            .collect(),
    );
    let wine: Vec<LayerReport> = wines.0.iter().map(|(_, row)| row.clone()).collect();
    let mut layers = if wine.is_empty() {
        vec![LayerReport::unknown(
            Layer::WineDevices,
            None,
            None,
            NO_CROSSOVER,
        )]
    } else {
        agreed(wine)
    };
    layers.extend(bottle_dxgi(paths, installs, settings, &wines));
    layers.extend(bottle_nvapi(paths, installs, bottle, settings, &wines));
    in_order(layers)
}

#[cfg(test)]
mod tests;

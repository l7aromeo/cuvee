//! CrossOver bottles: the graphics backend each uses, and the DXGI identity
//! a backend takes from the bottle's environment.
//!
//! D3DMetal reads D3DM_DEVICE_ID and D3DM_DEVICE_DESCRIPTION. DXMT takes
//! its options from DXMT_CONFIG, `key=value` pieces joined by `;`; it
//! reports NVIDIA by itself once its NVIDIA extension is on, so only the
//! device id and name are set. Values a bottle sets itself always win, and
//! unset removes only values that are exactly what set would write, for
//! either backend, whichever the bottle uses by then. A bottle holds one
//! card: set first takes out what it wrote for any other card, and a bottle
//! reads as the card whose every setting it holds.

use crate::fsx::fs;
use std::path::{Path, PathBuf};

use cuvee_cpu::settings::{Frames, OWN_FRAME_GENERATION, OWN_FRAMES};

use crate::error::{Error, Result};
use crate::fsx;
use crate::gptk::mirror::{Copier, MirroredDll};
use crate::identity::{Card, GpuIdentity};
use crate::report::FileState;
use crate::runner::{Arch, RunnerKind};

const CONFIG_FILE: &str = "cxbottle.conf";
const ENV_SECTION: &str = "[EnvironmentVariables]";
/// The section naming the bottle's Wine, as `bin/wine` reads it.
const BOTTLE_SECTION: &str = "[Bottle]";
/// The Wine a bottle runs: `bin/wine` takes `arm64` as an Arm bottle and
/// any other value, or none, as Intel.
const WINE_ARCH_KEY: &str = "WineArch";
const WINE_ARCH_ARM: &str = "arm64";
const BACKEND_KEY: &str = "CX_GRAPHICS_BACKEND";
pub(crate) const D3DMETAL_ID_KEY: &str = "D3DM_DEVICE_ID";
pub(crate) const D3DMETAL_NAME_KEY: &str = "D3DM_DEVICE_DESCRIPTION";
/// The vendor id D3DMetal reports instead of the one it picks.
pub(crate) const D3DMETAL_VENDOR_KEY: &str = "D3DM_VENDOR_ID";
/// Where D3DMetal looks for nvngx.dll instead of the bottle's `system32`.
pub(crate) const D3DMETAL_NVNGX_PATH_KEY: &str = "D3DM_NVNGX_PATH";
pub(crate) const DXMT_CONFIG_KEY: &str = "DXMT_CONFIG";
/// DXMT presents the GPU as NVIDIA only with this set to "1".
pub(crate) const DXMT_NVIDIA_SWITCH: (&str, &str) = ("DXMT_ENABLE_NVEXT", "1");
const DXMT_ID_OPTION: &str = "dxgi.customDeviceId";
const DXMT_NAME_OPTION: &str = "dxgi.customDeviceDesc";
const DXMT_OPTION_SEPARATOR: char = ';';

mod switch;
pub(crate) use switch::{METALFX, METALFX_KEY, NVIDIA_EXTENSION, Switch, SwitchStep};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Backend {
    D3DMetal,
    Dxmt,
    /// Any other name, such as CX_GRAPHICS_BACKEND `dxvk` or `wined3d`.
    Other(String),
    /// The bottle does not choose one.
    Unset,
}

/// The other backends CrossOver's Graphics menu offers, by the key a bottle
/// writes and the name people know them by: CrossOver's `bottlewrapper`
/// knows `dxvk` and `wined3d` beside D3DMetal and DXMT. The menu calls
/// wined3d "Wine", which in a sentence about Wine reads as Wine itself, so
/// it goes by Wine's own name for it.
const OTHER_BACKEND_TITLES: [(&str, &str); 2] = [("dxvk", "DXVK"), ("wined3d", "WineD3D")];

impl Backend {
    /// The backend's name as people read it, for a backend CrossOver knows;
    /// the key as written for any other.
    pub fn title(&self) -> String {
        match self {
            Backend::D3DMetal => "D3DMetal".into(),
            Backend::Dxmt => "DXMT".into(),
            Backend::Other(key) => OTHER_BACKEND_TITLES
                .iter()
                .find(|(known, _)| known == key)
                .map_or_else(|| key.clone(), |(_, title)| (*title).to_owned()),
            Backend::Unset => "No backend set".into(),
        }
    }

    /// The backend a runner names in its settings, where CrossOver and
    /// Yaagl's launcher use the same names.
    pub fn from_name(name: &str) -> Backend {
        match name {
            "d3dmetal" => Backend::D3DMetal,
            "dxmt" => Backend::Dxmt,
            other => Backend::Other(other.to_owned()),
        }
    }
}

/// How a bottle's identity settings compare to one identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BottleIdentity {
    /// Every setting holds the identity.
    Set,
    /// Every setting is present, some with the bottle's own values, which
    /// are kept.
    OwnValues {
        keys: Vec<String>,
    },
    /// Some settings are present, these are missing.
    Partial {
        missing: Vec<String>,
    },
    NotSet,
    /// The bottle's backend takes no identity from its settings.
    NotApplicable {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bottle {
    pub dir: PathBuf,
    pub name: String,
    pub backend: Backend,
    /// DXMT_ENABLE_NVEXT is "1".
    pub nvidia_extension: bool,
    /// DXMT_ENABLE_NVEXT is "1" because Cuvee added it, as its note in the
    /// bottle's keep folder says, rather than by the bottle's own setting.
    /// Filled by the engine, which knows where the note is kept.
    pub nvidia_extension_added: bool,
    /// Whether the bottle's own `CUVEE_MFG` turns multi frame generation on,
    /// which wins over the switch of the CrossOver it runs in. `None` where
    /// it sets none, or runs no D3DMetal, which makes the frames.
    pub own_frame_generation: Option<bool>,
    /// Whether the bottle's own `CUVEE_MFG_PACING` paces those frames to the
    /// display, which wins over that CrossOver's switch too.
    pub own_frame_pacing: Option<bool>,
    /// Judged against `card`, or, holding none whole, against the card
    /// most of its settings hold (the default card when none does).
    pub identity: BottleIdentity,
    /// The card whose every identity setting the bottle holds.
    pub card: Option<Card>,
    /// Whether the GPU identity's Restore has something to take out of the
    /// bottle: a setting set wrote, for the backend the bottle uses now or
    /// for one it used before.
    pub identity_restorable: bool,
    /// The runner family the bottle belongs to: jobs on a runner take the
    /// bottles of its family.
    pub family: RunnerKind,
    /// The processor the bottle's Wine runs on.
    pub arch: Arch,
    /// Whether the bottle trusts the root of Cuvee's signing chain, which
    /// the GPTK and DXMT DLLs Cuvee signs need. Filled by the engine, which
    /// knows where the root and the records are kept.
    pub trusts_cuvee_ca: FileState,
    /// The NVIDIA DLLs in the bottle's `system32` that Cuvee mirrors, each
    /// with whose copy it is. Filled by the engine, as above.
    pub mirrored_dlls: Vec<MirroredDll>,
    /// The mirrors whose Restore has something to put back in the bottle,
    /// judged as that Restore judges it. Filled by the engine, as above.
    pub restorable: Vec<Copier>,
    /// The card the bottle's `nvapi64.dll` tells when it is DXMT's copy
    /// Cuvee mirrored and holds one of its family's identities; `None` for
    /// any other copy, or one that tells no card Cuvee writes. Filled by the
    /// engine, as above.
    pub dxmt_card: Option<Card>,
    /// Why the bottle's cxbottle.conf could not be read, naming the file and
    /// the error. Nothing else about the bottle is known then, and nothing
    /// may change it until the file can be read.
    pub unreadable: Option<String>,
}

/// What a bottle's settings tell its backend about the GPU, as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GpuSettings {
    /// The bottle's cxbottle.conf.
    pub config: PathBuf,
    /// The processor the bottle's Wine runs on.
    pub arch: Arch,
    pub backend: Backend,
    /// DXMT_ENABLE_NVEXT is "1".
    pub nvidia_extension: bool,
    /// DXMT_ENABLE_NVEXT is written, whatever its value: the bottle DXMT
    /// step keeps a bottle's own value, "0" included.
    pub nvidia_extension_written: bool,
    pub d3dmetal_id: Option<String>,
    pub d3dmetal_name: Option<String>,
    pub d3dmetal_vendor: Option<String>,
    pub d3dmetal_nvngx_path: Option<String>,
    /// D3DM_ENABLE_METALFX as written, D3DMetal's half of DLSS's switch.
    pub metalfx: Option<String>,
    /// DXMT_CONFIG, its `;`-separated options as written.
    pub dxmt_config: Option<String>,
}

impl GpuSettings {
    /// Whether `key`, a variable of D3DMetal's or an option in DXMT_CONFIG,
    /// holds what set writes for one of `family`'s cards. Set replaces such
    /// a value and leaves any other.
    pub(crate) fn holds_a_card(&self, key: &str, family: &[GpuIdentity]) -> bool {
        let options = dxmt_options(self.dxmt_config.as_deref().unwrap_or_default());
        let value = match key {
            D3DMETAL_ID_KEY => self.d3dmetal_id.as_deref(),
            D3DMETAL_NAME_KEY => self.d3dmetal_name.as_deref(),
            _ => options
                .iter()
                .find(|(option, _)| option == key)
                .map(|(_, value)| value.as_str()),
        };
        family
            .iter()
            .flat_map(|card| d3dmetal_wanted(card).into_iter().chain(dxmt_wanted(card)))
            .any(|(wanted, card)| wanted == key && value == Some(card.as_str()))
    }
}

/// The GPU settings of the bottle at `dir`; a bottle without an
/// environment section sets none.
pub(crate) fn gpu_settings(dir: &Path) -> Result<GpuSettings> {
    let conf = Conf::read(dir)?;
    let env = conf.env();
    let value = |key: &str| env.as_ref().and_then(|e| e.value(key)).map(str::to_owned);
    Ok(GpuSettings {
        arch: conf.arch(),
        backend: value(BACKEND_KEY).map_or(Backend::Unset, |name| Backend::from_name(&name)),
        nvidia_extension: value(DXMT_NVIDIA_SWITCH.0).as_deref() == Some(DXMT_NVIDIA_SWITCH.1),
        nvidia_extension_written: value(DXMT_NVIDIA_SWITCH.0).is_some(),
        d3dmetal_id: value(D3DMETAL_ID_KEY),
        d3dmetal_name: value(D3DMETAL_NAME_KEY),
        d3dmetal_vendor: value(D3DMETAL_VENDOR_KEY),
        d3dmetal_nvngx_path: value(D3DMETAL_NVNGX_PATH_KEY),
        metalfx: value(METALFX_KEY),
        dxmt_config: value(DXMT_CONFIG_KEY),
        config: conf.path,
    })
}

/// What set or unset did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BottleChange {
    pub changed: bool,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    /// Settings the bottle has its own values for, left as they are.
    pub kept_own: Vec<String>,
    /// Why nothing was done, when that is not simply "already done".
    pub skipped: Option<String>,
}

pub(crate) fn find(dir: &Path, family: &[GpuIdentity; 4]) -> Result<Vec<Bottle>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(Error::Io {
                path: dir.to_path_buf(),
                source,
            });
        }
    };
    // One whose file cannot be read is listed with the reason rather than
    // left out.
    let mut bottles: Vec<Bottle> = bottle_dirs(entries)
        .map(|p| inspect(&p, family).unwrap_or_else(|e| unreadable(&p, &e)))
        .collect();
    bottles.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(bottles)
}

/// The bottle folders in `dir`, without reading their settings; none when
/// `dir` is missing.
pub(crate) fn dirs(dir: &Path) -> Result<Vec<PathBuf>> {
    match fs::read_dir(dir) {
        Ok(entries) => Ok(bottle_dirs(entries).collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(source) => Err(Error::Io {
            path: dir.to_path_buf(),
            source,
        }),
    }
}

/// The folders among `entries` with a cxbottle.conf of any kind: bottles.
fn bottle_dirs(
    entries: impl Iterator<Item = std::io::Result<fs::DirEntry>>,
) -> impl Iterator<Item = PathBuf> {
    entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| fs::symlink_metadata(p.join(CONFIG_FILE)).is_ok())
}

/// The bottle at `dir` whose settings could not be read, known by its
/// folder name and `error` only.
fn unreadable(dir: &Path, error: &Error) -> Bottle {
    let reason = error.to_string();
    Bottle {
        dir: dir.to_path_buf(),
        name: folder_name(dir),
        backend: Backend::Unset,
        nvidia_extension: false,
        nvidia_extension_added: false,
        own_frame_generation: None,
        own_frame_pacing: None,
        identity: BottleIdentity::NotApplicable {
            reason: reason.clone(),
        },
        card: None,
        identity_restorable: false,
        family: RunnerKind::CrossOver,
        arch: Arch::Intel,
        trusts_cuvee_ca: FileState::Missing,
        mirrored_dlls: Vec::new(),
        restorable: Vec::new(),
        dxmt_card: None,
        unreadable: Some(reason),
    }
}

fn folder_name(dir: &Path) -> String {
    dir.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The bottle at `dir`, judged against each card of its `family`: the card
/// whose every setting it holds, else against the default card.
pub(crate) fn inspect(dir: &Path, family: &[GpuIdentity; 4]) -> Result<Bottle> {
    let conf = Conf::read(dir)?;
    let name = folder_name(dir);
    let Some(env) = conf.env() else {
        return Ok(Bottle {
            dir: dir.to_path_buf(),
            name,
            backend: Backend::Unset,
            nvidia_extension: false,
            nvidia_extension_added: false,
            own_frame_generation: None,
            own_frame_pacing: None,
            identity: BottleIdentity::NotApplicable {
                reason: format!("{CONFIG_FILE} has no {ENV_SECTION} section"),
            },
            card: None,
            identity_restorable: false,
            family: RunnerKind::CrossOver,
            arch: conf.arch(),
            trusts_cuvee_ca: FileState::Missing,
            mirrored_dlls: Vec::new(),
            restorable: Vec::new(),
            dxmt_card: None,
            unreadable: None,
        });
    };
    let backend = env
        .value(BACKEND_KEY)
        .map_or(Backend::Unset, Backend::from_name);
    let nvidia_extension = env.value(DXMT_NVIDIA_SWITCH.0) == Some(DXMT_NVIDIA_SWITCH.1);
    let own = |key: &str| match backend {
        Backend::D3DMetal => env.value(key),
        Backend::Dxmt | Backend::Other(_) | Backend::Unset => None,
    };
    let (generator, on) = OWN_FRAME_GENERATION;
    let own_frame_generation = own(generator).map(|value| value == on);
    // The library paces frames for a value that names nothing.
    let own_frame_pacing =
        own(OWN_FRAMES).map(|value| Frames::named(value) != Some(Frames::Uncapped));
    let judged = |identity: &GpuIdentity| match wanted_for(&backend, nvidia_extension, identity) {
        Err(reason) => BottleIdentity::NotApplicable { reason },
        Ok(wanted) => compare(&wanted, &env.present(&wanted)),
    };
    let card = Card::ALL
        .into_iter()
        .zip(family)
        .find_map(|(card, identity)| (judged(identity) == BottleIdentity::Set).then_some(card));
    // Without a card held whole, the bottle is judged against the card
    // most of its settings hold, the default card when none does.
    let held = |identity: &GpuIdentity| {
        wanted_for(&backend, nvidia_extension, identity).map_or(0, |wanted| {
            let present = env.present(&wanted);
            wanted
                .iter()
                .filter(|(k, v)| present.iter().any(|(pk, pv)| pk == k && pv == v))
                .count()
        })
    };
    let closest = card.unwrap_or_else(|| {
        Card::ALL
            .into_iter()
            .filter(|c| *c != Card::DEFAULT)
            .fold(Card::DEFAULT, |best, c| {
                if held(&family[c.index()]) > held(&family[best.index()]) {
                    c
                } else {
                    best
                }
            })
    });
    let identity = judged(&family[closest.index()]);
    let identity_restorable = take_out(&mut conf.clone(), family).changed;
    Ok(Bottle {
        dir: dir.to_path_buf(),
        name,
        backend,
        nvidia_extension,
        nvidia_extension_added: false,
        own_frame_generation,
        own_frame_pacing,
        identity,
        card,
        identity_restorable,
        family: RunnerKind::CrossOver,
        arch: conf.arch(),
        trusts_cuvee_ca: FileState::Missing,
        mirrored_dlls: Vec::new(),
        restorable: Vec::new(),
        dxmt_card: None,
        unreadable: None,
    })
}

/// Gives the bottle `identity`, first taking out what set wrote for any
/// other identity of its `family`. Only the backend the bottle uses now is
/// served: with none set, CrossOver may still run a game with the backend
/// an earlier set wrote for, which then reads it.
pub(crate) fn set(
    bottle: &Bottle,
    identity: &GpuIdentity,
    family: &[GpuIdentity],
) -> Result<BottleChange> {
    let mut conf = Conf::read(&bottle.dir)?;
    let Some(env) = conf.env() else {
        return Ok(skipped(format!(
            "{CONFIG_FILE} has no {ENV_SECTION} section, so it was left untouched"
        )));
    };
    let nvidia_extension = env.value(DXMT_NVIDIA_SWITCH.0) == Some(DXMT_NVIDIA_SWITCH.1);
    let settings = match env.value(BACKEND_KEY) {
        Some("d3dmetal") => IdentitySettings::D3DMETAL,
        Some("dxmt") if nvidia_extension => IdentitySettings::DXMT,
        Some("dxmt") => return Ok(skipped("DXMT without its NVIDIA extension (DXMT_ENABLE_NVEXT=1) presents no NVIDIA card, so it was left as is".into())),
        Some(other) => {
            return Ok(skipped(format!(
                "{} has no GPU identity setting",
                Backend::from_name(other).title()
            )));
        }
        None => return Ok(skipped("the bottle sets no graphics backend".into())),
    };
    let mut change = settings.take_out(&mut conf, family.iter().filter(|i| *i != identity));
    if let Some(env) = conf.env() {
        let added = (settings.add)(&mut conf, &env, &(settings.wanted)(identity));
        change.changed |= added.changed;
        change.added = added.added;
        // What is no other card's may be this one's.
        change.kept_own = added.kept_own;
    }
    if change.changed {
        conf.write()?;
    }
    Ok(change)
}

/// Takes out what set wrote for any identity of the bottle's `family`, for
/// whichever backend: the bottle may have used another one then.
pub(crate) fn unset(bottle: &Bottle, family: &[GpuIdentity]) -> Result<BottleChange> {
    let mut conf = Conf::read(&bottle.dir)?;
    let change = take_out(&mut conf, family);
    if change.changed {
        conf.write()?;
    }
    Ok(change)
}

/// Takes what set writes for any identity of `family` out of `conf`, for
/// either backend. A file without an environment section holds none of it.
fn take_out(conf: &mut Conf, family: &[GpuIdentity]) -> BottleChange {
    let mut change = IdentitySettings::D3DMETAL.take_out(conf, family);
    let dxmt = IdentitySettings::DXMT.take_out(conf, family);
    change.changed |= dxmt.changed;
    change.removed.extend(dxmt.removed);
    change.kept_own.extend(dxmt.kept_own);
    change
}

/// How a backend takes the identity from a bottle's settings: what it reads
/// there, and how that goes into the file and out of it.
struct IdentitySettings {
    wanted: fn(&GpuIdentity) -> Wanted,
    add: Edit,
    remove: Edit,
}

impl IdentitySettings {
    const D3DMETAL: IdentitySettings = IdentitySettings {
        wanted: d3dmetal_wanted,
        add: Conf::add_env_entries,
        remove: Conf::remove_env_entries,
    };
    const DXMT: IdentitySettings = IdentitySettings {
        wanted: dxmt_wanted,
        add: Conf::add_dxmt_options,
        remove: Conf::remove_dxmt_options,
    };

    /// Takes the settings of every one of `identities` out of `conf`. One
    /// is kept as the bottle's own only when it is none of theirs: what one
    /// identity's removal keeps may be another's.
    fn take_out<'a>(
        &self,
        conf: &mut Conf,
        identities: impl IntoIterator<Item = &'a GpuIdentity>,
    ) -> BottleChange {
        let removals: Vec<BottleChange> = identities
            .into_iter()
            .filter_map(|identity| {
                conf.env()
                    .map(|env| (self.remove)(conf, &env, &(self.wanted)(identity)))
            })
            .collect();
        BottleChange {
            changed: removals.iter().any(|r| r.changed),
            removed: removals.iter().flat_map(|r| r.removed.clone()).collect(),
            kept_own: kept_by_all(&removals),
            ..BottleChange::default()
        }
    }
}

/// The settings every one of `removals` kept as the bottle's own.
fn kept_by_all(removals: &[BottleChange]) -> Vec<String> {
    let Some((first, rest)) = removals.split_first() else {
        return Vec::new();
    };
    first
        .kept_own
        .iter()
        .filter(|key| rest.iter().all(|r| r.kept_own.contains(key)))
        .cloned()
        .collect()
}

fn skipped(reason: String) -> BottleChange {
    BottleChange {
        skipped: Some(reason),
        ..BottleChange::default()
    }
}

/// Settings and the values set would write, in the order it writes them.
type Wanted = Vec<(&'static str, String)>;

/// Adds or removes one identity's settings in a bottle's file.
type Edit = fn(&mut Conf, &Env, &Wanted) -> BottleChange;

fn d3dmetal_wanted(identity: &GpuIdentity) -> Wanted {
    vec![
        // D3DMetal parses the id with strtoull base 0.
        (D3DMETAL_ID_KEY, format!("0x{:04X}", identity.device_id)),
        (D3DMETAL_NAME_KEY, identity.name.to_owned()),
    ]
}

fn dxmt_wanted(identity: &GpuIdentity) -> Wanted {
    vec![
        // DXMT reads four hex digits without prefix.
        (DXMT_ID_OPTION, format!("{:04X}", identity.device_id)),
        // A value with spaces is quoted.
        (DXMT_NAME_OPTION, format!("\"{}\"", identity.name)),
    ]
}

/// What a bottle with this backend should hold, or why it holds nothing.
fn wanted_for(
    backend: &Backend,
    nvidia: bool,
    identity: &GpuIdentity,
) -> std::result::Result<Wanted, String> {
    match backend {
        Backend::D3DMetal => Ok(d3dmetal_wanted(identity)),
        Backend::Dxmt if nvidia => Ok(dxmt_wanted(identity)),
        Backend::Dxmt => Err(
            "DXMT without its NVIDIA extension (DXMT_ENABLE_NVEXT=1) presents no NVIDIA card"
                .into(),
        ),
        Backend::Other(_) => Err(format!("{} has no GPU identity setting", backend.title())),
        Backend::Unset => Err("the bottle sets no graphics backend".into()),
    }
}

fn compare(wanted: &Wanted, present: &[(String, String)]) -> BottleIdentity {
    let value_of = |key: &str| present.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    let missing: Vec<String> = wanted
        .iter()
        .filter(|(k, _)| value_of(k).is_none())
        .map(|(k, _)| (*k).to_owned())
        .collect();
    let own: Vec<String> = wanted
        .iter()
        .filter(|(k, v)| value_of(k).is_some_and(|have| have != v))
        .map(|(k, _)| (*k).to_owned())
        .collect();
    match (missing.len(), own.is_empty()) {
        (0, true) => BottleIdentity::Set,
        (0, false) => BottleIdentity::OwnValues { keys: own },
        (n, _) if n == wanted.len() => BottleIdentity::NotSet,
        _ => BottleIdentity::Partial { missing },
    }
}

/// cxbottle.conf as lines, each with its line ending.
#[derive(Clone)]
struct Conf {
    path: PathBuf,
    lines: Vec<String>,
    newline: &'static str,
}

/// The parsed `[EnvironmentVariables]` section.
struct Env {
    /// Index of the first line after the header.
    start: usize,
    /// `(name, line index, value)` of each entry.
    entries: Vec<(String, usize, String)>,
}

impl Env {
    fn value(&self, name: &str) -> Option<&str> {
        self.entry(name).map(|(_, v)| v)
    }

    fn entry(&self, name: &str) -> Option<(usize, &str)> {
        self.entries
            .iter()
            .find(|(n, _, _)| n == name)
            .map(|(_, i, v)| (*i, v.as_str()))
    }

    /// Present settings among `wanted`, with their values. For DXMT the
    /// settings are options inside DXMT_CONFIG.
    fn present(&self, wanted: &Wanted) -> Vec<(String, String)> {
        let options = dxmt_options(self.value(DXMT_CONFIG_KEY).unwrap_or_default());
        wanted
            .iter()
            .filter_map(|(key, _)| {
                self.value(key)
                    .map(str::to_owned)
                    .or_else(|| {
                        options
                            .iter()
                            .find(|(k, _)| k == key)
                            .map(|(_, v)| v.clone())
                    })
                    .map(|v| ((*key).to_owned(), v))
            })
            .collect()
    }
}

impl Conf {
    fn read(dir: &Path) -> Result<Conf> {
        let path = dir.join(CONFIG_FILE);
        // Only a missing file means no bottle; one that is there but cannot
        // be read, such as a folder, is an error reading it.
        if fs::symlink_metadata(&path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
            return Err(Error::NotBottle {
                path: dir.to_path_buf(),
                why: format!("it has no {CONFIG_FILE}"),
            });
        }
        let text = String::from_utf8(fsx::read(&path)?).map_err(|_| Error::BottleConfig {
            path: path.clone(),
            why: "it is not UTF-8 text".into(),
        })?;
        let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
        Ok(Conf {
            path,
            lines: text.split_inclusive('\n').map(str::to_owned).collect(),
            newline,
        })
    }

    fn write(&self) -> Result<()> {
        fsx::write_atomically(&self.path, self.lines.concat().as_bytes(), None)
    }

    fn env(&self) -> Option<Env> {
        self.section(ENV_SECTION)
    }

    /// The entries of the section headed `header`.
    fn section(&self, header: &str) -> Option<Env> {
        let header = self.lines.iter().position(|l| l.trim() == header)?;
        let start = header + 1;
        let end = self.lines[start..]
            .iter()
            .position(|l| l.trim_start().starts_with('['))
            .map_or(self.lines.len(), |i| start + i);
        let entries = (start..end)
            .filter_map(|i| env_entry(&self.lines[i]).map(|(n, v)| (n, i, v)))
            .collect();
        Some(Env { start, entries })
    }

    /// The processor the bottle's Wine runs on.
    fn arch(&self) -> Arch {
        let arm = self
            .section(BOTTLE_SECTION)
            .is_some_and(|bottle| bottle.value(WINE_ARCH_KEY) == Some(WINE_ARCH_ARM));
        if arm { Arch::Arm } else { Arch::Intel }
    }

    fn env_line(&self, name: &str, value: &str) -> String {
        format!(
            "\"{}\" = \"{}\"{}",
            escape(name),
            escape(value),
            self.newline
        )
    }

    fn add_env_entries(&mut self, env: &Env, wanted: &Wanted) -> BottleChange {
        let mut change = BottleChange::default();
        let mut new_lines = Vec::new();
        for (key, value) in wanted {
            match env.value(key) {
                Some(have) if have != value => change.kept_own.push((*key).to_owned()),
                Some(_) => {}
                None => {
                    new_lines.push(self.env_line(key, value));
                    change.added.push((*key).to_owned());
                }
            }
        }
        change.changed = !new_lines.is_empty();
        self.lines.splice(env.start..env.start, new_lines);
        change
    }

    fn remove_env_entries(&mut self, env: &Env, wanted: &Wanted) -> BottleChange {
        let mut change = BottleChange::default();
        let mut ours: Vec<usize> = Vec::new();
        for (key, value) in wanted {
            if let Some((index, have)) = env.entry(key) {
                if have == value {
                    ours.push(index);
                    change.removed.push((*key).to_owned());
                } else {
                    change.kept_own.push((*key).to_owned());
                }
            }
        }
        ours.sort_unstable();
        for index in ours.into_iter().rev() {
            self.lines.remove(index);
        }
        change.changed = !change.removed.is_empty();
        change
    }

    fn add_dxmt_options(&mut self, env: &Env, wanted: &Wanted) -> BottleChange {
        let mut change = BottleChange::default();
        let entry = env.entry(DXMT_CONFIG_KEY);
        let current = entry.map(|(_, v)| v).unwrap_or_default();
        let mut pieces: Vec<String> = split_options(current);
        let own = dxmt_options(current);
        for (key, value) in wanted {
            match own.iter().find(|(k, _)| k == key) {
                Some((_, have)) if have != value => change.kept_own.push((*key).to_owned()),
                Some(_) => {}
                None => {
                    pieces.push(format!("{key}={value}"));
                    change.added.push((*key).to_owned());
                }
            }
        }
        if change.added.is_empty() {
            return change;
        }
        let line = self.env_line(
            DXMT_CONFIG_KEY,
            &pieces.join(&DXMT_OPTION_SEPARATOR.to_string()),
        );
        match entry {
            Some((index, _)) => self.lines[index] = line,
            None => self.lines.insert(env.start, line),
        }
        change.changed = true;
        change
    }

    fn remove_dxmt_options(&mut self, env: &Env, wanted: &Wanted) -> BottleChange {
        let mut change = BottleChange::default();
        let Some((index, current)) = env.entry(DXMT_CONFIG_KEY) else {
            return change;
        };
        let mut kept = Vec::new();
        for piece in split_options(current) {
            let ours = option(&piece).and_then(|(k, v)| {
                wanted
                    .iter()
                    .find(|(wk, _)| *wk == k)
                    .map(|(wk, wv)| (*wk, *wv == v))
            });
            match ours {
                Some((key, true)) => change.removed.push(key.to_owned()),
                Some((key, false)) => {
                    change.kept_own.push(key.to_owned());
                    kept.push(piece);
                }
                None => kept.push(piece),
            }
        }
        if change.removed.is_empty() {
            return change;
        }
        if kept.is_empty() {
            self.lines.remove(index);
        } else {
            self.lines[index] = self.env_line(
                DXMT_CONFIG_KEY,
                &kept.join(&DXMT_OPTION_SEPARATOR.to_string()),
            );
        }
        change.changed = true;
        change
    }
}

/// Non-blank pieces of a DXMT_CONFIG value, as written.
fn split_options(value: &str) -> Vec<String> {
    value
        .split(DXMT_OPTION_SEPARATOR)
        .filter(|p| !p.trim().is_empty())
        .map(str::to_owned)
        .collect()
}

/// `(key, value)` of each `key=value` piece, trimmed.
fn dxmt_options(value: &str) -> Vec<(String, String)> {
    split_options(value)
        .iter()
        .filter_map(|p| option(p).map(|(k, v)| (k.to_owned(), v.to_owned())))
        .collect()
}

fn option(piece: &str) -> Option<(&str, &str)> {
    piece.split_once('=').map(|(k, v)| (k.trim(), v.trim()))
}

/// `(name, value)` of an uncommented `"NAME" = "VALUE"` line.
fn env_entry(line: &str) -> Option<(String, String)> {
    let line = line.trim_end_matches(['\r', '\n']);
    let (name, rest) = quoted(line)?;
    let rest = rest.trim_start().strip_prefix('=')?.trim_start();
    let (value, _) = quoted(rest)?;
    Some((name, value))
}

/// A string in double quotes at the start of `text`, unescaped (cxbottle.conf
/// writes `\"` for a quote and `\\` for a backslash), and the text after it.
fn quoted(text: &str) -> Option<(String, &str)> {
    let mut chars = text.char_indices();
    if chars.next()?.1 != '"' {
        return None;
    }
    let mut out = String::new();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => out.push(chars.next()?.1),
            '"' => return Some((out, &text[i + 1..])),
            c => out.push(c),
        }
    }
    None
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests;

//! CrossOver bottles: the graphics backend each uses, and the DXGI identity
//! a backend takes from the bottle's environment.
//!
//! D3DMetal reads D3DM_DEVICE_ID and D3DM_DEVICE_DESCRIPTION. DXMT takes
//! its options from DXMT_CONFIG, `key=value` pieces joined by `;`; it
//! reports NVIDIA by itself once its NVIDIA extension is on, so only the
//! device id and name are set. Values a bottle sets itself always win, and
//! unset removes only values that are exactly what set would write.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::fsx;
use crate::gptk::mirror::MirroredDll;
use crate::identity::GpuIdentity;
use crate::report::FileState;
use crate::runner::RunnerKind;

const CONFIG_FILE: &str = "cxbottle.conf";
const ENV_SECTION: &str = "[EnvironmentVariables]";
const BACKEND_KEY: &str = "CX_GRAPHICS_BACKEND";
pub(crate) const D3DMETAL_ID_KEY: &str = "D3DM_DEVICE_ID";
pub(crate) const D3DMETAL_NAME_KEY: &str = "D3DM_DEVICE_DESCRIPTION";
pub(crate) const DXMT_CONFIG_KEY: &str = "DXMT_CONFIG";
/// DXMT presents the GPU as NVIDIA only with this set to "1".
pub(crate) const DXMT_NVIDIA_SWITCH: (&str, &str) = ("DXMT_ENABLE_NVEXT", "1");
const DXMT_ID_OPTION: &str = "dxgi.customDeviceId";
const DXMT_NAME_OPTION: &str = "dxgi.customDeviceDesc";
const DXMT_OPTION_SEPARATOR: char = ';';

mod nvext;
pub(crate) use nvext::NvidiaSwitch;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Backend {
    D3DMetal,
    Dxmt,
    /// Any other name, such as CX_GRAPHICS_BACKEND `dxvk` or `wined3d`.
    Other(String),
    /// The bottle does not choose one.
    Unset,
}

impl Backend {
    /// The backend a runner names in its settings, where CrossOver and
    /// Yaagl's launcher use the same names.
    pub(crate) fn from_name(name: &str) -> Backend {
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
    pub identity: BottleIdentity,
    /// The runner family the bottle belongs to: jobs on a runner take the
    /// bottles of its family.
    pub family: RunnerKind,
    /// Whether the bottle trusts the root of Cuvee's signing chain, which
    /// the GPTK and DXMT DLLs Cuvee signs need. Filled by the engine, which
    /// knows where the root and the records are kept.
    pub trusts_cuvee_ca: FileState,
    /// The NVIDIA DLLs in the bottle's `system32` that Cuvee mirrors, each
    /// with whose copy it is. Filled by the engine, as above.
    pub mirrored_dlls: Vec<MirroredDll>,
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
    pub backend: Backend,
    /// DXMT_ENABLE_NVEXT is "1".
    pub nvidia_extension: bool,
    /// DXMT_ENABLE_NVEXT is written, whatever its value: the bottle DXMT
    /// step keeps a bottle's own value, "0" included.
    pub nvidia_extension_written: bool,
    pub d3dmetal_id: Option<String>,
    pub d3dmetal_name: Option<String>,
    /// DXMT_CONFIG, its `;`-separated options as written.
    pub dxmt_config: Option<String>,
}

/// The GPU settings of the bottle at `dir`; a bottle without an
/// environment section sets none.
pub(crate) fn gpu_settings(dir: &Path) -> Result<GpuSettings> {
    let conf = Conf::read(dir)?;
    let env = conf.env();
    let value = |key: &str| env.as_ref().and_then(|e| e.value(key)).map(str::to_owned);
    Ok(GpuSettings {
        backend: value(BACKEND_KEY).map_or(Backend::Unset, |name| Backend::from_name(&name)),
        nvidia_extension: value(DXMT_NVIDIA_SWITCH.0).as_deref() == Some(DXMT_NVIDIA_SWITCH.1),
        nvidia_extension_written: value(DXMT_NVIDIA_SWITCH.0).is_some(),
        d3dmetal_id: value(D3DMETAL_ID_KEY),
        d3dmetal_name: value(D3DMETAL_NAME_KEY),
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

pub(crate) fn find(dir: &Path, identity: &GpuIdentity) -> Result<Vec<Bottle>> {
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
    // A folder with a cxbottle.conf of any kind is a bottle; one whose file
    // cannot be read is listed with the reason rather than left out.
    let mut bottles: Vec<Bottle> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| fs::symlink_metadata(p.join(CONFIG_FILE)).is_ok())
        .map(|p| inspect(&p, identity).unwrap_or_else(|e| unreadable(&p, &e)))
        .collect();
    bottles.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(bottles)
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
        identity: BottleIdentity::NotApplicable {
            reason: reason.clone(),
        },
        family: RunnerKind::CrossOver,
        trusts_cuvee_ca: FileState::Missing,
        mirrored_dlls: Vec::new(),
        unreadable: Some(reason),
    }
}

fn folder_name(dir: &Path) -> String {
    dir.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub(crate) fn inspect(dir: &Path, identity: &GpuIdentity) -> Result<Bottle> {
    let conf = Conf::read(dir)?;
    let name = folder_name(dir);
    let Some(env) = conf.env() else {
        return Ok(Bottle {
            dir: dir.to_path_buf(),
            name,
            backend: Backend::Unset,
            nvidia_extension: false,
            nvidia_extension_added: false,
            identity: BottleIdentity::NotApplicable {
                reason: format!("{CONFIG_FILE} has no {ENV_SECTION} section"),
            },
            family: RunnerKind::CrossOver,
            trusts_cuvee_ca: FileState::Missing,
            mirrored_dlls: Vec::new(),
            unreadable: None,
        });
    };
    let backend = env
        .value(BACKEND_KEY)
        .map_or(Backend::Unset, Backend::from_name);
    let nvidia_extension = env.value(DXMT_NVIDIA_SWITCH.0) == Some(DXMT_NVIDIA_SWITCH.1);
    let wanted = wanted_for(&backend, nvidia_extension, identity);
    let identity = match &wanted {
        Err(reason) => BottleIdentity::NotApplicable {
            reason: reason.clone(),
        },
        Ok(wanted) => compare(wanted, &env.present(wanted)),
    };
    Ok(Bottle {
        dir: dir.to_path_buf(),
        name,
        backend,
        nvidia_extension,
        nvidia_extension_added: false,
        identity,
        family: RunnerKind::CrossOver,
        trusts_cuvee_ca: FileState::Missing,
        mirrored_dlls: Vec::new(),
        unreadable: None,
    })
}

pub(crate) fn set(bottle: &Bottle, identity: &GpuIdentity) -> Result<BottleChange> {
    edit(bottle, identity, true)
}

pub(crate) fn unset(bottle: &Bottle, identity: &GpuIdentity) -> Result<BottleChange> {
    edit(bottle, identity, false)
}

fn edit(bottle: &Bottle, identity: &GpuIdentity, add: bool) -> Result<BottleChange> {
    let mut conf = Conf::read(&bottle.dir)?;
    let Some(env) = conf.env() else {
        return Ok(skipped(format!(
            "{CONFIG_FILE} has no {ENV_SECTION} section, so it was left untouched"
        )));
    };
    let backend = env.value(BACKEND_KEY).map(str::to_owned);
    let nvidia_extension = env.value(DXMT_NVIDIA_SWITCH.0) == Some(DXMT_NVIDIA_SWITCH.1);
    let change = match backend.as_deref() {
        Some("d3dmetal") => {
            let wanted = d3dmetal_wanted(identity);
            if add {
                conf.add_env_entries(&env, &wanted)
            } else {
                conf.remove_env_entries(&env, &wanted)
            }
        }
        // Unset also cleans a DXMT bottle whose extension was switched off.
        Some("dxmt") if nvidia_extension || !add => {
            let wanted = dxmt_wanted(identity);
            if add {
                conf.add_dxmt_options(&env, &wanted)
            } else {
                conf.remove_dxmt_options(&env, &wanted)
            }
        }
        Some("dxmt") => skipped("DXMT without its NVIDIA extension (DXMT_ENABLE_NVEXT=1) presents no NVIDIA card, so it was left as is".into()),
        other => skipped(format!(
            "backend {} has no GPU identity setting",
            other.unwrap_or("not set")
        )),
    };
    if change.changed {
        conf.write()?;
    }
    Ok(change)
}

fn skipped(reason: String) -> BottleChange {
    BottleChange {
        skipped: Some(reason),
        ..BottleChange::default()
    }
}

/// Settings and the values set would write, in the order it writes them.
type Wanted = Vec<(&'static str, String)>;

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
        Backend::Other(name) => Err(format!("backend {name} has no GPU identity setting")),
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
        let header = self.lines.iter().position(|l| l.trim() == ENV_SECTION)?;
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

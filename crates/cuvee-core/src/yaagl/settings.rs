//! The two settings that give Yaagl's DXMT the identity: options in the
//! launcher's dxmt.conf, and DXMT's NVIDIA mode in the prefix's environment.
//!
//! A value the user set wins and is reported, even one equal to the
//! identity's. The keep folder records what this engine added, and removal
//! takes out only that, and only while it still holds this engine's value;
//! every other byte of the file stays as it was. A user who had set DXMT's
//! NVIDIA mode or the GPU options before keeps them after a restore.

use crate::fsx::fs;
use std::path::PathBuf;

use crate::fsx;
use crate::identity::GpuIdentity;
use crate::report::{FileReport, FileState, Outcome};
use crate::runner::RunnerKind;
use crate::winereg::{Key, RegFile};

/// DXMT reads options from this file in the folder the launcher points
/// DXMT_CONFIG_FILE at (Yaagl's data folder).
pub(crate) const DXMT_CONF: &str = "dxmt.conf";
pub(crate) const VENDOR_OPTION: &str = "dxgi.customVendorId";
pub(crate) const DEVICE_OPTION: &str = "dxgi.customDeviceId";
pub(crate) const NAME_OPTION: &str = "dxgi.customDeviceDesc";
/// A line starting with this opens a per-executable section; options
/// before the first one apply to every executable.
const SECTION_START: char = '[';

/// The registry key in user.reg whose values Wine puts into every Windows
/// process's environment, where DXMT looks for its NVIDIA switch.
const ENVIRONMENT_KEY: &str = "Environment";
const NVEXT_LINE: &[u8] = b"\"DXMT_ENABLE_NVEXT\"=\"1\"";
const NVEXT_KEY: &str = "DXMT_ENABLE_NVEXT";

/// The options dxmt.conf gets, in the order they are written. DXMT reads
/// ids as exactly four hex digits; a value with spaces is quoted.
fn wanted(identity: &GpuIdentity) -> [(&'static str, String); 3] {
    [
        (VENDOR_OPTION, format!("{:04X}", identity.vendor_id)),
        (DEVICE_OPTION, format!("{:04X}", identity.device_id)),
        (NAME_OPTION, identity.name.to_owned()),
    ]
}

/// The DXGI options of dxmt.conf that apply to every executable, as DXMT
/// reads them, whoever set them; each `None` when the file does not set it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct DxgiOptions {
    pub vendor_id: Option<String>,
    pub device_id: Option<String>,
    pub name: Option<String>,
}

impl DxgiOptions {
    /// The options among `lines`, each read the way DXMT reads a line of
    /// dxmt.conf or a piece of DXMT_CONFIG; a later one wins.
    pub(crate) fn of<'a>(lines: impl IntoIterator<Item = &'a str>) -> DxgiOptions {
        let mut found = DxgiOptions::default();
        for (key, value) in lines.into_iter().filter_map(option) {
            match key.as_str() {
                VENDOR_OPTION => found.vendor_id = Some(value),
                DEVICE_OPTION => found.device_id = Some(value),
                NAME_OPTION => found.name = Some(value),
                _ => {}
            }
        }
        found
    }

    pub(crate) fn sets_any(&self) -> bool {
        self.vendor_id.is_some() || self.device_id.is_some() || self.name.is_some()
    }
}

/// The launcher's dxmt.conf, and where the engine notes what it added.
pub(crate) struct DxmtConf {
    pub path: PathBuf,
    /// Present while the file exists only because the engine created it, so
    /// removing the last option also removes the file.
    pub created_marker: PathBuf,
    /// The options the engine added, one key per line.
    pub added_record: PathBuf,
}

impl DxmtConf {
    fn report(&self, before: FileState, after: FileState, outcome: Outcome) -> FileReport {
        FileReport {
            label: DXMT_CONF.into(),
            path: self.path.clone(),
            before,
            after,
            outcome,
            note: None,
        }
    }

    fn read(&self) -> Result<Option<Lines>, String> {
        match fs::read(&self.path) {
            Ok(bytes) => String::from_utf8(bytes)
                .map(|text| Some(Lines::of(&text)))
                .map_err(|_| format!("{} is not UTF-8 text", self.path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{} could not be read: {e}", self.path.display())),
        }
    }

    pub(crate) fn state(&self, identity: &GpuIdentity) -> FileState {
        match self.read() {
            Ok(None) => FileState::Original,
            Ok(Some(lines)) => match self.added() {
                Ok(added) => lines.state(&wanted(identity), &added),
                Err(reason) => FileState::Unrecognised { reason },
            },
            Err(reason) => FileState::Unrecognised { reason },
        }
    }

    /// The DXGI options the file sets; none when it does not exist.
    pub(crate) fn dxgi_options(&self) -> Result<DxgiOptions, String> {
        let Some(lines) = self.read()? else {
            return Ok(DxgiOptions::default());
        };
        Ok(DxgiOptions::of(
            lines.lines[..lines.global_end()].iter().map(String::as_str),
        ))
    }

    /// The keys the engine added, from the record; none without one.
    pub(crate) fn added(&self) -> Result<Vec<String>, String> {
        match fs::read_to_string(&self.added_record) {
            Ok(text) => Ok(text.lines().map(str::to_owned).collect()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(format!(
                "{} could not be read: {e}",
                self.added_record.display()
            )),
        }
    }

    pub(crate) fn status(&self, identity: &GpuIdentity) -> FileReport {
        let state = self.state(identity);
        self.report(state.clone(), state, Outcome::Unchanged)
    }

    pub(crate) fn set(&self, identity: &GpuIdentity) -> FileReport {
        let before = self.state(identity);
        let outcome = match self.try_set(identity) {
            Ok(true) => Outcome::Patched,
            Ok(false) => Outcome::Unchanged,
            Err(reason) => Outcome::Failed { reason },
        };
        self.report(before, self.state(identity), outcome)
    }

    fn try_set(&self, identity: &GpuIdentity) -> Result<bool, String> {
        let existing = self.read()?;
        let created = existing.is_none();
        let mut lines = existing.unwrap_or_default();
        // What the engine wrote for another card goes, so the option takes
        // this card's value; a value of the user's own stays.
        let target = wanted(identity);
        let others = cards_wanted(|other| other != identity);
        let replaced = lines.remove_global(|key, value| {
            self.added()
                .is_ok_and(|added| added.iter().any(|a| a == key))
                && others.iter().any(|(k, v)| *k == key && *v == value)
                && !target.iter().any(|(k, v)| *k == key && *v == value)
        });
        let present = lines.global_options();
        let new: Vec<(&str, String)> = target
            .into_iter()
            .filter(|(key, _)| !present.iter().any(|(k, _)| k == key))
            .collect();
        if new.is_empty() {
            if replaced {
                fsx::write_atomically(&self.path, lines.text().as_bytes(), None)
                    .map_err(|e| e.to_string())?;
            }
            return Ok(replaced);
        }
        // Recorded before the file is written, so no added line is ever
        // unrecorded.
        let mut added = self.added()?;
        for (key, _) in &new {
            if !added.iter().any(|k| k == key) {
                added.push((*key).to_owned());
            }
        }
        fsx::write_note(&self.added_record, key_lines(&added).as_bytes())?;
        if created {
            fsx::write_note(&self.created_marker, b"")?;
        }
        // At the top: before any per-executable section, so every
        // executable takes them.
        let new = new.iter().map(|(key, value)| lines.option_line(key, value));
        lines.lines.splice(0..0, new.collect::<Vec<_>>());
        fsx::write_atomically(&self.path, lines.text().as_bytes(), None)
            .map_err(|e| e.to_string())?;
        Ok(true)
    }

    pub(crate) fn unset(&self, identity: &GpuIdentity) -> FileReport {
        let before = self.state(identity);
        let outcome = match self.try_unset() {
            Ok(true) => Outcome::Removed,
            Ok(false) => Outcome::Unchanged,
            Err(reason) => Outcome::Failed { reason },
        };
        self.report(before, self.state(identity), outcome)
    }

    /// Takes out what the engine wrote, for whichever card.
    fn try_unset(&self) -> Result<bool, String> {
        let Some(mut lines) = self.read()? else {
            self.forget()?;
            return Ok(false);
        };
        let added = self.added()?;
        let wanted = cards_wanted(|_| true);
        let removed = lines.remove_global(|key, value| {
            added.iter().any(|a| a == key)
                && wanted.iter().any(|(wk, wv)| *wk == key && *wv == value)
        });
        if !removed {
            self.forget()?;
            return Ok(false);
        }
        if self.created_marker.exists() && lines.text().is_empty() {
            fs::remove_file(&self.path)
                .map_err(|e| format!("{} could not be removed: {e}", self.path.display()))?;
        } else {
            fsx::write_atomically(&self.path, lines.text().as_bytes(), None)
                .map_err(|e| e.to_string())?;
        }
        self.forget()?;
        Ok(true)
    }

    /// Drops the notes of what the engine added: after a removal nothing
    /// left in the file is the engine's.
    fn forget(&self) -> Result<(), String> {
        fsx::remove_if_present(&self.added_record)?;
        fsx::remove_if_present(&self.created_marker)
    }
}

/// The options dxmt.conf gets for each of Yaagl's cards `keep` holds.
fn cards_wanted(keep: impl Fn(&GpuIdentity) -> bool) -> Vec<(&'static str, String)> {
    RunnerKind::Yaagl
        .identities()
        .iter()
        .filter(|identity| keep(identity))
        .flat_map(wanted)
        .collect()
}

/// Keys as the record holds them, one per line.
fn key_lines(keys: &[String]) -> String {
    keys.iter().map(|k| format!("{k}\n")).collect()
}

/// A text file as lines, each with its line ending.
#[derive(Default)]
struct Lines {
    lines: Vec<String>,
    newline: &'static str,
}

impl Lines {
    fn of(text: &str) -> Lines {
        Lines {
            lines: text.split_inclusive('\n').map(str::to_owned).collect(),
            newline: if text.contains("\r\n") { "\r\n" } else { "\n" },
        }
    }

    fn text(&self) -> String {
        self.lines.concat()
    }

    /// Index of the first per-executable section, or the end.
    fn global_end(&self) -> usize {
        self.lines
            .iter()
            .position(|l| l.trim_start().starts_with(SECTION_START))
            .unwrap_or(self.lines.len())
    }

    /// Options that apply to every executable; a later line wins, as in DXMT.
    /// Takes out the options before the first section that `drop` picks,
    /// leaving the sections as they are; whether any went.
    fn remove_global(&mut self, drop: impl Fn(&str, &str) -> bool) -> bool {
        let before = self.lines.len();
        // Only options before the first section apply to every executable,
        // so only those can be the engine's; the sections are set aside.
        let mut sections = self.lines.split_off(self.global_end());
        self.lines
            .retain(|line| !option(line).is_some_and(|(k, v)| drop(&k, &v)));
        self.lines.append(&mut sections);
        self.lines.len() != before
    }

    fn global_options(&self) -> Vec<(String, String)> {
        let mut found: Vec<(String, String)> = Vec::new();
        for (key, value) in self.lines[..self.global_end()]
            .iter()
            .filter_map(|l| option(l))
        {
            found.retain(|(k, _)| *k != key);
            found.push((key, value));
        }
        found
    }

    fn option_line(&self, key: &str, value: &str) -> String {
        let newline = if self.newline.is_empty() {
            "\n"
        } else {
            self.newline
        };
        if value.contains(char::is_whitespace) {
            format!("{key} = \"{value}\"{newline}")
        } else {
            format!("{key} = {value}{newline}")
        }
    }

    /// The state against `wanted`, where only keys in `added` can be the
    /// engine's; any other value present is the user's own.
    fn state(&self, wanted: &[(&'static str, String)], added: &[String]) -> FileState {
        let present = self.global_options();
        let value_of = |key: &str| present.iter().find(|(k, _)| k == key).map(|(_, v)| v);
        let own: Vec<String> = wanted
            .iter()
            .filter(|(k, v)| {
                value_of(k).is_some_and(|have| have != v || !added.iter().any(|a| a == k))
            })
            .map(|(k, _)| (*k).to_owned())
            .collect();
        let missing = wanted.iter().filter(|(k, _)| value_of(k).is_none()).count();
        match (missing, own.is_empty()) {
            (0, true) => FileState::Patched,
            (0, false) => FileState::OwnValues { keys: own },
            (n, true) if n == wanted.len() => FileState::Original,
            _ => FileState::PartlyPatched,
        }
    }
}

/// `(key, value)` of an option line, read the way DXMT reads it: a key of
/// letters, digits, `.` and `_`, `=`, and a value up to the first unquoted
/// whitespace with its quotes dropped.
fn option(line: &str) -> Option<(String, String)> {
    let line = line.trim_start();
    let key_len = line
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_'))
        .unwrap_or(line.len());
    let (key, rest) = line.split_at(key_len);
    let rest = rest.trim_start().strip_prefix('=')?.trim_start();
    let mut value = String::new();
    let mut quoted = false;
    for c in rest.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => break,
            c => value.push(c),
        }
    }
    Some((key.to_owned(), value))
}

/// DXMT's NVIDIA mode, as a value of the prefix's HKCU\Environment.
pub(crate) struct NvidiaMode {
    pub user_reg: PathBuf,
    /// Present while the value in user.reg is there because the engine
    /// added it.
    pub added_marker: PathBuf,
}

/// Label of the NVIDIA mode in reports.
pub(crate) const NVIDIA_MODE: &str = "NVIDIA mode";

impl NvidiaMode {
    fn report(&self, before: FileState, after: FileState, outcome: Outcome) -> FileReport {
        FileReport {
            label: NVIDIA_MODE.into(),
            path: self.user_reg.clone(),
            before,
            after,
            outcome,
            note: None,
        }
    }

    /// user.reg and its `[Environment]` key.
    fn read(&self) -> Result<(RegFile, Key), String> {
        let file = RegFile::read(&self.user_reg)?.ok_or_else(|| {
            format!(
                "{} could not be read: it does not exist",
                self.user_reg.display()
            )
        })?;
        let key = file
            .key(ENVIRONMENT_KEY)
            .ok_or_else(|| format!("{} has no [Environment] key", self.user_reg.display()))?;
        Ok((file, key))
    }

    /// The NVIDIA switch's lines in the `[Environment]` key, if it is there.
    fn nvext(file: &RegFile, key: &Key) -> Option<std::ops::Range<usize>> {
        file.value(key, NVEXT_KEY)
    }

    /// Whether DXMT finds its NVIDIA switch on in the prefix: the value is
    /// there and is "1". A prefix not made yet, or without the key, has it
    /// off.
    pub(crate) fn on(&self) -> Result<bool, String> {
        let Some(file) = RegFile::read(&self.user_reg)? else {
            return Ok(false);
        };
        Ok(file
            .key(ENVIRONMENT_KEY)
            .and_then(|key| Self::nvext(&file, &key))
            .is_some_and(|span| file.lines(span) == [NVEXT_LINE.to_vec()]))
    }

    pub(crate) fn state(&self) -> FileState {
        match self.read() {
            Ok((file, key)) => match Self::nvext(&file, &key) {
                None => FileState::Original,
                Some(span)
                    if file.lines(span.clone()) == [NVEXT_LINE.to_vec()]
                        && self.added_marker.exists() =>
                {
                    FileState::Patched
                }
                Some(_) => FileState::OwnValues {
                    keys: vec![NVEXT_KEY.into()],
                },
            },
            Err(_) if !self.user_reg.exists() => FileState::Missing,
            Err(reason) => FileState::Unrecognised { reason },
        }
    }

    pub(crate) fn status(&self) -> FileReport {
        let state = self.state();
        self.report(state.clone(), state, Outcome::Unchanged)
    }

    pub(crate) fn set(&self) -> FileReport {
        let before = self.state();
        let outcome = match before {
            FileState::Original => {
                // Noted before the value is written, so it is never added
                // unnoted.
                let added = fsx::write_note(&self.added_marker, b"")
                    .and_then(|()| self.edit(|file, key| file.add_line(&key, NVEXT_LINE.to_vec())));
                match added {
                    Ok(()) => Outcome::Patched,
                    Err(reason) => Outcome::Failed { reason },
                }
            }
            _ => Outcome::Unchanged,
        };
        self.report(before, self.state(), outcome)
    }

    pub(crate) fn unset(&self) -> FileReport {
        let before = self.state();
        let outcome = match before {
            FileState::Patched => {
                let removed = self
                    .edit(|file, key| {
                        if let Some(span) = Self::nvext(file, &key)
                            && file.lines(span.clone()) == [NVEXT_LINE.to_vec()]
                        {
                            file.remove(span);
                        }
                    })
                    .and_then(|()| fsx::remove_if_present(&self.added_marker));
                match removed {
                    Ok(()) => Outcome::Removed,
                    Err(reason) => Outcome::Failed { reason },
                }
            }
            // The value is gone or now the user's: the note no longer holds.
            FileState::Original | FileState::OwnValues { .. } => {
                match fsx::remove_if_present(&self.added_marker) {
                    Ok(()) => Outcome::Unchanged,
                    Err(reason) => Outcome::Failed { reason },
                }
            }
            _ => Outcome::Unchanged,
        };
        self.report(before, self.state(), outcome)
    }

    fn edit(&self, change: impl FnOnce(&mut RegFile, Key)) -> Result<(), String> {
        let (mut file, key) = self.read()?;
        change(&mut file, key);
        file.write(&self.user_reg)
    }
}

#[cfg(test)]
mod tests;

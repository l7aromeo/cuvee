//! DXMT_ENABLE_NVEXT, the switch that lets DXMT present the GPU as NVIDIA
//! and answer NVAPI. The DXMT bottle step turns it on where the bottle does
//! not set it, and notes that it did, so Restore takes out only that. A
//! value the bottle sets itself is its own and stays, whatever it is.

use std::path::{Path, PathBuf};

use super::{CONFIG_FILE, Conf, DXMT_NVIDIA_SWITCH, ENV_SECTION};
use crate::fsx;
use crate::report::{FileReport, FileState, Outcome};

/// Beside a value of the bottle's own: DXMT reads only "1" as on.
pub(crate) const TURNED_OFF: &str = "NVIDIA extension turned off in this bottle's settings";

/// The switch in one bottle, and the note saying Cuvee added it.
pub(crate) struct NvidiaSwitch {
    /// The bottle's folder.
    pub dir: PathBuf,
    /// In the bottle's keep folder; there while the switch is Cuvee's.
    pub added_record: PathBuf,
}

impl NvidiaSwitch {
    pub(crate) fn new(dir: &Path, added_record: PathBuf) -> NvidiaSwitch {
        NvidiaSwitch {
            dir: dir.to_path_buf(),
            added_record,
        }
    }

    /// The bottle's cxbottle.conf, which holds the switch.
    pub(crate) fn config(&self) -> PathBuf {
        self.dir.join(CONFIG_FILE)
    }

    /// [`FileState::Patched`] when on, [`FileState::Original`] when the
    /// bottle does not set it, [`FileState::OwnValues`] for any other value.
    pub(crate) fn state(&self) -> FileState {
        match self.value() {
            Ok(None) => FileState::Original,
            Ok(Some(value)) if value == DXMT_NVIDIA_SWITCH.1 => FileState::Patched,
            Ok(Some(_)) => FileState::OwnValues {
                keys: vec![DXMT_NVIDIA_SWITCH.0.to_owned()],
            },
            Err(_) if !self.dir.join(CONFIG_FILE).exists() => FileState::Missing,
            Err(reason) => FileState::Unrecognised { reason },
        }
    }

    /// Whether the switch is on because Cuvee added it: its note is there
    /// and the value is still "1".
    pub(crate) fn added(&self) -> bool {
        self.added_record.exists() && self.state() == FileState::Patched
    }

    pub(crate) fn status(&self) -> FileReport {
        let state = self.state();
        self.report(state.clone(), state, Outcome::Unchanged)
    }

    /// Turns the switch on where the bottle does not set it.
    pub(crate) fn set(&self) -> FileReport {
        let before = self.state();
        let outcome = match &before {
            FileState::Original => self.try_set().map_or_else(|o| o, |()| Outcome::Patched),
            FileState::Missing => Outcome::Refused {
                reason: format!("{} does not exist", self.dir.join(CONFIG_FILE).display()),
            },
            FileState::Unrecognised { reason } => Outcome::Refused {
                reason: reason.clone(),
            },
            _ => Outcome::Unchanged,
        };
        self.report(before, self.state(), outcome)
    }

    fn try_set(&self) -> Result<(), Outcome> {
        let failed = |reason: String| Outcome::Failed { reason };
        let mut conf = Conf::read(&self.dir).map_err(|e| failed(e.to_string()))?;
        let Some(env) = conf.env() else {
            return Err(Outcome::Refused {
                reason: format!(
                    "{CONFIG_FILE} has no {ENV_SECTION} section, so it was left untouched"
                ),
            });
        };
        // Noted before the switch is written, so no switch of Cuvee's is
        // ever taken for the bottle's own.
        fsx::write_note(&self.added_record, DXMT_NVIDIA_SWITCH.0.as_bytes()).map_err(failed)?;
        let line = conf.env_line(DXMT_NVIDIA_SWITCH.0, DXMT_NVIDIA_SWITCH.1);
        conf.lines.insert(env.start, line);
        if let Err(e) = conf.write() {
            let back = fsx::remove_if_present(&self.added_record).err();
            return Err(failed(match back {
                None => e.to_string(),
                Some(back) => format!("{e}; the note could not be taken out: {back}"),
            }));
        }
        Ok(())
    }

    /// Takes the switch out when Cuvee added it and it still reads "1";
    /// any other value is the bottle's own and stays.
    pub(crate) fn unset(&self) -> FileReport {
        let before = self.state();
        let outcome = match self.try_unset() {
            Ok(true) => Outcome::Removed,
            Ok(false) => Outcome::Unchanged,
            Err(reason) => Outcome::Failed { reason },
        };
        self.report(before, self.state(), outcome)
    }

    fn try_unset(&self) -> Result<bool, String> {
        if !self.added_record.exists() {
            return Ok(false);
        }
        let mut conf = Conf::read(&self.dir).map_err(|e| e.to_string())?;
        let ours = conf.env().and_then(|env| {
            env.entry(DXMT_NVIDIA_SWITCH.0)
                .filter(|(_, value)| *value == DXMT_NVIDIA_SWITCH.1)
                .map(|(index, _)| index)
        });
        if let Some(index) = ours {
            conf.lines.remove(index);
            conf.write().map_err(|e| e.to_string())?;
        }
        fsx::remove_if_present(&self.added_record)?;
        Ok(ours.is_some())
    }

    /// The switch's value as the bottle sets it.
    fn value(&self) -> Result<Option<String>, String> {
        let conf = Conf::read(&self.dir).map_err(|e| e.to_string())?;
        Ok(conf
            .env()
            .and_then(|env| env.value(DXMT_NVIDIA_SWITCH.0).map(str::to_owned)))
    }

    fn report(&self, before: FileState, after: FileState, outcome: Outcome) -> FileReport {
        let note = matches!(after, FileState::OwnValues { .. }).then(|| TURNED_OFF.to_owned());
        FileReport {
            label: DXMT_NVIDIA_SWITCH.0.into(),
            path: self.dir.join(CONFIG_FILE),
            before,
            after,
            outcome,
            note,
        }
    }
}

#[cfg(test)]
mod tests;

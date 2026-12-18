//! The two switches of CrossOver's per-bottle DLSS setting, in
//! cxbottle.conf's environment: DXMT_ENABLE_NVEXT, which lets DXMT present
//! the GPU as NVIDIA and answer NVAPI, and D3DM_ENABLE_METALFX, which lets
//! D3DMetal look for nvngx.dll and then report NVIDIA. CrossOver writes
//! them as a pair and, loading a bottle, turns either on once the other is.
//!
//! A bottle step turns a switch on where the bottle does not set it, and
//! notes that Cuvee did and which step relies on it. Both the DXMT step and
//! the GPTK step rely on DXMT_ENABLE_NVEXT; Restore of one step takes a
//! switch out only once no other step relies on it. A switch already on
//! when a step comes is not that step's to note, and a value the bottle
//! sets itself is its own and stays, whatever it is.

use std::path::{Path, PathBuf};

use super::{CONFIG_FILE, Conf, DXMT_NVIDIA_SWITCH, ENV_SECTION};
use crate::fsx;
use crate::report::{FileReport, FileState, Outcome};

/// One switch: its key, the value that turns it on, and what a report
/// says beside a value of the bottle's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SwitchKind {
    pub key: &'static str,
    pub on: &'static str,
    pub turned_off: &'static str,
}

/// DXMT_ENABLE_NVEXT. DXMT reads only "1" as on.
pub(crate) const NVIDIA_EXTENSION: SwitchKind = SwitchKind {
    key: DXMT_NVIDIA_SWITCH.0,
    on: DXMT_NVIDIA_SWITCH.1,
    turned_off: "NVIDIA extension turned off in this bottle's settings",
};

/// D3DM_ENABLE_METALFX, with the value CrossOver's DLSS setting writes.
pub(crate) const METALFX: SwitchKind = SwitchKind {
    key: METALFX_KEY,
    on: "1",
    turned_off: "DLSS turned off in this bottle's settings",
};

/// D3DMetal looks for nvngx.dll only when this reads as a number other
/// than 0.
pub(crate) const METALFX_KEY: &str = "D3DM_ENABLE_METALFX";

/// The bottle steps that turn switches on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SwitchStep {
    Dxmt,
    Gptk,
}

impl SwitchStep {
    /// The step's line in a switch's note.
    fn name(self) -> &'static str {
        match self {
            SwitchStep::Dxmt => "dxmt",
            SwitchStep::Gptk => "gptk",
        }
    }

    fn named(line: &str) -> Option<SwitchStep> {
        [SwitchStep::Dxmt, SwitchStep::Gptk]
            .into_iter()
            .find(|step| step.name() == line)
    }

    /// How a report names the step.
    fn title(self) -> &'static str {
        match self {
            SwitchStep::Dxmt => "DXMT",
            SwitchStep::Gptk => "GPTK",
        }
    }
}

/// One switch in one bottle, and the note saying Cuvee added it.
pub(crate) struct Switch {
    pub kind: SwitchKind,
    /// The bottle's folder.
    pub dir: PathBuf,
    /// In the bottle's keep folder; there while the switch is Cuvee's,
    /// naming one step that relies on it per line.
    pub added_record: PathBuf,
}

impl Switch {
    pub(crate) fn new(kind: SwitchKind, dir: &Path, added_record: PathBuf) -> Switch {
        Switch {
            kind,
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
            Ok(Some(value)) if value == self.kind.on => FileState::Patched,
            Ok(Some(_)) => FileState::OwnValues {
                keys: vec![self.kind.key.to_owned()],
            },
            Err(_) if !self.dir.join(CONFIG_FILE).exists() => FileState::Missing,
            Err(reason) => FileState::unrecognised(reason),
        }
    }

    /// Whether the switch is on because Cuvee added it: its note is there
    /// and the value is still on.
    pub(crate) fn added(&self) -> bool {
        self.added_record.exists() && self.state() == FileState::Patched
    }

    /// Whether `step`'s Restore would take the switch out: Cuvee added it,
    /// it is still on, and no other step relies on it.
    pub(crate) fn removed_by(&self, step: SwitchStep) -> bool {
        self.added() && self.steps().is_ok_and(|steps| steps == [step])
    }

    pub(crate) fn status(&self) -> FileReport {
        let state = self.state();
        self.report(state.clone(), state, Outcome::Unchanged, None)
    }

    /// The switch as it is, with `note` saying why a step left it.
    pub(crate) fn left(&self, note: &str) -> FileReport {
        let state = self.state();
        self.report(
            state.clone(),
            state,
            Outcome::Unchanged,
            Some(note.to_owned()),
        )
    }

    /// Turns the switch on for `step` where the bottle does not set it. A
    /// switch another step of Cuvee's turned on gets `step` added to its
    /// note.
    pub(crate) fn set(&self, step: SwitchStep) -> FileReport {
        let before = self.state();
        let outcome = match &before {
            FileState::Original => self.try_set(step).map_or_else(|o| o, |()| Outcome::Patched),
            FileState::Patched => match self.rely(step) {
                Ok(()) => Outcome::Unchanged,
                Err(reason) => Outcome::Failed { reason },
            },
            FileState::Missing => Outcome::Refused {
                reason: format!("{} does not exist", self.dir.join(CONFIG_FILE).display()),
            },
            FileState::Unrecognised { reason, .. } => Outcome::Refused {
                reason: reason.clone(),
            },
            _ => Outcome::Unchanged,
        };
        self.report(before, self.state(), outcome, None)
    }

    fn try_set(&self, step: SwitchStep) -> Result<(), Outcome> {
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
        self.note(&[step]).map_err(failed)?;
        let line = conf.env_line(self.kind.key, self.kind.on);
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

    /// Adds `step` to the note of a switch Cuvee turned on; a switch the
    /// bottle turned on itself stays unnoted.
    fn rely(&self, step: SwitchStep) -> Result<(), String> {
        let mut steps = self.steps()?;
        if steps.is_empty() || steps.contains(&step) {
            return Ok(());
        }
        steps.push(step);
        self.note(&steps)
    }

    /// Takes the switch out for `step` when Cuvee added it, no other step
    /// relies on it and it still reads as on; any other value is the
    /// bottle's own and stays.
    pub(crate) fn unset(&self, step: SwitchStep) -> FileReport {
        let before = self.state();
        let (outcome, note) = match self.try_unset(step) {
            Ok(Unset::Removed) => (Outcome::Removed, None),
            Ok(Unset::Left) => (Outcome::Unchanged, None),
            Ok(Unset::Needed(other)) => (
                Outcome::Unchanged,
                Some(format!(
                    "Kept, since Cuvee's {} step still needs it",
                    other.title()
                )),
            ),
            Err(reason) => (Outcome::Failed { reason }, None),
        };
        self.report(before, self.state(), outcome, note)
    }

    fn try_unset(&self, step: SwitchStep) -> Result<Unset, String> {
        let mut steps = self.steps()?;
        if !steps.contains(&step) {
            return Ok(Unset::Left);
        }
        steps.retain(|s| *s != step);
        if let Some(&other) = steps.first() {
            self.note(&steps)?;
            return Ok(Unset::Needed(other));
        }
        let mut conf = Conf::read(&self.dir).map_err(|e| e.to_string())?;
        let ours = conf.env().and_then(|env| {
            env.entry(self.kind.key)
                .filter(|(_, value)| *value == self.kind.on)
                .map(|(index, _)| index)
        });
        if let Some(index) = ours {
            conf.lines.remove(index);
            conf.write().map_err(|e| e.to_string())?;
        }
        fsx::remove_if_present(&self.added_record)?;
        Ok(if ours.is_some() {
            Unset::Removed
        } else {
            Unset::Left
        })
    }

    /// The steps the note names; none when there is no note. A note that
    /// names no step is the DXMT step's, the one writer before the GPTK
    /// step relied on a switch too.
    fn steps(&self) -> Result<Vec<SwitchStep>, String> {
        let text = match crate::fsx::fs::read_to_string(&self.added_record) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => {
                return Err(format!(
                    "{} could not be read: {e}",
                    self.added_record.display()
                ));
            }
        };
        let steps: Vec<SwitchStep> = text.lines().filter_map(SwitchStep::named).collect();
        Ok(if steps.is_empty() {
            vec![SwitchStep::Dxmt]
        } else {
            steps
        })
    }

    fn note(&self, steps: &[SwitchStep]) -> Result<(), String> {
        let text: String = steps.iter().map(|s| format!("{}\n", s.name())).collect();
        fsx::write_note(&self.added_record, text.as_bytes())
    }

    /// The switch's value as the bottle sets it.
    fn value(&self) -> Result<Option<String>, String> {
        let conf = Conf::read(&self.dir).map_err(|e| e.to_string())?;
        Ok(conf
            .env()
            .and_then(|env| env.value(self.kind.key).map(str::to_owned)))
    }

    fn report(
        &self,
        before: FileState,
        after: FileState,
        outcome: Outcome,
        note: Option<String>,
    ) -> FileReport {
        let note = note.or_else(|| {
            matches!(after, FileState::OwnValues { .. }).then(|| self.kind.turned_off.to_owned())
        });
        FileReport {
            label: self.kind.key.into(),
            path: self.dir.join(CONFIG_FILE),
            before,
            after,
            outcome,
            note,
        }
    }
}

/// What Restore of one step did to a switch.
enum Unset {
    Removed,
    /// Not Cuvee's for this step, or already gone.
    Left,
    /// Still relied on by another step.
    Needed(SwitchStep),
}

#[cfg(test)]
mod tests;

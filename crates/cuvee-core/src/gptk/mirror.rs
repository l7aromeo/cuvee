//! GPTK's NVIDIA DLLs mirrored into a bottle's `system32`, where CrossOver
//! leaves only placeholders and a game looks first.
//!
//! The mirror is not what runs. These DLLs carry Wine's builtin mark, so
//! Wine loads its own copy from the runner's DLL path wherever it finds the
//! file. What reads the file in `system32` is a game checking its
//! signature: Horizon Forbidden West calls WinVerifyTrust on
//! `C:\windows\system32\nvngx.dll`. CrossOver's 1 KB placeholder fails that
//! check and a full copy signed with Cuvee's chain passes, so the mirror
//! stays, and holds the same bytes as the copy that loads.
//!
//! The rules, each tested in `mirror::tests`:
//!
//! 1. Only a DLL whose signature holds goes in: Cuvee's or another's.
//! 2. The file it replaces is kept once, before the first change, and never
//!    when it is a copy signed with Cuvee's chain.
//! 3. What goes in is recorded before it is written, so no written file is
//!    unrecorded; a write that fails puts the record back.
//! 4. Restore puts the kept file back, or removes the DLL when none was
//!    there, only while the file is still what Cuvee wrote. A file that
//!    already is the kept one only loses the record; any other is left as
//!    it is and reported.

use crate::fsx::fs;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use x509_cert::Certificate;

use super::payload::{ARM_WINDOWS_DIR, WINDOWS_DIR, WINE};
use crate::authenticode::{self, SignatureState};
use crate::digest;
use crate::fsx;
use crate::report::{FileReport, FileState, Outcome, WRITTEN_AGAIN_UNCHANGED};
use crate::runner::Arch;

/// Who put a copy in `system32`. Both write the same names, so a bottle
/// that changes backend has one replace the other's copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Copier {
    Gptk,
    Dxmt,
}

impl Copier {
    /// The name people know it by.
    fn name(self) -> &'static str {
        match self {
            Copier::Gptk => "GPTK",
            Copier::Dxmt => "DXMT",
        }
    }

    /// Its word in the record.
    fn tag(self) -> &'static str {
        match self {
            Copier::Gptk => "gptk",
            Copier::Dxmt => "dxmt",
        }
    }

    fn of_tag(tag: &str) -> Option<Copier> {
        [Copier::Gptk, Copier::Dxmt]
            .into_iter()
            .find(|copier| copier.tag() == tag)
    }
}

/// Where a Wine placeholder DLL carries its mark: in the DOS stub, right
/// after the 64-byte DOS header.
pub(crate) const PLACEHOLDER_AT: usize = 0x40;
pub(crate) const PLACEHOLDER_MARK: &[u8] = b"Wine placeholder DLL";

/// True when `data` is the placeholder Wine writes into a prefix's
/// system32 for a builtin DLL, which makes its loader take the builtin.
pub(crate) fn is_wine_placeholder(data: &[u8]) -> bool {
    data.get(PLACEHOLDER_AT..PLACEHOLDER_AT + PLACEHOLDER_MARK.len()) == Some(PLACEHOLDER_MARK)
}

/// One mirrored DLL of a bottle as it is now, and whose copy it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirroredDll {
    pub file: FileReport,
    /// The mirror whose copy it is, as the record says: still there when
    /// `file` reads Patched, replaced since when it reads Reverted. `None`
    /// when neither mirror wrote it, or the record cannot be read.
    pub copier: Option<Copier>,
    /// The copy was replaced by Wine's own placeholder for the DLL, as
    /// CrossOver writes when it updates the bottle for another Wine.
    pub crossover_put_back: bool,
}

/// What a restore of one copier's DLL does, decided before it writes.
enum RestorePlan {
    /// No record names the DLL: only a file kept by a run that stopped
    /// before recording is dropped, and nothing was written over it.
    Unrecorded,
    /// The other copier's copy, left for its own Restore.
    Others(Copier),
    /// Its copy is there: the kept file goes back, or, with none kept, the
    /// copy is removed.
    PutBack { kept: bool },
    /// Replaced since by the very file it replaced: only the record goes.
    Forget,
    /// Replaced since by something else, which is left as it is.
    Replaced,
}

impl RestorePlan {
    /// Whether the plan changes the DLL or what the bottle says of it.
    fn changes(&self) -> bool {
        matches!(self, RestorePlan::PutBack { .. } | RestorePlan::Forget)
    }
}

/// What a restore of one copier's DLL came to.
enum Restored {
    Done(Outcome),
    /// The DLL is the other copier's, and was left.
    Others(Copier),
}

/// One DLL in the record: the digest of what was written, and who wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Written {
    hash: String,
    copier: Copier,
}

/// NVAPI's library, named the same in a bottle and in each backend.
pub(crate) const NVAPI_DLL: &str = "nvapi64.dll";
/// The DLLs mirrored, named the same in a GPTK folder and in `system32`.
pub(crate) const MIRRORED: [&str; 2] = [NVAPI_DLL, "nvngx.dll"];
/// A bottle's Windows system folder, relative to the bottle.
const SYSTEM32: &str = "drive_c/windows/system32";
/// In a bottle's keep folder: the files a mirror replaced, and the record
/// of what it wrote, one `<name> <sha256> <copier>` line per DLL. A line
/// without the copier is GPTK's.
const KEPT_DIR: &str = "system32";
const RECORD: &str = "mirrored";

/// The mirrored DLLs of one bottle.
pub(crate) struct Mirror {
    system32: PathBuf,
    kept: PathBuf,
    record: PathBuf,
}

/// Where `dll` is in the `system32` of the bottle at `bottle`.
pub(crate) fn in_bottle(bottle: &Path, dll: &str) -> PathBuf {
    bottle.join(SYSTEM32).join(dll)
}

/// Where `dll` for bottles of `arch` is in the GPTK folder `gptk`.
pub(crate) fn source(gptk: &Path, dll: &str, arch: Arch) -> PathBuf {
    let folder = match arch {
        Arch::Intel => WINDOWS_DIR,
        Arch::Arm => ARM_WINDOWS_DIR,
    };
    gptk.join(WINE).join(folder).join(dll)
}

/// Whether the GPTK folder `gptk` holds what Arm bottles take from it.
pub(crate) fn serves_arm(gptk: &Path) -> bool {
    MIRRORED
        .iter()
        .all(|dll| source(gptk, dll, Arch::Arm).is_file())
}

impl Mirror {
    /// The mirror of the bottle at `bottle`, keeping what it replaces in
    /// `keep`.
    pub(crate) fn new(bottle: &Path, keep: &Path) -> Mirror {
        Mirror {
            system32: bottle.join(SYSTEM32),
            kept: keep.join(KEPT_DIR),
            record: keep.join(RECORD),
        }
    }

    /// The files a mirror replaces, and those it may create.
    pub(crate) fn written(&self) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let mut existing: Vec<PathBuf> = MIRRORED.iter().map(|d| self.system32.join(d)).collect();
        existing.push(self.record.clone());
        let mut created: Vec<PathBuf> = MIRRORED.iter().map(|d| self.kept.join(d)).collect();
        created.push(self.record.clone());
        (existing, created)
    }

    /// Whether `dll` is the copy Cuvee wrote. It is judged against the
    /// record, not against any CrossOver's GPTK, since bottles are shared
    /// between installs: a copy of an earlier release still reads as
    /// Patched, and Apply, which compares against the source, refreshes it.
    pub(crate) fn state(&self, dll: &str) -> FileState {
        if !self.system32.is_dir() {
            return FileState::Missing;
        }
        let record = match self.read_record() {
            Ok(record) => record,
            Err(reason) => return FileState::unrecognised(reason),
        };
        let Some(written) = record.get(dll) else {
            return FileState::Original;
        };
        match fs::read(self.system32.join(dll)) {
            Ok(data) if digest::sha256_hex(&data) == written.hash => FileState::Patched,
            _ => FileState::Reverted,
        }
    }

    pub(crate) fn status(&self, dll: &str) -> FileReport {
        let state = self.state(dll);
        self.report(dll, state.clone(), state, Outcome::Unchanged)
    }

    /// `dll` as it is now, with whose copy it is.
    pub(crate) fn view(&self, dll: &str) -> MirroredDll {
        let file = self.status(dll);
        let copier = self.copier(dll);
        let crossover_put_back = file.after == FileState::Reverted
            && copier.is_some()
            && fs::read(self.system32.join(dll)).is_ok_and(|data| is_wine_placeholder(&data));
        MirroredDll {
            file,
            copier,
            crossover_put_back,
        }
    }

    /// The mirror whose record names `dll`, whether its copy is still there
    /// or was replaced since: a replaced copy is still that mirror's to put
    /// back, and no other's.
    fn copier(&self, dll: &str) -> Option<Copier> {
        Some(self.read_record().ok()?.get(dll)?.copier)
    }

    /// Whether `copier`'s Restore of the bottle changes anything, decided
    /// as that Restore decides it: it puts back or forgets one of its DLLs,
    /// or takes out the trusted root, which it does once no DLL holds a copy
    /// that needs it. `trusted` is the root's state in the bottle.
    pub(crate) fn restore_has_work(&self, copier: Copier, trusted: &FileState) -> bool {
        let plans = MIRRORED.map(|dll| {
            let changes = self
                .read_record()
                .and_then(|record| self.plan_restore(dll, copier, &record))
                .is_ok_and(|plan| plan.changes());
            (self.state(dll), changes)
        });
        let changes = plans.iter().any(|&(_, changes)| changes);
        let needed = plans
            .iter()
            .any(|(state, changes)| *state == FileState::Patched && !changes);
        changes || (*trusted == FileState::Patched && !needed)
    }

    /// Puts the DLL at `source`, from `copier`, in place of `dll`; `root`
    /// tells copies Cuvee signed apart. Replacing the other copier's copy
    /// says so in the report's note. Its own copy written again with the
    /// same bytes changed nothing, and says that instead.
    pub(crate) fn mirror(
        &self,
        dll: &str,
        source: &Path,
        root: &Certificate,
        copier: Copier,
    ) -> FileReport {
        let before = self.state(dll);
        // Read only for a copy already recorded: any other file gets kept
        // and recorded, a change whatever its bytes.
        let was = (before == FileState::Patched)
            .then(|| fs::read(self.system32.join(dll)).ok())
            .flatten();
        let mut note = None;
        let outcome = match &before {
            FileState::Missing => Outcome::Refused {
                reason: format!("{} does not exist", self.system32.display()),
            },
            FileState::Unrecognised { reason, .. } => Outcome::Refused {
                reason: reason.clone(),
            },
            _ => match self.try_mirror(dll, source, root, copier) {
                Ok(Some(other)) => {
                    note = Some(format!("Replaced {}'s copy.", other.name()));
                    Outcome::Patched
                }
                Ok(None) if was.is_some() && was == fs::read(self.system32.join(dll)).ok() => {
                    note = Some(WRITTEN_AGAIN_UNCHANGED.to_owned());
                    Outcome::Unchanged
                }
                Ok(None) => Outcome::Patched,
                Err(outcome) => outcome,
            },
        };
        FileReport {
            note,
            ..self.report(dll, before, self.state(dll), outcome)
        }
    }

    /// Writes the copy; the other copier whose copy it replaced, if any.
    fn try_mirror(
        &self,
        dll: &str,
        source: &Path,
        root: &Certificate,
        copier: Copier,
    ) -> Result<Option<Copier>, Outcome> {
        let refused = |reason: String| Outcome::Refused { reason };
        let failed = |reason: String| Outcome::Failed { reason };
        let from = copier.name();
        let data = match fs::read(source) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(refused(format!("{from} has no {dll}")));
            }
            Err(e) => {
                return Err(failed(format!(
                    "{} could not be read: {e}",
                    source.display()
                )));
            }
        };
        match authenticode::signature_state(&data, Some(root)) {
            Ok(SignatureState::Ours | SignatureState::Others) => {}
            Ok(SignatureState::Unsigned) => {
                return Err(refused(format!("{from}'s {dll} is not signed")));
            }
            Ok(SignatureState::Invalid { why }) => {
                return Err(refused(format!(
                    "{from}'s {dll} has a broken signature: {why}"
                )));
            }
            Err(e) => return Err(refused(format!("{from}'s {dll} could not be read: {e}"))),
        }
        let file = self.system32.join(dll);
        let written = digest::sha256_hex(&data);
        let record = self.read_record().map_err(failed)?;
        let current = read_if_present(&file).map_err(failed)?;
        let kept = self.kept.join(dll);
        // What a mirror wrote is never kept as an original, whoever signed it.
        let mirrored = current
            .as_deref()
            .map(digest::sha256_hex)
            .and_then(|hash| record.get(dll).filter(|w| w.hash == hash).map(|w| w.copier));
        if let Some(current) = &current
            && current != &data
            && !kept.exists()
            && mirrored.is_none()
            && !signed_by(current, root)
        {
            fsx::copy_atomically(&file, &kept).map_err(|e| failed(e.to_string()))?;
        }
        let replaced = mirrored.filter(|&other| other != copier);
        let mut updated = record.clone();
        updated.insert(
            dll.to_owned(),
            Written {
                hash: written,
                copier,
            },
        );
        self.write_record(&updated).map_err(failed)?;
        // Written again even when it already is this DLL: a mirror applied
        // again is done from scratch.
        if let Err(e) = fsx::write_atomically(&file, &data, None) {
            let back = self.write_record(&record).err();
            return Err(failed(match back {
                None => e.to_string(),
                Some(back) => format!("{e}; the record could not be put back: {back}"),
            }));
        }
        Ok(replaced)
    }

    /// Puts back what `copier`'s copy of `dll` replaced. The other
    /// copier's copy is left for its own Restore, and the note says so.
    pub(crate) fn restore(&self, dll: &str, copier: Copier) -> FileReport {
        let before = self.state(dll);
        let (outcome, note) = match self.try_restore(dll, copier) {
            Ok(Restored::Done(outcome)) => (outcome, None),
            Ok(Restored::Others(other)) => (
                Outcome::Unchanged,
                Some(format!(
                    "This is {0}'s copy, so {0}'s Restore puts it back.",
                    other.name()
                )),
            ),
            Err(reason) => (Outcome::Failed { reason }, None),
        };
        FileReport {
            note,
            ..self.report(dll, before, self.state(dll), outcome)
        }
    }

    fn try_restore(&self, dll: &str, copier: Copier) -> Result<Restored, String> {
        let mut record = self.read_record()?;
        let kept = self.kept.join(dll);
        let outcome = match self.plan_restore(dll, copier, &record)? {
            RestorePlan::Unrecorded => {
                fsx::remove_if_present(&kept)?;
                return Ok(Restored::Done(Outcome::Unchanged));
            }
            RestorePlan::Others(other) => return Ok(Restored::Others(other)),
            RestorePlan::PutBack { kept: true } => {
                fsx::copy_atomically(&kept, &self.system32.join(dll)).map_err(|e| e.to_string())?;
                // A DLL carries no signature macOS checks.
                Outcome::Restored {
                    signature_verified: true,
                }
            }
            RestorePlan::PutBack { kept: false } => {
                fsx::remove_if_present(&self.system32.join(dll))?;
                Outcome::Removed
            }
            RestorePlan::Forget => Outcome::Unchanged,
            RestorePlan::Replaced => {
                return Ok(Restored::Done(Outcome::Refused {
                    reason: format!(
                        "{dll} was replaced after Cuvee put it there, so it was left as it is"
                    ),
                }));
            }
        };
        // The record goes before the kept file, so a run that stops between
        // the two leaves a kept file without a record, which is dropped.
        record.remove(dll);
        self.write_record(&record)?;
        fsx::remove_if_present(&kept)?;
        Ok(Restored::Done(outcome))
    }

    /// What a restore of `copier`'s copy of `dll` does, read from `record`
    /// and the files before anything is written.
    fn plan_restore(
        &self,
        dll: &str,
        copier: Copier,
        record: &BTreeMap<String, Written>,
    ) -> Result<RestorePlan, String> {
        let Some(written) = record.get(dll) else {
            return Ok(RestorePlan::Unrecorded);
        };
        if written.copier != copier {
            return Ok(RestorePlan::Others(written.copier));
        }
        let current = read_if_present(&self.system32.join(dll))?;
        let kept = read_if_present(&self.kept.join(dll))?;
        Ok(
            if current.as_deref().map(digest::sha256_hex).as_ref() == Some(&written.hash) {
                RestorePlan::PutBack {
                    kept: kept.is_some(),
                }
            } else if current.is_some() && current == kept {
                RestorePlan::Forget
            } else if current.as_deref().is_some_and(is_wine_placeholder) {
                // CrossOver put its own placeholder back: nothing of Cuvee's
                // is left to put back, so only the record goes.
                RestorePlan::Forget
            } else {
                RestorePlan::Replaced
            },
        )
    }

    fn report(
        &self,
        dll: &str,
        before: FileState,
        after: FileState,
        outcome: Outcome,
    ) -> FileReport {
        FileReport {
            label: dll.to_owned(),
            path: self.system32.join(dll),
            before,
            after,
            outcome,
            note: None,
        }
    }

    fn read_record(&self) -> Result<BTreeMap<String, Written>, String> {
        let Some(data) = read_if_present(&self.record)? else {
            return Ok(BTreeMap::new());
        };
        let unreadable = || format!("{} is not a record Cuvee wrote", self.record.display());
        String::from_utf8(data)
            .map_err(|_| unreadable())?
            .lines()
            .map(|line| {
                let mut fields = line.split(' ');
                let (Some(name), Some(hash)) = (fields.next(), fields.next()) else {
                    return Err(unreadable());
                };
                let copier = match fields.next() {
                    None => Copier::Gptk,
                    Some(tag) => Copier::of_tag(tag).ok_or_else(unreadable)?,
                };
                if fields.next().is_some() {
                    return Err(unreadable());
                }
                Ok((
                    name.to_owned(),
                    Written {
                        hash: hash.to_owned(),
                        copier,
                    },
                ))
            })
            .collect()
    }

    /// Writes `record`, or removes the file when it is empty.
    fn write_record(&self, record: &BTreeMap<String, Written>) -> Result<(), String> {
        if record.is_empty() {
            return fsx::remove_if_present(&self.record);
        }
        let text: String = record
            .iter()
            .map(|(name, w)| format!("{name} {} {}\n", w.hash, w.copier.tag()))
            .collect();
        fsx::write_note(&self.record, text.as_bytes())
    }
}

/// Whether `data` carries a signature naming Cuvee's `root`, valid or not:
/// a copy Cuvee signed, never kept as an original.
fn signed_by(data: &[u8], root: &Certificate) -> bool {
    matches!(
        authenticode::signature_state(data, Some(root)),
        Ok(SignatureState::Ours | SignatureState::Invalid { .. })
    )
}

fn read_if_present(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::read(path) {
        Ok(data) => Ok(Some(data)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{} could not be read: {e}", path.display())),
    }
}

#[cfg(test)]
mod tests;

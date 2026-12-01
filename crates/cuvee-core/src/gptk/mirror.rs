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

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use rsa::sha2::{Digest, Sha256};
use x509_cert::Certificate;

use super::payload::{WINDOWS_DIR, WINE};
use crate::authenticode::{self, SignatureState};
use crate::fsx;
use crate::report::{FileReport, FileState, Outcome};

/// The DLLs mirrored, named the same in a GPTK folder and in `system32`.
pub(crate) const MIRRORED: [&str; 2] = ["nvapi64.dll", "nvngx.dll"];
/// A bottle's Windows system folder, relative to the bottle.
const SYSTEM32: &str = "drive_c/windows/system32";
/// In a bottle's keep folder: the files a mirror replaced, and the record
/// of what it wrote, one `<name> <sha256>` line per DLL.
const KEPT_DIR: &str = "system32";
const RECORD: &str = "mirrored";

/// The mirrored DLLs of one bottle.
pub(crate) struct Mirror {
    system32: PathBuf,
    kept: PathBuf,
    record: PathBuf,
}

/// Where `dll` is in the GPTK folder `gptk`.
pub(crate) fn source(gptk: &Path, dll: &str) -> PathBuf {
    gptk.join(WINE).join(WINDOWS_DIR).join(dll)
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
            Err(reason) => return FileState::Unrecognised { reason },
        };
        let Some(written) = record.get(dll) else {
            return FileState::Original;
        };
        match fs::read(self.system32.join(dll)) {
            Ok(data) if sha256(&data) == *written => FileState::Patched,
            _ => FileState::Reverted,
        }
    }

    pub(crate) fn status(&self, dll: &str) -> FileReport {
        let state = self.state(dll);
        self.report(dll, state.clone(), state, Outcome::Unchanged)
    }

    /// Puts the DLL at `source` in place of `dll`; `root` tells copies
    /// Cuvee signed apart.
    pub(crate) fn mirror(&self, dll: &str, source: &Path, root: &Certificate) -> FileReport {
        let before = self.state(dll);
        let outcome = match &before {
            FileState::Missing => Outcome::Refused {
                reason: format!("{} does not exist", self.system32.display()),
            },
            FileState::Unrecognised { reason } => Outcome::Refused {
                reason: reason.clone(),
            },
            _ => match self.try_mirror(dll, source, root) {
                Ok(true) => Outcome::Patched,
                Ok(false) => Outcome::Unchanged,
                Err(outcome) => outcome,
            },
        };
        self.report(dll, before, self.state(dll), outcome)
    }

    fn try_mirror(&self, dll: &str, source: &Path, root: &Certificate) -> Result<bool, Outcome> {
        let refused = |reason: String| Outcome::Refused { reason };
        let failed = |reason: String| Outcome::Failed { reason };
        let data = match fs::read(source) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(refused(format!("GPTK has no {dll}")));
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
                return Err(refused(format!("GPTK's {dll} is not signed")));
            }
            Ok(SignatureState::Invalid { why }) => {
                return Err(refused(format!(
                    "GPTK's {dll} has a broken signature: {why}"
                )));
            }
            Err(e) => return Err(refused(format!("GPTK's {dll} could not be read: {e}"))),
        }
        let file = self.system32.join(dll);
        let written = sha256(&data);
        let record = self.read_record().map_err(failed)?;
        let current = read_if_present(&file).map_err(failed)?;
        let recorded = record.get(dll) == Some(&written);
        if current.as_deref() == Some(data.as_slice()) && recorded {
            return Ok(false);
        }
        let kept = self.kept.join(dll);
        if let Some(current) = &current
            && current != &data
            && !kept.exists()
            && !signed_by(current, root)
        {
            fsx::copy_atomically(&file, &kept).map_err(|e| failed(e.to_string()))?;
        }
        let mut updated = record.clone();
        updated.insert(dll.to_owned(), written);
        self.write_record(&updated).map_err(failed)?;
        if current.as_deref() == Some(data.as_slice()) {
            return Ok(true);
        }
        if let Err(e) = fsx::write_atomically(&file, &data, None) {
            let back = self.write_record(&record).err();
            return Err(failed(match back {
                None => e.to_string(),
                Some(back) => format!("{e}; the record could not be put back: {back}"),
            }));
        }
        Ok(true)
    }

    /// Puts back what `dll` replaced.
    pub(crate) fn restore(&self, dll: &str) -> FileReport {
        let before = self.state(dll);
        let outcome = self
            .try_restore(dll)
            .unwrap_or_else(|reason| Outcome::Failed { reason });
        self.report(dll, before, self.state(dll), outcome)
    }

    fn try_restore(&self, dll: &str) -> Result<Outcome, String> {
        let mut record = self.read_record()?;
        let kept = self.kept.join(dll);
        let Some(written) = record.get(dll).cloned() else {
            // Kept by a run that stopped before recording: nothing was
            // written over it, so the file in system32 is the same.
            fsx::remove_if_present(&kept)?;
            return Ok(Outcome::Unchanged);
        };
        let file = self.system32.join(dll);
        let current = read_if_present(&file)?;
        let kept_data = read_if_present(&kept)?;
        let outcome = if current.as_deref().map(sha256) == Some(written) {
            match kept_data {
                Some(_) => {
                    fsx::copy_atomically(&kept, &file).map_err(|e| e.to_string())?;
                    // A DLL carries no signature macOS checks.
                    Outcome::Restored {
                        signature_verified: true,
                    }
                }
                None => {
                    fsx::remove_if_present(&file)?;
                    Outcome::Removed
                }
            }
        } else if current.is_some() && current == kept_data {
            Outcome::Unchanged
        } else {
            return Ok(Outcome::Refused {
                reason: format!(
                    "{dll} was replaced after Cuvee put it there, so it was left as it is"
                ),
            });
        };
        // The record goes before the kept file, so a run that stops between
        // the two leaves a kept file without a record, which is dropped.
        record.remove(dll);
        self.write_record(&record)?;
        fsx::remove_if_present(&kept)?;
        Ok(outcome)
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
        }
    }

    fn read_record(&self) -> Result<BTreeMap<String, String>, String> {
        let Some(data) = read_if_present(&self.record)? else {
            return Ok(BTreeMap::new());
        };
        let unreadable = || format!("{} is not a record Cuvee wrote", self.record.display());
        String::from_utf8(data)
            .map_err(|_| unreadable())?
            .lines()
            .map(|line| {
                let (name, hash) = line.split_once(' ').ok_or_else(unreadable)?;
                Ok((name.to_owned(), hash.to_owned()))
            })
            .collect()
    }

    /// Writes `record`, or removes the file when it is empty.
    fn write_record(&self, record: &BTreeMap<String, String>) -> Result<(), String> {
        if record.is_empty() {
            return fsx::remove_if_present(&self.record);
        }
        let text: String = record
            .iter()
            .map(|(name, hash)| format!("{name} {hash}\n"))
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

fn sha256(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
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

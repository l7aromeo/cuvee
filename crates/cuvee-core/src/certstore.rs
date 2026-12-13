//! Cuvee's signing root as a trusted root in a Wine prefix, so Wine trusts
//! the DLLs Cuvee signs: a key under HKCU's `SystemCertificates\Root` store
//! in the prefix's user.reg, named by the certificate's SHA-1 thumbprint,
//! whose `Blob` holds the thumbprint and the certificate as Windows keeps
//! them.
//!
//! A record in the keep folder lists the thumbprints this engine added.
//! Removal takes out only those, and only while the key still holds the
//! certificate its name says; a key another tool or the user added stays.

use crate::fsx::fs;
use std::path::PathBuf;

use sha1::{Digest, Sha1};
use x509_cert::Certificate;
use x509_cert::der::Encode;

use crate::fsx;
use crate::report::{FileReport, FileState, Outcome};
use crate::winereg::{RegFile, hex_lines};

/// The HKCU store whose certificates Wine trusts as roots.
const ROOT_STORE: &str = r"Software\Microsoft\SystemCertificates\Root\Certificates";
/// The value holding a stored certificate and its properties.
const BLOB: &str = "Blob";
/// Wine's last-change stamp for a key, left at zero as the scripts write it;
/// Wine sets it when it next saves the file.
const TIME_LINE: &str = "#time=0";
/// Certificate store property ids (`CERT_SHA1_HASH_PROP_ID`,
/// `CERT_CERT_PROP_ID`), and the flag Windows writes before each length.
const SHA1_PROPERTY: u32 = 3;
const CERTIFICATE_PROPERTY: u32 = 32;
const PROPERTY_FLAG: u32 = 1;
/// A property's header: id, flag and length, each a little-endian `u32`.
const PROPERTY_HEADER: usize = 12;

/// Label of the trusted root in reports.
pub(crate) const TRUSTED_ROOT: &str = "Trusted root";

/// The SHA-1 thumbprint of `certificate`, in upper-case hex as Windows
/// names the key.
pub(crate) fn thumbprint(certificate: &Certificate) -> Result<String, String> {
    let der = certificate.to_der().map_err(|e| e.to_string())?;
    Ok(der_thumbprint(&der))
}

/// The SHA-1 thumbprint of a certificate's DER encoding, in upper-case hex.
fn der_thumbprint(der: &[u8]) -> String {
    hex_upper(&Sha1::digest(der))
}

fn hex_upper(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

/// The `Blob` Windows stores for `der`: its SHA-1 property, then the
/// certificate property.
fn blob(der: &[u8]) -> Result<Vec<u8>, String> {
    let sha1 = Sha1::digest(der);
    let mut out = Vec::with_capacity(2 * PROPERTY_HEADER + sha1.len() + der.len());
    for (id, data) in [(SHA1_PROPERTY, &sha1[..]), (CERTIFICATE_PROPERTY, der)] {
        let size =
            u32::try_from(data.len()).map_err(|_| "the certificate is too large".to_owned())?;
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&PROPERTY_FLAG.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(data);
    }
    Ok(out)
}

/// The certificate property in a `Blob`, when the blob reads as
/// properties throughout.
fn certificate_in(blob: &[u8]) -> Option<&[u8]> {
    let mut rest = blob;
    let mut found = None;
    while !rest.is_empty() {
        let field = |at: usize| -> Option<u32> {
            Some(u32::from_le_bytes(rest.get(at..at + 4)?.try_into().ok()?))
        };
        let id = field(0)?;
        let size = usize::try_from(field(8)?).ok()?;
        let data = rest.get(PROPERTY_HEADER..PROPERTY_HEADER.checked_add(size)?)?;
        if id == CERTIFICATE_PROPERTY {
            found = Some(data);
        }
        rest = &rest[PROPERTY_HEADER + size..];
    }
    found
}

/// The trusted-root key a prefix has, or would have, for one certificate.
pub(crate) struct RootTrust {
    pub user_reg: PathBuf,
    /// The thumbprints this engine added, one per line.
    pub added_record: PathBuf,
}

impl RootTrust {
    fn report(&self, before: FileState, after: FileState, outcome: Outcome) -> FileReport {
        FileReport {
            label: TRUSTED_ROOT.into(),
            path: self.user_reg.clone(),
            before,
            after,
            outcome,
            note: None,
        }
    }

    fn read(&self) -> Result<RegFile, String> {
        RegFile::read(&self.user_reg)?.ok_or_else(|| {
            format!(
                "{} could not be read: it does not exist",
                self.user_reg.display()
            )
        })
    }

    fn added(&self) -> Result<Vec<String>, String> {
        match fs::read_to_string(&self.added_record) {
            Ok(text) => Ok(text.lines().map(str::to_owned).collect()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(format!(
                "{} could not be read: {e}",
                self.added_record.display()
            )),
        }
    }

    /// Whether `root` is trusted: [`FileState::Patched`] when this engine
    /// added it, [`FileState::OwnValues`] when the key is someone else's or
    /// no longer holds the certificate.
    pub(crate) fn state(&self, root: &Certificate) -> FileState {
        match self.try_state(root) {
            Ok(state) => state,
            Err(_) if !self.user_reg.exists() => FileState::Missing,
            Err(reason) => FileState::Unrecognised { reason },
        }
    }

    fn try_state(&self, root: &Certificate) -> Result<FileState, String> {
        let file = self.read()?;
        let thumbprint = thumbprint(root)?;
        let name = format!(r"{ROOT_STORE}\{thumbprint}");
        let Some(key) = file.key(&name) else {
            return Ok(FileState::Original);
        };
        let der = root.to_der().map_err(|e| e.to_string())?;
        let holds = holds(&file, &key, &der);
        let ours = self.added()?.contains(&thumbprint);
        Ok(if holds && ours {
            FileState::Patched
        } else {
            FileState::OwnValues {
                keys: vec![thumbprint],
            }
        })
    }

    /// True when the prefix still trusts a root this engine added other
    /// than `root`: one whose key is named in the record and still holds
    /// the certificate it names. Such a prefix trusts a chain Cuvee no
    /// longer signs with.
    pub(crate) fn trusts_earlier(&self, root: &Certificate) -> Result<bool, String> {
        let current = thumbprint(root)?;
        let earlier: Vec<String> = self
            .added()?
            .into_iter()
            .filter(|t| *t != current)
            .collect();
        if earlier.is_empty() {
            return Ok(false);
        }
        let Some(mut file) = RegFile::read(&self.user_reg)? else {
            return Ok(false);
        };
        Ok(earlier.iter().any(|t| remove_held(&mut file, t)))
    }

    pub(crate) fn status(&self, root: &Certificate) -> FileReport {
        let state = self.state(root);
        self.report(state.clone(), state, Outcome::Unchanged)
    }

    /// Adds `root` to the prefix's trusted roots, unless a key for it is
    /// there already, and takes out every other root this engine added
    /// that its key still holds: a root of a chain Cuvee no longer signs
    /// with. Done on every call, so a run that stopped after making a new
    /// chain leaves no earlier root trusted.
    pub(crate) fn set(&self, root: &Certificate) -> FileReport {
        let before = self.state(root);
        let outcome = match before {
            FileState::Missing | FileState::Unrecognised { .. } => Outcome::Unchanged,
            _ => match self.try_set(root, before == FileState::Original) {
                Ok(true) => Outcome::Patched,
                Ok(false) => Outcome::Unchanged,
                Err(reason) => Outcome::Failed { reason },
            },
        };
        self.report(before, self.state(root), outcome)
    }

    /// Adds `root` when `add`, and retires the earlier roots; true when
    /// user.reg changed.
    fn try_set(&self, root: &Certificate, add: bool) -> Result<bool, String> {
        let mut file = self.read()?;
        let current = thumbprint(root)?;
        let added = self.added()?;
        let earlier: Vec<&String> = added.iter().filter(|t| **t != current).collect();
        if !add && earlier.is_empty() {
            return Ok(false);
        }
        // Recorded before the key is written, so no added key is ever
        // unrecorded.
        let mut record = added.clone();
        if add && !record.contains(&current) {
            record.push(current.clone());
        }
        if record != added {
            self.write_record(&record)?;
        }
        let mut changed = false;
        for thumbprint in &earlier {
            changed |= remove_held(&mut file, thumbprint);
        }
        if add {
            let der = root.to_der().map_err(|e| e.to_string())?;
            let mut lines = vec![TIME_LINE.to_owned()];
            lines.extend(hex_lines(BLOB, &blob(&der)?));
            file.append_key(&format!(r"{ROOT_STORE}\{current}"), &lines);
            changed = true;
        }
        if changed {
            file.write(&self.user_reg)?;
        }
        // An earlier root is forgotten once its key is gone, or once its
        // key no longer holds it and so is no longer this engine's.
        let left: Vec<String> = record.iter().filter(|t| **t == current).cloned().collect();
        if left.is_empty() {
            fsx::remove_if_present(&self.added_record)?;
        } else if left != record {
            self.write_record(&left)?;
        }
        Ok(changed)
    }

    fn write_record(&self, thumbprints: &[String]) -> Result<(), String> {
        let record: String = thumbprints.iter().map(|t| format!("{t}\n")).collect();
        fsx::write_note(&self.added_record, record.as_bytes())
    }

    /// [`RootTrust::status`] when no signing root is kept: none can be
    /// trusted, so the state is Original, or Missing without user.reg.
    pub(crate) fn status_without_root(&self) -> FileReport {
        let state = self.without_root();
        self.report(state.clone(), state, Outcome::Unchanged)
    }

    /// [`RootTrust::unset`] when no signing root is kept, which still takes
    /// out every root this engine added.
    pub(crate) fn unset_without_root(&self) -> FileReport {
        let before = self.without_root();
        let outcome = match self.try_unset() {
            Ok(true) => Outcome::Removed,
            Ok(false) => Outcome::Unchanged,
            Err(reason) => Outcome::Failed { reason },
        };
        self.report(before, self.without_root(), outcome)
    }

    fn without_root(&self) -> FileState {
        if self.user_reg.exists() {
            FileState::Original
        } else {
            FileState::Missing
        }
    }

    /// Takes out every root this engine added that its key still holds,
    /// and forgets the record. `root` is the current one, for the report.
    pub(crate) fn unset(&self, root: &Certificate) -> FileReport {
        let before = self.state(root);
        let outcome = match self.try_unset() {
            Ok(true) => Outcome::Removed,
            Ok(false) => Outcome::Unchanged,
            Err(reason) => Outcome::Failed { reason },
        };
        self.report(before, self.state(root), outcome)
    }

    fn try_unset(&self) -> Result<bool, String> {
        let added = self.added()?;
        if added.is_empty() {
            return Ok(false);
        }
        let Some(mut file) = RegFile::read(&self.user_reg)? else {
            fsx::remove_if_present(&self.added_record)?;
            return Ok(false);
        };
        let mut removed = false;
        for thumbprint in &added {
            removed |= remove_held(&mut file, thumbprint);
        }
        if removed {
            file.write(&self.user_reg)?;
        }
        fsx::remove_if_present(&self.added_record)?;
        Ok(removed)
    }
}

/// Removes every key named for `thumbprint` whose blob holds the
/// certificate the thumbprint names; true when one was removed.
fn remove_held(file: &mut RegFile, thumbprint: &str) -> bool {
    let name = format!(r"{ROOT_STORE}\{thumbprint}");
    let mut removed = false;
    // Last first, so earlier keys keep their place.
    for key in file.keys(&name).into_iter().rev() {
        let held = file
            .value(&key, BLOB)
            .and_then(|span| file.hex_value(span))
            .and_then(|blob| certificate_in(&blob).map(der_thumbprint));
        if held.as_deref() == Some(thumbprint) {
            file.remove_key(&key);
            removed = true;
        }
    }
    removed
}

/// Whether `key`'s blob holds the certificate `der`.
fn holds(file: &RegFile, key: &crate::winereg::Key, der: &[u8]) -> bool {
    file.value(key, BLOB)
        .and_then(|span| file.hex_value(span))
        .is_some_and(|blob| certificate_in(&blob) == Some(der))
}

/// Every key of the root store in `user_reg`'s text, by thumbprint, and
/// whether its blob holds the certificate the thumbprint names.
#[cfg(test)]
pub(crate) fn saved_roots(user_reg: &[u8]) -> Vec<(String, bool)> {
    let file = RegFile::parse(user_reg);
    let prefix = format!("[{}\\\\", ROOT_STORE.replace('\\', "\\\\"));
    String::from_utf8_lossy(user_reg)
        .lines()
        .filter_map(|line| line.strip_prefix(&prefix))
        .filter_map(|rest| rest.split(']').next())
        .map(|thumbprint| {
            let holds = file
                .key(&format!(r"{ROOT_STORE}\{thumbprint}"))
                .and_then(|key| file.value(&key, BLOB).and_then(|span| file.hex_value(span)))
                .and_then(|blob| certificate_in(&blob).map(der_thumbprint))
                .is_some_and(|held| held.eq_ignore_ascii_case(thumbprint));
            (thumbprint.to_owned(), holds)
        })
        .collect()
}

#[cfg(test)]
mod tests;

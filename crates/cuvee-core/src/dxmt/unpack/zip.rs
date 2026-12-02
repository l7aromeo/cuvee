//! The listing of a zip archive, read before ditto unpacks it. ditto
//! writes a name that climbs out with `..`, or an absolute one, inside the
//! folder instead of refusing it, and writes some link entries as files,
//! so the names and kinds are checked here first.
//!
//! The listing is the archive's central directory; each entry's own header
//! must give the same name, since ditto reads those headers in order.

use std::ops::Range;

/// One entry as the archive lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Entry {
    pub name: Vec<u8>,
    /// The Unix file type bits, when a Unix system made the entry.
    pub kind: Option<u32>,
}

impl Entry {
    /// Whether unpacking the entry can only make a file or a folder inside
    /// the folder: a relative name without `..`, and no link or other kind.
    pub(super) fn is_safe(&self) -> bool {
        let plain = matches!(self.kind, None | Some(FILE) | Some(FOLDER));
        let name_ok = !self.name.is_empty()
            && !self.name.starts_with(b"/")
            && !self.name.contains(&b'\\')
            && !self.name.contains(&0)
            && self.name.split(|&b| b == b'/').all(|part| part != b"..");
        plain && name_ok
    }

    /// The name as people read it, without a folder's trailing `/`.
    pub(super) fn shown(&self) -> String {
        let name = self.name.strip_suffix(b"/").unwrap_or(&self.name);
        String::from_utf8_lossy(name).into_owned()
    }
}

/// Signatures of the zip records read here.
const END: u32 = 0x0605_4b50;
const ZIP64_LOCATOR: u32 = 0x0706_4b50;
const ZIP64_END: u32 = 0x0606_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const LOCAL: u32 = 0x0403_4b50;
/// Fixed lengths of those records, before their variable parts.
const END_LEN: usize = 22;
const ZIP64_LOCATOR_LEN: usize = 20;
const CENTRAL_LEN: usize = 46;
const LOCAL_LEN: usize = 30;
/// The end record's comment is at most this long, so the record is
/// within this distance of the end.
const MAX_COMMENT: usize = u16::MAX as usize;
/// The zip64 extra field, which holds values too large for their field.
const ZIP64_EXTRA: u16 = 0x0001;
/// "Version made by" systems whose external attributes hold a Unix mode:
/// Unix and OS X.
const UNIX_SYSTEMS: [u8; 2] = [3, 19];
const TYPE_BITS: u32 = 0o170_000;
const FILE: u32 = 0o100_000;
const FOLDER: u32 = 0o040_000;

/// The entries `data` lists, each checked against its own header.
pub(super) fn entries(data: &[u8]) -> Result<Vec<Entry>, String> {
    let (count, directory) = directory(data)?;
    let mut entries = Vec::new();
    let mut at = directory.start;
    for index in 0..count {
        let short = || format!("its listing ends inside entry {index}");
        if u32_at(data, at) != Some(CENTRAL) {
            return Err(format!(
                "entry {index} of its listing is not where it should be"
            ));
        }
        let made_by = u16_at(data, at + 4).ok_or_else(short)?;
        let name_len = usize::from(u16_at(data, at + 28).ok_or_else(short)?);
        let extra_len = usize::from(u16_at(data, at + 30).ok_or_else(short)?);
        let comment_len = usize::from(u16_at(data, at + 32).ok_or_else(short)?);
        let attributes = u32_at(data, at + 38).ok_or_else(short)?;
        let name_at = at + CENTRAL_LEN;
        let name = data.get(name_at..name_at + name_len).ok_or_else(short)?;
        let extra = data
            .get(name_at + name_len..name_at + name_len + extra_len)
            .ok_or_else(short)?;
        let local = match u32_at(data, at + 42).ok_or_else(short)? {
            u32::MAX => zip64_offset(data, at, extra)
                .ok_or_else(|| format!("entry {index} has no offset of its own header"))?,
            offset => u64::from(offset),
        };
        if local_name(data, local) != Some(name) {
            return Err(format!(
                "the header of entry {index} does not name what its listing names"
            ));
        }
        let [system, _] = made_by.to_be_bytes();
        entries.push(Entry {
            name: name.to_vec(),
            kind: UNIX_SYSTEMS
                .contains(&system)
                .then_some((attributes >> 16) & TYPE_BITS)
                .filter(|&kind| kind != 0),
        });
        at = name_at + name_len + extra_len + comment_len;
    }
    if at != directory.end {
        return Err("its listing is not the size its end record says".into());
    }
    Ok(entries)
}

/// The number of entries and where the listing is, from the end record
/// (or its zip64 form).
fn directory(data: &[u8]) -> Result<(u64, Range<usize>), String> {
    let missing = || "it has no end record".to_owned();
    let last = data.len().checked_sub(END_LEN).ok_or_else(missing)?;
    let end = (last.saturating_sub(MAX_COMMENT)..=last)
        .rev()
        .find(|&at| {
            u32_at(data, at) == Some(END)
                && u16_at(data, at + 20).map(usize::from) == Some(data.len() - at - END_LEN)
        })
        .ok_or_else(missing)?;
    let short = || "its end record is cut short".to_owned();
    if u16_at(data, end + 4) != Some(0) || u16_at(data, end + 6) != Some(0) {
        return Err("it spans several disks".into());
    }
    let count = u16_at(data, end + 10).ok_or_else(short)?;
    let size = u32_at(data, end + 12).ok_or_else(short)?;
    let offset = u32_at(data, end + 16).ok_or_else(short)?;
    let (count, size, offset) = if count == u16::MAX || size == u32::MAX || offset == u32::MAX {
        zip64_directory(data, end)?
    } else {
        (u64::from(count), u64::from(size), u64::from(offset))
    };
    let start = usize::try_from(offset).map_err(|_| short())?;
    let len = usize::try_from(size).map_err(|_| short())?;
    let range = start..start.checked_add(len).ok_or_else(short)?;
    if data.get(range.clone()).is_none() {
        return Err("its listing lies outside the file".into());
    }
    Ok((count, range))
}

/// Count, size and offset of the listing from the zip64 end record, which
/// the locator right before the end record points to.
fn zip64_directory(data: &[u8], end: usize) -> Result<(u64, u64, u64), String> {
    let missing = || "its zip64 end record is missing".to_owned();
    let locator = end.checked_sub(ZIP64_LOCATOR_LEN).ok_or_else(missing)?;
    if u32_at(data, locator) != Some(ZIP64_LOCATOR) {
        return Err(missing());
    }
    let record = u64_at(data, locator + 8)
        .and_then(|at| usize::try_from(at).ok())
        .ok_or_else(missing)?;
    if u32_at(data, record) != Some(ZIP64_END) {
        return Err(missing());
    }
    match (
        u64_at(data, record + 32),
        u64_at(data, record + 40),
        u64_at(data, record + 48),
    ) {
        (Some(count), Some(size), Some(offset)) => Ok((count, size, offset)),
        _ => Err(missing()),
    }
}

/// The offset of an entry's own header from its zip64 extra field, which
/// holds, in order, each of the uncompressed size, compressed size and
/// offset whose field in the listing is full.
fn zip64_offset(data: &[u8], at: usize, extra: &[u8]) -> Option<u64> {
    let mut rest = extra;
    while let [id_lo, id_hi, len_lo, len_hi, tail @ ..] = rest {
        let len = usize::from(u16::from_le_bytes([*len_lo, *len_hi]));
        let body = tail.get(..len)?;
        if u16::from_le_bytes([*id_lo, *id_hi]) == ZIP64_EXTRA {
            let skipped = [24, 20]
                .iter()
                .filter(|&&field| u32_at(data, at + field) == Some(u32::MAX))
                .count();
            return u64_at(body, skipped * 8);
        }
        rest = tail.get(len..)?;
    }
    None
}

/// The name in the entry header at `at`.
fn local_name(data: &[u8], at: u64) -> Option<&[u8]> {
    let at = usize::try_from(at).ok()?;
    if u32_at(data, at)? != LOCAL {
        return None;
    }
    let len = usize::from(u16_at(data, at + 26)?);
    data.get(at + LOCAL_LEN..at + LOCAL_LEN + len)
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(data.get(at..at + 8)?.try_into().ok()?))
}

#[cfg(test)]
mod tests;

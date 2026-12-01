//! Zip archives written byte by byte, so a test can hold entries no zip
//! tool would write: names that climb out, absolute names, links and
//! listings that disagree with the entries.

/// Unix as the system that made an entry, in the high byte of "version
/// made by"; the low byte is zip 2.0.
const MADE_ON_UNIX: u16 = 0x0314;
const VERSION: u16 = 20;
const STORED: u16 = 0;
const LINK: u32 = 0o120_777;
const FILE: u32 = 0o100_644;
const FOLDER: u32 = 0o040_755;
const FIFO: u32 = 0o010_644;

struct Entry {
    name: Vec<u8>,
    data: Vec<u8>,
    /// The Unix mode, or none for an entry that names no system.
    mode: Option<u32>,
    /// A different name in the entry's own header than in the listing.
    local_name: Option<Vec<u8>>,
    /// The entry's comment in the listing.
    comment: Vec<u8>,
}

/// A zip archive being written.
#[derive(Default)]
pub(crate) struct Zip {
    entries: Vec<Entry>,
    zip64: bool,
    /// The sizes are in the zip64 extra fields too, as streaming tools
    /// write them when they do not know a size in advance.
    zip64_sizes: bool,
    /// Entries the end record claims, when not the real count.
    claimed: Option<u16>,
}

impl Zip {
    pub(crate) fn new() -> Zip {
        Zip::default()
    }

    fn entry(mut self, name: &[u8], data: &[u8], mode: Option<u32>) -> Zip {
        self.entries.push(Entry {
            name: name.to_vec(),
            data: data.to_vec(),
            mode,
            local_name: None,
            comment: Vec::new(),
        });
        self
    }

    pub(crate) fn file(self, name: &str, data: &[u8]) -> Zip {
        self.entry(name.as_bytes(), data, Some(FILE))
    }

    /// A file with no system and so no mode, as some tools write them.
    pub(crate) fn plain(self, name: &str, data: &[u8]) -> Zip {
        self.entry(name.as_bytes(), data, None)
    }

    pub(crate) fn folder(self, name: &str) -> Zip {
        self.entry(name.as_bytes(), b"", Some(FOLDER))
    }

    pub(crate) fn link(self, name: &str, target: &str) -> Zip {
        self.entry(name.as_bytes(), target.as_bytes(), Some(LINK))
    }

    pub(crate) fn fifo(self, name: &str) -> Zip {
        self.entry(name.as_bytes(), b"", Some(FIFO))
    }

    /// The last entry's own header names `name` instead.
    pub(crate) fn local_name(mut self, name: &str) -> Zip {
        if let Some(last) = self.entries.last_mut() {
            last.local_name = Some(name.as_bytes().to_vec());
        }
        self
    }

    /// The last entry has `comment` in the listing.
    pub(crate) fn comment(mut self, comment: &str) -> Zip {
        if let Some(last) = self.entries.last_mut() {
            last.comment = comment.as_bytes().to_vec();
        }
        self
    }

    /// Writes the zip64 end records, and each entry's offset in a zip64
    /// extra field, as tools do for archives over 4 GB.
    pub(crate) fn zip64(mut self) -> Zip {
        self.zip64 = true;
        self
    }

    /// Like [`Zip::zip64`], with each size in the zip64 extra fields as
    /// well and the listing's size fields full.
    pub(crate) fn zip64_sizes(mut self) -> Zip {
        self.zip64 = true;
        self.zip64_sizes = true;
        self
    }

    /// The end record claims `count` entries.
    pub(crate) fn claiming(mut self, count: u16) -> Zip {
        self.claimed = Some(count);
        self
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for entry in &self.entries {
            let offset = out.len() as u64;
            let crc = crc32(&entry.data);
            let full = entry.data.len() as u64;
            let size = if self.zip64_sizes {
                u32::MAX
            } else {
                full as u32
            };
            let local_name = entry.local_name.as_ref().unwrap_or(&entry.name);
            let local_extra = if self.zip64_sizes {
                zip64_extra(&[full, full])
            } else {
                Vec::new()
            };
            out.extend(0x0403_4b50u32.to_le_bytes());
            for field in [VERSION, 0, STORED, 0, 0] {
                out.extend(field.to_le_bytes());
            }
            out.extend(crc.to_le_bytes());
            out.extend(size.to_le_bytes());
            out.extend(size.to_le_bytes());
            out.extend((local_name.len() as u16).to_le_bytes());
            out.extend((local_extra.len() as u16).to_le_bytes());
            out.extend(local_name);
            out.extend(local_extra);
            out.extend(&entry.data);

            let extra = match (self.zip64, self.zip64_sizes) {
                (true, true) => zip64_extra(&[full, full, offset]),
                (true, false) => zip64_extra(&[offset]),
                (false, _) => Vec::new(),
            };
            central.extend(0x0201_4b50u32.to_le_bytes());
            let made_by = if entry.mode.is_some() {
                MADE_ON_UNIX
            } else {
                VERSION
            };
            for field in [made_by, VERSION, 0, STORED, 0, 0] {
                central.extend(field.to_le_bytes());
            }
            central.extend(crc.to_le_bytes());
            central.extend(size.to_le_bytes());
            central.extend(size.to_le_bytes());
            for field in [
                entry.name.len() as u16,
                extra.len() as u16,
                entry.comment.len() as u16,
                0,
                0,
            ] {
                central.extend(field.to_le_bytes());
            }
            central.extend((entry.mode.unwrap_or(0) << 16).to_le_bytes());
            let local = if self.zip64 { u32::MAX } else { offset as u32 };
            central.extend(local.to_le_bytes());
            central.extend(&entry.name);
            central.extend(extra);
            central.extend(&entry.comment);
        }
        let central_offset = out.len() as u64;
        let central_size = central.len() as u64;
        out.extend(central);
        let count = self.entries.len() as u64;
        if self.zip64 {
            let record = out.len() as u64;
            out.extend(0x0606_4b50u32.to_le_bytes());
            out.extend(44u64.to_le_bytes());
            out.extend(MADE_ON_UNIX.to_le_bytes());
            out.extend(VERSION.to_le_bytes());
            out.extend(0u32.to_le_bytes());
            out.extend(0u32.to_le_bytes());
            out.extend(count.to_le_bytes());
            out.extend(count.to_le_bytes());
            out.extend(central_size.to_le_bytes());
            out.extend(central_offset.to_le_bytes());
            out.extend(0x0706_4b50u32.to_le_bytes());
            out.extend(0u32.to_le_bytes());
            out.extend(record.to_le_bytes());
            out.extend(1u32.to_le_bytes());
        }
        out.extend(0x0605_4b50u32.to_le_bytes());
        out.extend(0u16.to_le_bytes());
        out.extend(0u16.to_le_bytes());
        let (entries, size, offset) = if self.zip64 {
            (u16::MAX, u32::MAX, u32::MAX)
        } else {
            (
                self.claimed.unwrap_or(count as u16),
                central_size as u32,
                central_offset as u32,
            )
        };
        out.extend(entries.to_le_bytes());
        out.extend(entries.to_le_bytes());
        out.extend(size.to_le_bytes());
        out.extend(offset.to_le_bytes());
        out.extend(0u16.to_le_bytes());
        out
    }
}

/// A zip64 extra field holding `values` in order.
fn zip64_extra(values: &[u64]) -> Vec<u8> {
    let mut extra = 1u16.to_le_bytes().to_vec();
    extra.extend(((values.len() * 8) as u16).to_le_bytes());
    for value in values {
        extra.extend(value.to_le_bytes());
    }
    extra
}

/// The zip format's CRC-32 (IEEE 802.3, reflected).
fn crc32(data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[test]
fn the_checksum_is_the_one_zip_tools_write() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}

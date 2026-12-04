//! What D3DMetal's DXGI tells, read from its binary: the device, driver
//! and name each vendor gets, and the games D3DMetal names itself. Each is
//! read beside a site [`crate::sites`] found, or found by the code that
//! reads it, never at a fixed address.

use std::ops::Range;

use super::NamedGame;
use crate::macho::{Image, read_u32, read_u64};
use crate::patch::Site;
use crate::sites::{D3DMETAL_DEFAULT_DEVICE, D3DMETAL_DXGI_DRIVER, D3DMETAL_TABLE_DEVICE};

/// AMD's PCI vendor id: the vendor of the record games get unless D3DMetal
/// names them, in both builds. 3.0's record is read; 4.0b3's _UnknownApp
/// was read from its disassembly, since no site sits beside it.
pub(super) const UNKNOWN_APP_VENDOR: u16 = 0x1002;
/// Apple's PCI vendor id, which D3DMetal gives the games of one kind.
const APPLE_VENDOR: u16 = 0x106B;

/// A chained-fixup pointer keeps its target's address in its low 36 bits.
const POINTER_TARGET_BITS: u32 = 36;
/// Longest string read through a pointer; D3DMetal copies at most 127
/// characters of a description.
const MAX_STRING: usize = 256;

/// 4.0b3's vendor table: entries of 0x38 bytes, AMD's, then NVIDIA's, then
/// Apple's, the three vendors the device site's context names.
const ENTRY_LEN: usize = 0x38;
const ENTRIES: usize = 3;
/// Where an entry holds its driver string pointer, device id and
/// description pointer.
const ENTRY_DRIVER: usize = 0x10;
const ENTRY_DEVICE: usize = 0x28;
const ENTRY_DESCRIPTION: usize = 0x30;

/// 3.0's application record: its vendor id, device id and description
/// pointer. The device id is the site; the others sit beside it.
const RECORD_VENDOR: usize = 0x30;
const RECORD_DEVICE: usize = 0x38;
const RECORD_DESCRIPTION: usize = 0x40;

/// D3DMDetectApplication's loop over the games D3DMetal names:
/// `xorl %r13d, %r13d`, then `leaq list(%rip), %reg`, then, as the loop's
/// last instructions, `addq $stride, %r13; cmpq $size, %r13; jne` back to
/// the instruction after the `leaq`.
const XORL_R13D: [u8; 3] = [0x45, 0x31, 0xED];
const LEAQ_RIP_LEN: usize = 7;
const ADDQ_R13: [u8; 3] = [0x49, 0x83, 0xC5];
const CMPQ_R13: [u8; 3] = [0x49, 0x81, 0xFD];
const JNE_REL8: u8 = 0x75;
/// Every entry of the list starts with its executable's name as a string
/// view, a pointer then the length, which the loop compares first. Another
/// loop of the same shape, over the swap chain's HUD metrics, walks a list
/// in zero-fill memory whose entries are no such pair.
const NAME_LEN: usize = 8;
/// An entry whose kind at 0x14 is 12 is given Apple's vendor at run time
/// (in 3.0 with device 0).
const NAMED_KIND: usize = 0x14;
const APPLE_KIND: u32 = 12;
/// Where 4.0b3's entries keep their vendor id; 3.0's are laid out as its
/// application record.
const NAMED_VENDOR_V4B3: usize = 0x38;

/// What a D3DMetal build's DXGI tells a game it does not name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Dxgi {
    /// 4.0b3: an entry per vendor. A vendor with none takes the first's
    /// device, driver and name.
    PerVendor(Vec<VendorEntry>),
    /// 3.0: one device, driver and name, whichever the vendor.
    Shared(VendorEntry),
}

/// What DXGI reports under one vendor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct VendorEntry {
    pub vendor: u16,
    pub device: u16,
    pub driver: String,
    pub description: String,
}

impl Dxgi {
    /// What a game is told under `vendor`.
    pub(super) fn under(&self, vendor: u16) -> Option<&VendorEntry> {
        match self {
            Dxgi::PerVendor(entries) => entries
                .iter()
                .find(|e| e.vendor == vendor)
                .or_else(|| entries.first()),
            Dxgi::Shared(entry) => Some(entry),
        }
    }

    /// The device, driver and name, when no vendor changes them.
    pub(super) fn shared(&self) -> Option<&VendorEntry> {
        match self {
            Dxgi::PerVendor(_) => None,
            Dxgi::Shared(entry) => Some(entry),
        }
    }
}

/// The file offset of the address a pointer at `at` holds.
fn pointer(data: &[u8], image: &Image, at: usize) -> Result<usize, String> {
    let raw = read_u64(data, at).ok_or("a pointer runs past the end of the file")?;
    let target = raw & ((1u64 << POINTER_TARGET_BITS) - 1);
    file_offset(image, target).ok_or_else(|| format!("a pointer at {at:#x} leads outside the file"))
}

/// The string at file offset `at`, up to its terminator.
fn c_string(data: &[u8], at: usize) -> Result<String, String> {
    let text = data
        .get(at..)
        .ok_or("a string starts past the end of the file")?;
    let text = &text[..text.len().min(MAX_STRING)];
    let end = text
        .iter()
        .position(|&b| b == 0)
        .ok_or_else(|| format!("the string at {at:#x} has no end"))?;
    Ok(String::from_utf8_lossy(&text[..end]).into_owned())
}

fn u16_at(data: &[u8], at: usize) -> Result<u16, String> {
    let value = read_u64(data, at).ok_or("an id runs past the end of the file")?;
    u16::try_from(value).map_err(|_| format!("the id at {at:#x} is no PCI id"))
}

/// Where the site labelled `label` starts, among `sites` located at
/// `ranges`.
fn site_at(sites: &[Site], ranges: &[Range<usize>], label: &str) -> Option<usize> {
    sites
        .iter()
        .zip(ranges)
        .find(|(site, _)| site.label == label)
        .map(|(_, range)| range.start)
}

/// What the DXGI of `data`, judged by `sites` located at `ranges`, tells.
pub(super) fn dxgi(data: &[u8], sites: &[Site], ranges: &[Range<usize>]) -> Result<Dxgi, String> {
    let image = Image::parse(data)?;
    if let Some(nvidia_device) = site_at(sites, ranges, D3DMETAL_TABLE_DEVICE) {
        // NVIDIA's entry is the second.
        let start = nvidia_device
            .checked_sub(ENTRY_DEVICE + ENTRY_LEN)
            .ok_or("the vendor table starts before the file")?;
        let entries = (0..ENTRIES)
            .map(|i| {
                let at = start + i * ENTRY_LEN;
                Ok(VendorEntry {
                    vendor: u16_at(data, at)?,
                    device: u16_at(data, at + ENTRY_DEVICE)?,
                    driver: c_string(data, pointer(data, &image, at + ENTRY_DRIVER)?)?,
                    description: c_string(data, pointer(data, &image, at + ENTRY_DESCRIPTION)?)?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        return Ok(Dxgi::PerVendor(entries));
    }
    let (Some(device), Some(driver)) = (
        site_at(sites, ranges, D3DMETAL_DEFAULT_DEVICE),
        site_at(sites, ranges, D3DMETAL_DXGI_DRIVER),
    ) else {
        return Err("this D3DMetal's sites hold no DXGI device".into());
    };
    let record = device
        .checked_sub(RECORD_DEVICE)
        .ok_or("the application record starts before the file")?;
    Ok(Dxgi::Shared(VendorEntry {
        vendor: u16_at(data, record + RECORD_VENDOR)?,
        device: u16_at(data, device)?,
        driver: c_string(data, driver)?,
        description: c_string(data, pointer(data, &image, record + RECORD_DESCRIPTION)?)?,
    }))
}

/// The list D3DMDetectApplication walks: its file offset, entry size and
/// number of entries.
fn named_list(data: &[u8], image: &Image) -> Result<(usize, usize, usize), String> {
    let text = image
        .section("__TEXT", "__text")
        .ok_or("the binary has no code section")?;
    let code = &data[text.file_range()];
    let mut found = Vec::new();
    for (at, window) in code.windows(14).enumerate() {
        // addq $stride, %r13; cmpq $size, %r13; jne rel8
        if window[..3] != ADDQ_R13 || window[4..7] != CMPQ_R13 || window[11] != JNE_REL8 {
            continue;
        }
        let back = at + 13;
        let Some(target) = back.checked_add_signed(isize::from(window[12] as i8)) else {
            continue;
        };
        let Some(leaq) = target.checked_sub(LEAQ_RIP_LEN) else {
            continue;
        };
        let leaq_bytes = &code[leaq..target];
        let is_leaq_rip = matches!(leaq_bytes[0], 0x48 | 0x4C)
            && leaq_bytes[1] == 0x8D
            && leaq_bytes[2] & 0xC7 == 0x05;
        if !is_leaq_rip || leaq < XORL_R13D.len() || code[leaq - 3..leaq] != XORL_R13D {
            continue;
        }
        let displacement =
            i32::from_le_bytes([leaq_bytes[3], leaq_bytes[4], leaq_bytes[5], leaq_bytes[6]]);
        let stride = usize::from(window[3]);
        let size = read_u32(window, 7).unwrap_or_default() as usize;
        if stride == 0 || !size.is_multiple_of(stride) {
            continue;
        }
        let after_leaq = text.addr + target as u64;
        let address = after_leaq.wrapping_add_signed(i64::from(displacement));
        let Some(offset) = file_offset(image, address) else {
            continue;
        };
        let count = size / stride;
        if (0..count).all(|i| names_itself(data, image, offset + i * stride)) {
            found.push((offset, stride, count));
        }
    }
    match found[..] {
        [list] => Ok(list),
        _ => Err(format!(
            "the list of games D3DMetal names was found {} times",
            found.len()
        )),
    }
}

/// The file offset of `address`, where a section holds it in the file.
fn file_offset(image: &Image, address: u64) -> Option<usize> {
    image
        .sections
        .iter()
        .filter(|s| !s.zerofill)
        .find(|s| (s.addr..s.addr + s.size).contains(&address))
        .and_then(|s| usize::try_from(address - s.addr + u64::from(s.offset)).ok())
}

/// Whether the entry at `at` starts with a name and that name's length.
fn names_itself(data: &[u8], image: &Image, at: usize) -> bool {
    let name = pointer(data, image, at).and_then(|name| c_string(data, name));
    match (name, read_u64(data, at + NAME_LEN)) {
        (Ok(name), Some(len)) => !name.is_empty() && name.len() as u64 == len,
        _ => false,
    }
}

/// The games D3DMetal in `data` names itself, with the vendor, and in 3.0
/// the device, it gives each; `dxgi` says which layout the file holds.
pub(super) fn named_games(data: &[u8], dxgi: &Dxgi) -> Result<Vec<NamedGame>, String> {
    let image = Image::parse(data)?;
    let (start, stride, count) = named_list(data, &image)?;
    // 3.0 keeps a device per game beside its vendor; 4.0b3 takes the
    // device from its vendor table.
    let (vendor_at, device_at) = match dxgi {
        Dxgi::Shared(_) => (RECORD_VENDOR, Some(RECORD_DEVICE)),
        Dxgi::PerVendor(_) => (NAMED_VENDOR_V4B3, None),
    };
    (0..count)
        .map(|i| {
            let at = start + i * stride;
            let apple = read_u32(data, at + NAMED_KIND) == Some(APPLE_KIND);
            let exe = c_string(data, pointer(data, &image, at)?)?;
            let vendor = if apple {
                APPLE_VENDOR
            } else {
                u16_at(data, at + vendor_at)?
            };
            let device = match device_at {
                Some(_) if apple => Some(0),
                Some(offset) => Some(u16_at(data, at + offset)?),
                None => None,
            };
            Ok(NamedGame {
                exe,
                vendor,
                device,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;

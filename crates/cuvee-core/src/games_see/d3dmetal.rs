//! What D3DMetal's DXGI tells, read from its binary: the device, driver
//! and name each vendor gets, and the games D3DMetal names itself. Each is
//! read beside a site [`crate::sites`] found, or found by the code that
//! reads it, never at a fixed address.

use std::ops::Range;

use super::NamedGame;
use crate::macho::{CPU_TYPE_X86_64, Image, read_u32, read_u64, slices};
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

/// D3DMDetectApplication's loop over the games D3DMetal names, counting in
/// one of %r8 to %r15 (%r13 in 3.0 and 4.0b3, %r14 in 4.0b4): `xorl` of
/// it, then `leaq list(%rip), %reg`, then, as the loop's last
/// instructions, `addq $stride` to it, `cmpq $size` with it and `jne`
/// back to the instruction after the `leaq`. Each is its REX prefix and
/// opcode, then a ModRM byte naming the counter in its low bits.
const XORL_R8D: [u8; 2] = [0x45, 0x31];
const ADDQ_R8: [u8; 2] = [0x49, 0x83];
const CMPQ_R8: [u8; 2] = [0x49, 0x81];
/// The ModRM bytes of `xorl %rNd, %rNd`, `addq $imm8, %rN` and `cmpq
/// $imm32, %rN` for N = 8, the counter's low three bits or-ed in.
const XORL_MODRM: u8 = 0xC0;
const ADDQ_MODRM: u8 = 0xC0;
const CMPQ_MODRM: u8 = 0xF8;
/// The low three bits of a ModRM byte, the register they name.
const MODRM_RM: u8 = 0x07;
const MODRM_REG_SHIFT: u32 = 3;
const LEAQ_RIP_LEN: usize = 7;
const JNE_REL8: u8 = 0x75;
/// The loop's last instructions together: `addq` (4 bytes), `cmpq` (7)
/// and `jne` (2).
const NAMED_LOOP_TAIL: usize = 13;
/// After the loop, a match of the kind Apple's vendor goes to is given it:
/// `cmpl $12, 0x14(%reg)`, then within a few instructions `movq $0x106b,
/// vendor(%reg)`. That store's displacement is where an entry keeps its
/// vendor: 0x38 in 4.0b3, 0x30 in 3.0 and 4.0b4. Each is an optional REX
/// prefix (0x41 for %r8 to %r15, 0x48 or 0x49 for `movq`), its opcode, a
/// ModRM byte with an 8-bit displacement, then the rest.
const CMPL_IMM8: u8 = 0x83;
const CMPL_MODRM: u8 = 0x78;
const MOVQ_IMM32: u8 = 0xC7;
const MOVQ_MODRM: u8 = 0x40;
const REX_B: u8 = 0x41;
const REX_W: u8 = 0x48;
const REX_WB: u8 = 0x49;
/// How far past the loop's `jne` the kind's `cmpl` may start, and past
/// the `cmpl` the store: 3.0's are furthest, 0xCB and 2 bytes.
const KIND_CHECK_REACH: usize = 0x200;
const VENDOR_STORE_REACH: usize = 0x20;
/// Every entry of the list starts with its executable's name as a string
/// view, a pointer then the length, which the loop compares first. Another
/// loop of the same shape, over the swap chain's HUD metrics, walks a list
/// in zero-fill memory whose entries are no such pair.
const NAME_LEN: usize = 8;
/// An entry whose kind at 0x14 is 12 is given Apple's vendor at run time
/// (in 3.0 with device 0).
const NAMED_KIND: usize = 0x14;
const APPLE_KIND: u32 = 12;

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

/// The x86_64 binary of `data`, the file itself or that slice of a
/// universal file, with where it starts. Each slice of 4.0b4 holds the
/// same tables, and the loop over the games D3DMetal names is read as
/// x86_64 code, so the x86_64 slice tells for both.
fn x86_64(data: &[u8]) -> Result<(&[u8], usize), String> {
    let slice = slices(data)?
        .into_iter()
        .find(|s| s.cpu == CPU_TYPE_X86_64)
        .ok_or("the file has no x86_64 binary")?;
    Ok((&data[slice.range.clone()], slice.range.start))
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

/// Where the first site labelled `label` starts, among `sites` located at
/// `ranges`, in the binary that starts at `start` of the file.
fn site_at(sites: &[Site], ranges: &[Range<usize>], start: usize, label: &str) -> Option<usize> {
    sites
        .iter()
        .zip(ranges)
        .find(|(site, _)| site.label == label)
        .and_then(|(_, range)| range.start.checked_sub(start))
}

/// What the DXGI of `data`, judged by `sites` located at `ranges`, tells.
pub(super) fn dxgi(data: &[u8], sites: &[Site], ranges: &[Range<usize>]) -> Result<Dxgi, String> {
    let (data, start) = x86_64(data)?;
    let image = Image::parse(data)?;
    let site_at = |label| site_at(sites, ranges, start, label);
    if let Some(nvidia_device) = site_at(D3DMETAL_TABLE_DEVICE) {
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
        site_at(D3DMETAL_DEFAULT_DEVICE),
        site_at(D3DMETAL_DXGI_DRIVER),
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

/// The list D3DMDetectApplication walks, as its code reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NamedList {
    /// The list's file offset, its entries' size and their number.
    at: usize,
    stride: usize,
    count: usize,
    /// Where an entry keeps its vendor id.
    vendor_at: usize,
}

/// The list D3DMDetectApplication walks, found by its loop, which must be
/// there once.
fn named_list(data: &[u8], image: &Image) -> Result<NamedList, String> {
    let text = image
        .section("__TEXT", "__text")
        .ok_or("the binary has no code section")?;
    let code = &data[text.file_range()];
    let mut found = Vec::new();
    for (at, window) in code.windows(NAMED_LOOP_TAIL).enumerate() {
        // addq $stride, %rN; cmpq $size, %rN; jne rel8
        let counter = window[2] & MODRM_RM;
        if window[..2] != ADDQ_R8
            || window[2] & !MODRM_RM != ADDQ_MODRM
            || window[4..6] != CMPQ_R8
            || window[6] != CMPQ_MODRM | counter
            || window[11] != JNE_REL8
        {
            continue;
        }
        let back = at + NAMED_LOOP_TAIL;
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
        let xorl = [
            XORL_R8D[0],
            XORL_R8D[1],
            XORL_MODRM | counter << MODRM_REG_SHIFT | counter,
        ];
        if !is_leaq_rip || leaq < xorl.len() || code[leaq - xorl.len()..leaq] != xorl {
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
            found.push((offset, stride, count, back));
        }
    }
    match found[..] {
        [(at, stride, count, end)] => Ok(NamedList {
            at,
            stride,
            count,
            vendor_at: vendor_at(&code[end..]).ok_or(
                "the store of Apple's vendor into a game D3DMetal names was not found after its loop",
            )?,
        }),
        _ => Err(format!(
            "the list of games D3DMetal names was found {} times",
            found.len()
        )),
    }
}

/// Where a named game keeps its vendor id, from the first `cmpl $12,
/// 0x14(%reg)` in `code` and the `movq $0x106b, vendor(%reg)` after it.
fn vendor_at(code: &[u8]) -> Option<usize> {
    let kind = u8::try_from(NAMED_KIND).ok()?;
    let apple = u8::try_from(APPLE_KIND).ok()?;
    let reach = code.len().min(KIND_CHECK_REACH);
    let (check_end, high, register) = (0..reach).find_map(|at| {
        let (high, rest) = match code[at..] {
            [REX_B, ref rest @ ..] => (true, rest),
            ref rest => (false, rest),
        };
        match *rest {
            [CMPL_IMM8, modrm, k, a, ..]
                if modrm & !MODRM_RM == CMPL_MODRM && k == kind && a == apple =>
            {
                Some((at + usize::from(high) + 4, high, modrm & MODRM_RM))
            }
            _ => None,
        }
    })?;
    let rex = if high { REX_WB } else { REX_W };
    let store = [APPLE_VENDOR.to_le_bytes(), [0; 2]].concat();
    let after = &code[check_end..code.len().min(check_end + VENDOR_STORE_REACH)];
    after.windows(8).find_map(|w| {
        (w[0] == rex && w[1] == MOVQ_IMM32 && w[2] == MOVQ_MODRM | register && w[4..] == store[..])
            .then_some(usize::from(w[3]))
    })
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
    let (data, _) = x86_64(data)?;
    let image = Image::parse(data)?;
    let list = named_list(data, &image)?;
    // 3.0 keeps a device per game beside its vendor; 4.0 takes the device
    // from its vendor table.
    let device_at = match dxgi {
        Dxgi::Shared(_) => Some(RECORD_DEVICE),
        Dxgi::PerVendor(_) => None,
    };
    (0..list.count)
        .map(|i| {
            let at = list.at + i * list.stride;
            let apple = read_u32(data, at + NAMED_KIND) == Some(APPLE_KIND);
            let exe = c_string(data, pointer(data, &image, at)?)?;
            let vendor = if apple {
                APPLE_VENDOR
            } else {
                u16_at(data, at + list.vendor_at)?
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

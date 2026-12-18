//! Just enough of the Windows PE format to find a section in a DLL, to
//! tell an ARM64X image, and to tell whether two DLLs are the same build.

use std::ops::Range;

use object::LittleEndian as LE;
use object::read::pe::{ImageNtHeaders, PeFile, PeFile32, PeFile64};
use object::{FileKind, pe};

use crate::authenticode;

/// The first bytes of every PE file (the DOS header's `e_magic`).
const MZ: &[u8] = b"MZ";
/// The section only an ARM64X image has: the table that maps its arm64
/// code to its x64-compatible (ARM64EC) code.
pub(crate) const ARM64X_SECTION: &str = ".a64xrm";

/// One section's bytes in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Section {
    pub name: String,
    pub file: Range<usize>,
}

#[derive(Debug, Clone)]
pub(crate) struct Image {
    pub machine: u16,
    pub sections: Vec<Section>,
}

/// Whether `data` starts as a PE file does. Only a file that parses with
/// [`Image::parse`] is one.
pub(crate) fn looks_like_pe(data: &[u8]) -> bool {
    data.starts_with(MZ)
}

impl Image {
    pub(crate) fn parse(data: &[u8]) -> Result<Image, String> {
        match FileKind::parse(data).map_err(not_pe)? {
            FileKind::Pe32 => Self::of(&PeFile32::parse(data).map_err(not_pe)?, data.len()),
            FileKind::Pe64 => Self::of(&PeFile64::parse(data).map_err(not_pe)?, data.len()),
            _ => Err("the file is not a Windows DLL".into()),
        }
    }

    fn of<H: ImageNtHeaders>(file: &PeFile<'_, H>, len: usize) -> Result<Image, String> {
        let machine = file.nt_headers().file_header().machine.get(LE).0;
        let mut sections = Vec::new();
        for header in file.section_table().iter() {
            let raw = header.name;
            let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
            let name = String::from_utf8_lossy(&raw[..end]).into_owned();
            let start = header.pointer_to_raw_data.get(LE) as usize;
            let size = header.size_of_raw_data.get(LE) as usize;
            let file = start..start + size;
            if file.end > len {
                return Err(format!("section {name} runs past the end of the file"));
            }
            sections.push(Section { name, file });
        }
        Ok(Image { machine, sections })
    }

    /// The bytes of the one section called `name`; `None` when there is
    /// none or more than one.
    pub(crate) fn section(&self, name: &str) -> Option<&Section> {
        let mut named = self.sections.iter().filter(|s| s.name == name);
        match (named.next(), named.next()) {
            (Some(section), None) => Some(section),
            _ => None,
        }
    }

    /// Whether this is an ARM64X image, which holds arm64 and ARM64EC code
    /// side by side and so some constants twice, once for each.
    pub(crate) fn is_arm64x(&self) -> bool {
        self.machine == pe::IMAGE_FILE_MACHINE_ARM64.0
            && self.sections.iter().any(|s| s.name == ARM64X_SECTION)
    }

    /// How many copies of one patch place the image holds: two in an
    /// ARM64X image, one for its arm64 view and one for its ARM64EC view,
    /// else one.
    pub(crate) fn views(&self) -> usize {
        if self.is_arm64x() { ARM64X_VIEWS } else { 1 }
    }

    /// Checks `hits`, where one patch place of `len` bytes was found in
    /// `data`: one per view of the image, and in an ARM64X image both
    /// holding the same bytes, so they are patched together. Any other
    /// count is refused, since which one to patch would be a guess.
    pub(crate) fn one_per_view(
        &self,
        data: &[u8],
        hits: &[usize],
        len: usize,
    ) -> Result<(), String> {
        let views = self.views();
        match hits {
            [] => Err("not found in the file".into()),
            _ if hits.len() != views && views == ARM64X_VIEWS => Err(format!(
                "found {} times where an ARM64X image holds it twice",
                hits.len()
            )),
            _ if hits.len() != views => Err(format!(
                "found {} times, so which one to patch is unknown",
                hits.len()
            )),
            [first, rest @ ..] => {
                let form = data.get(*first..first + len);
                if rest.iter().all(|at| data.get(*at..at + len) == form) {
                    Ok(())
                } else {
                    Err("found twice, in two different forms".into())
                }
            }
        }
    }
}

/// The views of an ARM64X image, each with its own copy of the code and
/// constants a patch changes.
const ARM64X_VIEWS: usize = 2;

fn not_pe(error: object::read::Error) -> String {
    format!("the file is not a Windows DLL ({error})")
}

/// Whether `a` and `b` are the same build, either possibly changed at
/// `masked` and signed or not: equal byte for byte once both are without
/// a signature, apart from `masked` (the patch sites, as file offsets,
/// which a signature at the end never moves) and the checksum, which
/// follows the bytes. Returns why not.
pub(crate) fn same_build(a: &[u8], b: &[u8], masked: &[Range<usize>]) -> Result<(), String> {
    let strip = |data: &[u8]| {
        authenticode::without_signature(data).map_err(|e| format!("the file cannot be read: {e}"))
    };
    let (a, b) = (strip(a)?, strip(b)?);
    if a.len() != b.len() {
        return Err("the files differ in length".into());
    }
    let checksum = authenticode::checksum_field(&a).map_err(|e| e.to_string())?;
    let mut ignored = masked.to_vec();
    ignored.push(checksum..checksum + 4);
    match a
        .iter()
        .zip(&b)
        .enumerate()
        .find(|&(at, (x, y))| x != y && !ignored.iter().any(|r| r.contains(&at)))
    {
        Some((at, _)) => Err(format!(
            "the files differ at {at:#x}, outside the patch sites"
        )),
        None => Ok(()),
    }
}

/// PE files with named sections, built byte by byte for tests.
#[cfg(any(test, feature = "test-support"))]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test support: a panic is the test's failure"
)]
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        unused_imports,
        reason = "some parts serve only core's own tests"
    )
)]
pub(crate) mod testing {
    use crate::authenticode::testing::{FILE_ALIGNMENT, PE_HEADER};

    pub(crate) use crate::authenticode::testing::{AMD64, I386};
    /// `IMAGE_FILE_MACHINE_ARM64`.
    pub(crate) const ARM64: u16 = 0xaa64;
    /// Where the first section's bytes start in a built file.
    const SECTIONS_START: usize = FILE_ALIGNMENT;

    /// A DLL for `machine` holding `sections`, each `(name, bytes)` padded
    /// to the file alignment, one after another.
    pub(crate) fn dll(machine: u16, sections: &[(&str, &[u8])]) -> Vec<u8> {
        let wide = machine != I386;
        let optional_size: usize = if wide { 240 } else { 224 };
        let mut out = vec![0; SECTIONS_START];
        out[..2].copy_from_slice(b"MZ");
        out[0x3c..0x40].copy_from_slice(&(PE_HEADER as u32).to_le_bytes());
        let mut header = Vec::new();
        header.extend_from_slice(b"PE\0\0");
        header.extend_from_slice(&machine.to_le_bytes());
        header.extend_from_slice(&(sections.len() as u16).to_le_bytes());
        header.extend_from_slice(&[0; 12]);
        header.extend_from_slice(&(optional_size as u16).to_le_bytes());
        header.extend_from_slice(&0x2102u16.to_le_bytes());
        let mut optional = vec![0u8; optional_size];
        let put16 =
            |o: &mut [u8], at: usize, v: u16| o[at..at + 2].copy_from_slice(&v.to_le_bytes());
        let put32 =
            |o: &mut [u8], at: usize, v: u32| o[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put16(&mut optional, 0, if wide { 0x20b } else { 0x10b });
        put32(&mut optional, 32, 0x1000);
        put32(&mut optional, 36, FILE_ALIGNMENT as u32);
        put16(&mut optional, 40, 6);
        put16(&mut optional, 48, 6);
        put32(&mut optional, 56, 0x1000 * (sections.len() as u32 + 1));
        put32(&mut optional, 60, FILE_ALIGNMENT as u32);
        put16(&mut optional, 68, 3);
        put32(&mut optional, if wide { 108 } else { 92 }, 16);
        header.extend_from_slice(&optional);
        let mut at = SECTIONS_START;
        for (index, (name, bytes)) in sections.iter().enumerate() {
            let size = bytes.len().next_multiple_of(FILE_ALIGNMENT);
            let mut section = [0u8; 40];
            section[..name.len()].copy_from_slice(name.as_bytes());
            section[8..12].copy_from_slice(&(size as u32).to_le_bytes());
            section[12..16].copy_from_slice(&(0x1000 * (index as u32 + 1)).to_le_bytes());
            section[16..20].copy_from_slice(&(size as u32).to_le_bytes());
            section[20..24].copy_from_slice(&(at as u32).to_le_bytes());
            section[36..40].copy_from_slice(&0x4000_0040u32.to_le_bytes());
            header.extend_from_slice(&section);
            at += size;
        }
        out[PE_HEADER..PE_HEADER + header.len()].copy_from_slice(&header);
        for (_, bytes) in sections {
            let mut block = bytes.to_vec();
            block.resize(bytes.len().next_multiple_of(FILE_ALIGNMENT), 0);
            out.extend(block);
        }
        out
    }

    /// `text` as UTF-16LE, as Windows code keeps wide strings.
    pub(crate) fn wide(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }
}

#[cfg(test)]
mod tests;

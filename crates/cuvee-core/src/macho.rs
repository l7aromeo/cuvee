//! Just enough of the Mach-O format to find sections in a file and to
//! tell whether two files are the same build.

use std::ops::Range;

/// Thin 64-bit Mach-O, little-endian: the only layout the patch sites hold for.
pub(crate) const MH_MAGIC_64: u32 = 0xFEED_FACF;
/// Universal ("fat") files, read big-endian, in either byte order.
const FAT_MAGICS: [u32; 2] = [0xCAFE_BABE, 0xBEBA_FECA];
pub(crate) const CPU_TYPE_X86_64: u32 = 0x0100_0007;
/// Wine's arm64 Unix side, such as CrossOver 27's `aarch64-unix/ntdll.so`.
pub(crate) const CPU_TYPE_ARM64: u32 = 0x0100_000C;
/// The processors whose thin binaries the engine reads.
const CPU_TYPES: [u32; 2] = [CPU_TYPE_X86_64, CPU_TYPE_ARM64];
const HEADER_LEN: usize = 32;
const LC_SEGMENT_64: u32 = 0x19;
const LC_CODE_SIGNATURE: u32 = 0x1D;
const SEGMENT_COMMAND_LEN: usize = 72;
const SECTION_LEN: usize = 80;
/// Section types with no bytes in the file (S_ZEROFILL, S_GB_ZEROFILL,
/// S_THREAD_LOCAL_ZEROFILL).
const ZEROFILL_TYPES: [u32; 3] = [0x1, 0xC, 0x12];
const SECTION_TYPE_MASK: u32 = 0xFF;
/// Segment holding the code signature and symbol tables; signing rewrites it.
const LINKEDIT: &str = "__LINKEDIT";

/// Fields a re-signature changes: `(load command, segment name or "",
/// byte range inside the command)`. In a segment_command_64 vmsize sits at
/// 32..40 and filesize at 48..56; in a linkedit_data_command datasize sits
/// at 12..16. Nothing else outside __LINKEDIT's contents differs between an
/// original and the same file signed ad hoc (checked on CrossOver Preview
/// 27.0.0.41303's winemac.so and win32u.so and on D3DMetal 4.0b3).
const SIGNING_FIELDS: [(u32, &str, Range<usize>); 3] = [
    (LC_SEGMENT_64, LINKEDIT, 32..40),
    (LC_SEGMENT_64, LINKEDIT, 48..56),
    (LC_CODE_SIGNATURE, "", 12..16),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Section {
    pub segment: String,
    pub name: String,
    pub addr: u64,
    pub size: u64,
    pub offset: u32,
    pub zerofill: bool,
}

impl Section {
    /// Bytes of the section inside the file; empty for zerofill.
    pub(crate) fn file_range(&self) -> Range<usize> {
        if self.zerofill {
            return 0..0;
        }
        let start = self.offset as usize;
        start..start + self.size as usize
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Image {
    pub sections: Vec<Section>,
    commands_end: usize,
}

impl Image {
    pub(crate) fn parse(data: &[u8]) -> Result<Image, String> {
        let magic = read_u32(data, 0).ok_or("the file is too short to be a Mach-O binary")?;
        if FAT_MAGICS.contains(&u32::from_be_bytes(magic.to_le_bytes())) {
            return Err("the file is a universal binary, not a thin one".into());
        }
        if magic != MH_MAGIC_64 {
            return Err("the file is not a 64-bit Mach-O binary".into());
        }
        if !read_u32(data, 4).is_some_and(|cpu| CPU_TYPES.contains(&cpu)) {
            return Err("the binary is neither x86_64 nor arm64".into());
        }
        let ncmds = read_u32(data, 16).ok_or(TRUNCATED)? as usize;
        let sizeofcmds = read_u32(data, 20).ok_or(TRUNCATED)? as usize;
        let commands_end = HEADER_LEN + sizeofcmds;
        if commands_end > data.len() {
            return Err(TRUNCATED.into());
        }
        let mut sections = Vec::new();
        let mut at = HEADER_LEN;
        for _ in 0..ncmds {
            let cmd = read_u32(data, at).ok_or(TRUNCATED)?;
            let cmdsize = read_u32(data, at + 4).ok_or(TRUNCATED)? as usize;
            if cmdsize < 8 || at + cmdsize > commands_end {
                return Err("a load command runs past the load commands".into());
            }
            if cmd == LC_SEGMENT_64 {
                let nsects = read_u32(data, at + 64).ok_or(TRUNCATED)? as usize;
                if SEGMENT_COMMAND_LEN + nsects * SECTION_LEN > cmdsize {
                    return Err("a segment lists more sections than it holds".into());
                }
                for i in 0..nsects {
                    let s = at + SEGMENT_COMMAND_LEN + i * SECTION_LEN;
                    let section = Section {
                        name: name16(data, s).ok_or(TRUNCATED)?,
                        segment: name16(data, s + 16).ok_or(TRUNCATED)?,
                        addr: read_u64(data, s + 32).ok_or(TRUNCATED)?,
                        size: read_u64(data, s + 40).ok_or(TRUNCATED)?,
                        offset: read_u32(data, s + 48).ok_or(TRUNCATED)?,
                        zerofill: ZEROFILL_TYPES.contains(
                            &(read_u32(data, s + 64).ok_or(TRUNCATED)? & SECTION_TYPE_MASK),
                        ),
                    };
                    if section.file_range().end > data.len() {
                        return Err(format!(
                            "section {} runs past the end of the file",
                            section.name
                        ));
                    }
                    sections.push(section);
                }
            }
            at += cmdsize;
        }
        Ok(Image {
            sections,
            commands_end,
        })
    }

    pub(crate) fn section(&self, segment: &str, name: &str) -> Option<&Section> {
        self.sections
            .iter()
            .find(|s| s.segment == segment && s.name == name)
    }
}

const TRUNCATED: &str = "the Mach-O load commands are truncated";

/// Whether `a` and `b` are the same build, one possibly patched and
/// re-signed. The header must be identical; load commands identical except
/// [`SIGNING_FIELDS`]; every section outside __LINKEDIT byte-identical
/// except inside `masked` (the patch sites, as file offsets, which are the
/// same in both once the load commands agree). Returns why not.
pub(crate) fn same_build(a: &[u8], b: &[u8], masked: &[Range<usize>]) -> Result<(), String> {
    let image_a = Image::parse(a)?;
    let image_b = Image::parse(b)?;
    if a.get(..HEADER_LEN) != b.get(..HEADER_LEN) {
        return Err("the Mach-O headers differ".into());
    }
    if image_a.commands_end != image_b.commands_end {
        return Err("the load commands differ in size".into());
    }
    let mut at = HEADER_LEN;
    while at < image_a.commands_end {
        let cmd = read_u32(a, at).ok_or(TRUNCATED)?;
        let size = read_u32(a, at + 4).ok_or(TRUNCATED)? as usize;
        if size < 8 || at + size > image_a.commands_end {
            break;
        }
        let segment = if cmd == LC_SEGMENT_64 {
            name16(a, at + 8).unwrap_or_default()
        } else {
            String::new()
        };
        let allowed: Vec<Range<usize>> = SIGNING_FIELDS
            .iter()
            .filter(|(c, s, _)| *c == cmd && *s == segment)
            .map(|(_, _, r)| at + r.start..at + r.end)
            .collect();
        if !equal_except(a, b, at..at + size, &allowed) {
            return Err(format!("load command {cmd:#x} at {at:#x} differs"));
        }
        at += size;
    }
    if image_a.sections != image_b.sections {
        return Err("the section tables differ".into());
    }
    for section in image_a.sections.iter().filter(|s| s.segment != LINKEDIT) {
        if !equal_except(a, b, section.file_range(), masked) {
            return Err(format!(
                "section {},{} differs outside the patch sites",
                section.segment, section.name
            ));
        }
    }
    Ok(())
}

fn equal_except(a: &[u8], b: &[u8], range: Range<usize>, masked: &[Range<usize>]) -> bool {
    let (Some(x), Some(y)) = (a.get(range.clone()), b.get(range.clone())) else {
        return false;
    };
    x.iter()
        .zip(y)
        .enumerate()
        .all(|(i, (p, q))| p == q || masked.iter().any(|m| m.contains(&(range.start + i))))
}

pub(crate) fn read_u32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

pub(crate) fn read_u64(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(data.get(at..at + 8)?.try_into().ok()?))
}

fn name16(data: &[u8], at: usize) -> Option<String> {
    let raw = data.get(at..at + 16)?;
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    Some(String::from_utf8_lossy(&raw[..end]).into_owned())
}

/// Builds small Mach-O images for tests: one __TEXT,__text section, a
/// __LINKEDIT segment and a code signature command.
#[cfg(any(test, feature = "test-support"))]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test support: a panic is the test's failure"
)]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "some parts serve only core's own tests")
)]
pub(crate) mod testing {
    use super::*;

    /// File offset (and virtual address) of __text in built images.
    pub(crate) const TEXT_OFFSET: usize = 0x200;

    pub(crate) fn image(text: &[u8], linkedit: &[u8]) -> Vec<u8> {
        let linkedit_offset = TEXT_OFFSET + text.len();
        let mut out = vec![0u8; linkedit_offset + linkedit.len()];
        let mut cmds = Vec::new();
        // __TEXT with one section
        cmds.extend(u32s(&[
            LC_SEGMENT_64,
            (SEGMENT_COMMAND_LEN + SECTION_LEN) as u32,
        ]));
        cmds.extend(name(b"__TEXT"));
        cmds.extend(u64s(&[
            0,
            linkedit_offset as u64,
            0,
            linkedit_offset as u64,
        ]));
        cmds.extend(u32s(&[5, 5, 1, 0]));
        cmds.extend(name(b"__text"));
        cmds.extend(name(b"__TEXT"));
        cmds.extend(u64s(&[TEXT_OFFSET as u64, text.len() as u64]));
        cmds.extend(u32s(&[TEXT_OFFSET as u32, 4, 0, 0, 0x8000_0400, 0, 0, 0]));
        // __LINKEDIT
        cmds.extend(u32s(&[LC_SEGMENT_64, SEGMENT_COMMAND_LEN as u32]));
        cmds.extend(name(b"__LINKEDIT"));
        let le = linkedit_offset as u64;
        let ll = linkedit.len() as u64;
        cmds.extend(u64s(&[le, ll, le, ll]));
        cmds.extend(u32s(&[1, 1, 0, 0]));
        // LC_CODE_SIGNATURE covering all of __LINKEDIT
        cmds.extend(u32s(&[
            LC_CODE_SIGNATURE,
            16,
            linkedit_offset as u32,
            linkedit.len() as u32,
        ]));
        let header = u32s(&[
            MH_MAGIC_64,
            CPU_TYPE_X86_64,
            3,
            6,
            3,
            cmds.len() as u32,
            0x85,
            0,
        ]);
        out[..HEADER_LEN].copy_from_slice(&header);
        out[HEADER_LEN..HEADER_LEN + cmds.len()].copy_from_slice(&cmds);
        out[TEXT_OFFSET..linkedit_offset].copy_from_slice(text);
        out[linkedit_offset..].copy_from_slice(linkedit);
        out
    }

    /// Where [`image_of`] puts its first section: room for the load
    /// commands of a few segments.
    const SECTIONS_OFFSET: usize = 0x400;
    /// Alignment of each section [`image_of`] lays out.
    const SECTION_ALIGN: usize = 0x10;

    /// Where [`image_of`] lays sections of `lens` bytes, file offset and
    /// address alike, then where the next would go.
    pub(crate) fn section_offsets(lens: &[usize]) -> Vec<usize> {
        let mut placed = Vec::with_capacity(lens.len() + 1);
        let mut at = SECTIONS_OFFSET;
        for len in lens {
            placed.push(at);
            at = (at + len).next_multiple_of(SECTION_ALIGN);
        }
        placed.push(at);
        placed
    }

    /// An image holding `sections`, each `(segment, section, bytes)`, one
    /// after another from [`SECTIONS_OFFSET`], each at a virtual address
    /// equal to its file offset; then __LINKEDIT and a code signature
    /// command, as [`image`] has them.
    pub(crate) fn image_of(sections: &[(&str, &str, &[u8])]) -> Vec<u8> {
        let lens: Vec<usize> = sections.iter().map(|(_, _, bytes)| bytes.len()).collect();
        let mut placed = section_offsets(&lens);
        let linkedit_offset = placed.pop().unwrap_or(SECTIONS_OFFSET);
        let mut segments: Vec<&str> = Vec::new();
        for (segment, ..) in sections {
            if !segments.contains(segment) {
                segments.push(segment);
            }
        }
        let mut cmds = Vec::new();
        for segname in &segments {
            let own: Vec<SectionSpec> = sections
                .iter()
                .zip(&placed)
                .filter(|((s, ..), _)| s == segname)
                .map(|((_, section, bytes), &offset)| {
                    let (addr, len) = (offset as u64, bytes.len() as u64);
                    (section.as_bytes(), addr, len, offset as u32, 0)
                })
                .collect();
            let size = SEGMENT_COMMAND_LEN + own.len() * SECTION_LEN;
            cmds.extend(segment(segname.as_bytes(), &own, own.len() as u32, size));
        }
        cmds.extend(u32s(&[LC_SEGMENT_64, SEGMENT_COMMAND_LEN as u32]));
        cmds.extend(name(b"__LINKEDIT"));
        let le = linkedit_offset as u64;
        cmds.extend(u64s(&[le, 0, le, 0]));
        cmds.extend(u32s(&[1, 1, 0, 0]));
        cmds.extend(u32s(&[LC_CODE_SIGNATURE, 16, linkedit_offset as u32, 0]));
        assert!(
            HEADER_LEN + cmds.len() <= SECTIONS_OFFSET,
            "too many sections"
        );
        let header = u32s(&[
            MH_MAGIC_64,
            CPU_TYPE_X86_64,
            3,
            6,
            segments.len() as u32 + 2,
            cmds.len() as u32,
            0x85,
            0,
        ]);
        let mut out = vec![0u8; linkedit_offset];
        out[..HEADER_LEN].copy_from_slice(&header);
        out[HEADER_LEN..HEADER_LEN + cmds.len()].copy_from_slice(&cmds);
        for ((_, _, bytes), &offset) in sections.iter().zip(&placed) {
            out[offset..offset + bytes.len()].copy_from_slice(bytes);
        }
        out
    }

    /// A header and exactly these load commands, then `trailing` bytes
    /// counted in sizeofcmds, and nothing after.
    pub(crate) fn raw(commands: &[Vec<u8>], trailing: &[u8]) -> Vec<u8> {
        let size: usize = commands.iter().map(Vec::len).sum::<usize>() + trailing.len();
        let mut out = u32s(&[
            MH_MAGIC_64,
            CPU_TYPE_X86_64,
            3,
            6,
            commands.len() as u32,
            size as u32,
            0x85,
            0,
        ]);
        out.extend(commands.concat());
        out.extend(trailing);
        out
    }

    /// `data`, an image built here, as a linker leaves it before signing:
    /// without its code signature command or the bytes that command
    /// covers, which end the file. codesign refuses the made-up signature
    /// the builders write, and signs this. An image with no such command
    /// comes back as it is.
    pub(crate) fn unsigned(data: &[u8]) -> Vec<u8> {
        let ncmds = read_u32(data, 16).unwrap() as usize;
        let sizeofcmds = read_u32(data, 20).unwrap() as usize;
        let mut commands = Vec::new();
        let mut signature = None;
        let mut at = HEADER_LEN;
        for _ in 0..ncmds {
            let cmd = read_u32(data, at).unwrap();
            let size = read_u32(data, at + 4).unwrap() as usize;
            if cmd == LC_CODE_SIGNATURE {
                signature = Some((
                    read_u32(data, at + 8).unwrap() as usize,
                    read_u32(data, at + 12).unwrap() as usize,
                ));
            } else {
                commands.push(data[at..at + size].to_vec());
            }
            at += size;
        }
        let Some((start, len)) = signature else {
            return data.to_vec();
        };
        assert_eq!(start + len, data.len(), "the signature ends the file");
        for command in &mut commands {
            if read_u32(command, 0) == Some(LC_SEGMENT_64)
                && name16(command, 8).as_deref() == Some(LINKEDIT)
            {
                // vmsize and filesize: the signature leaves __LINKEDIT.
                for field in [32, 48] {
                    let size = read_u64(command, field).unwrap() - len as u64;
                    command[field..field + 8].copy_from_slice(&size.to_le_bytes());
                }
            }
        }
        let commands = commands.concat();
        let mut out = data[..start].to_vec();
        out[16..20].copy_from_slice(&(ncmds as u32 - 1).to_le_bytes());
        out[20..24].copy_from_slice(&(commands.len() as u32).to_le_bytes());
        out[HEADER_LEN..HEADER_LEN + sizeofcmds].fill(0);
        out[HEADER_LEN..HEADER_LEN + commands.len()].copy_from_slice(&commands);
        out
    }

    /// `data`, an image built here, marked as built for `cpu`.
    pub(crate) fn for_cpu(mut data: Vec<u8>, cpu: u32) -> Vec<u8> {
        data[4..8].copy_from_slice(&cpu.to_le_bytes());
        data
    }

    /// One section of a segment command: `(name, addr, size, offset, flags)`.
    pub(crate) type SectionSpec<'a> = (&'a [u8], u64, u64, u32, u32);

    /// A segment_command_64 with these sections, padded to `cmdsize` when
    /// that is larger than the sections need, and claiming `nsects`.
    pub(crate) fn segment(
        segname: &[u8],
        sections: &[SectionSpec],
        nsects: u32,
        cmdsize: usize,
    ) -> Vec<u8> {
        let mut cmd = u32s(&[LC_SEGMENT_64, cmdsize as u32]);
        cmd.extend(name(segname));
        cmd.extend(u64s(&[0, 0, 0, 0]));
        cmd.extend(u32s(&[5, 5, nsects, 0]));
        for (sectname, addr, size, offset, flags) in sections {
            cmd.extend(name(sectname));
            cmd.extend(name(segname));
            cmd.extend(u64s(&[*addr, *size]));
            cmd.extend(u32s(&[*offset, 4, 0, 0, *flags, 0, 0, 0]));
        }
        cmd.resize(cmdsize.max(cmd.len()), 0);
        cmd
    }

    /// A load command of `cmdsize` bytes the parser does not interpret.
    pub(crate) fn other(cmd: u32, cmdsize: u32) -> Vec<u8> {
        let mut out = u32s(&[cmd, cmdsize]);
        out.resize(cmdsize.max(8) as usize, 0);
        out
    }

    fn u32s(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    fn u64s(values: &[u64]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    fn name(text: &[u8]) -> [u8; 16] {
        let mut out = [0; 16];
        out[..text.len()].copy_from_slice(text);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{TEXT_OFFSET, image, other, raw, segment};
    use super::*;

    /// CPU_TYPE_I386, a processor whose binaries the engine never reads.
    const CPU_TYPE_I386: u32 = 0x0000_0007;

    #[test]
    fn x86_64_and_arm64_binaries_are_read_and_others_refused() {
        let text = [0x90; 16];
        for cpu in [CPU_TYPE_X86_64, CPU_TYPE_ARM64] {
            let data = super::testing::for_cpu(image(&text, &[]), cpu);
            assert!(Image::parse(&data).is_ok(), "{cpu:#x}");
        }
        let i386 = super::testing::for_cpu(image(&text, &[]), CPU_TYPE_I386);
        assert_eq!(
            Image::parse(&i386).unwrap_err(),
            "the binary is neither x86_64 nor arm64"
        );
    }

    /// A load command type with no meaning to the parser.
    const LC_OTHER: u32 = 0x99;
    /// S_REGULAR with the attributes a code section carries.
    const CODE: u32 = 0x8000_0400;
    /// S_ZEROFILL.
    const ZEROFILL: u32 = 0x1;
    /// Where image() puts its load commands: __TEXT (one section), then
    /// __LINKEDIT, then LC_CODE_SIGNATURE.
    const LINKEDIT_CMD: usize = HEADER_LEN + SEGMENT_COMMAND_LEN + SECTION_LEN;
    const SIGNATURE_CMD: usize = LINKEDIT_CMD + SEGMENT_COMMAND_LEN;

    #[test]
    fn load_commands_may_end_exactly_at_the_end_of_the_file() {
        let data = raw(&[other(LC_OTHER, 8)], &[]);
        let img = Image::parse(&data).unwrap();
        assert!(img.sections.is_empty());
        assert_eq!(same_build(&data, &data, &[]), Ok(()));
    }

    #[test]
    fn load_commands_claimed_past_the_file_are_truncated() {
        let mut data = raw(&[], &[]);
        data[20..24].copy_from_slice(&4u32.to_le_bytes());
        assert_eq!(Image::parse(&data).unwrap_err(), TRUNCATED);
    }

    #[test]
    fn a_load_command_shorter_than_its_own_header_is_refused() {
        let mut short = other(LC_OTHER, 8);
        short[4..8].copy_from_slice(&4u32.to_le_bytes());
        let data = raw(&[short], &[]);
        assert!(Image::parse(&data).is_err());
    }

    #[test]
    fn a_load_command_running_past_the_others_is_refused() {
        let mut long = other(LC_OTHER, 8);
        long[4..8].copy_from_slice(&16u32.to_le_bytes());
        let data = raw(&[long], &[0; 8]);
        assert!(Image::parse(&data).is_ok(), "16 bytes do fit");
        let mut data = raw(&[long_command(32)], &[0; 8]);
        data.extend([0; 64]);
        assert!(Image::parse(&data).is_err());
    }

    fn long_command(cmdsize: u32) -> Vec<u8> {
        let mut cmd = other(LC_OTHER, 16);
        cmd[4..8].copy_from_slice(&cmdsize.to_le_bytes());
        cmd
    }

    #[test]
    fn a_segment_claiming_more_sections_than_it_holds_is_refused() {
        let seg = segment(b"__TEXT", &[], 1, SEGMENT_COMMAND_LEN);
        // A next command long enough that reading a section would succeed.
        let data = raw(&[seg, other(LC_OTHER, SECTION_LEN as u32)], &[]);
        assert_eq!(
            Image::parse(&data).unwrap_err(),
            "a segment lists more sections than it holds"
        );
    }

    #[test]
    fn a_segment_padded_past_its_sections_is_read() {
        let seg = segment(b"__LINKEDIT", &[], 0, SEGMENT_COMMAND_LEN + 8);
        assert!(Image::parse(&raw(&[seg], &[])).is_ok());
    }

    #[test]
    fn every_section_of_a_segment_is_read_at_its_place() {
        let seg = segment(
            b"__DATA",
            &[
                (b"__data", 0x1000, 8, 0x200, 0),
                (b"__bss", 0x2000, 0x10_0000, 0, ZEROFILL),
                (b"__const", 0x3000, 4, 0x208, CODE),
            ],
            3,
            SEGMENT_COMMAND_LEN + 3 * SECTION_LEN,
        );
        let mut data = raw(&[seg], &[]);
        data.resize(0x20C, 0);
        let img = Image::parse(&data).unwrap();
        let summary: Vec<(&str, u64, u64, u32, bool)> = img
            .sections
            .iter()
            .map(|s| (s.name.as_str(), s.addr, s.size, s.offset, s.zerofill))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("__data", 0x1000, 8, 0x200, false),
                ("__bss", 0x2000, 0x10_0000, 0, true),
                ("__const", 0x3000, 4, 0x208, false),
            ]
        );
        assert!(img.sections.iter().all(|s| s.segment == "__DATA"));
        assert_eq!(img.section("__DATA", "__const").unwrap().addr, 0x3000);
        assert_eq!(img.section("__DATA", "__text"), None);
        assert_eq!(img.section("__TEXT", "__data"), None);
    }

    #[test]
    fn a_section_past_the_end_of_the_file_is_refused() {
        let seg = segment(
            b"__DATA",
            &[(b"__data", 0x1000, 8, 0x200, 0)],
            1,
            SEGMENT_COMMAND_LEN + SECTION_LEN,
        );
        let mut data = raw(&[seg], &[]);
        data.resize(0x207, 0);
        assert!(Image::parse(&data).is_err());
        data.push(0);
        assert!(Image::parse(&data).is_ok());
    }

    /// Bytes after the last load command that sizeofcmds still counts, as
    /// a linker may leave: compared up to where they stop looking like a
    /// load command.
    #[test]
    fn padding_after_the_load_commands_is_tolerated() {
        for trailing in [
            [LC_OTHER, 4].map(u32::to_le_bytes).concat(),
            [LC_OTHER, 0x1000].map(u32::to_le_bytes).concat(),
        ] {
            let data = raw(&[other(LC_OTHER, 8)], &trailing);
            assert_eq!(same_build(&data, &data, &[]), Ok(()), "{trailing:?}");
        }
    }

    #[test]
    fn a_command_after_an_eight_byte_one_is_still_compared() {
        let a = raw(&[other(LC_OTHER, 8), other(LC_OTHER, 16)], &[]);
        let mut b = a.clone();
        b[HEADER_LEN + 8 + 12] = 1;
        assert!(same_build(&a, &b, &[]).is_err());
    }

    #[test]
    fn only_linkedit_s_and_the_signature_s_sizes_may_differ() {
        let a = image(&[1; 32], &[0xAA; 16]);
        for (at, what) in [
            (HEADER_LEN + 32, "__TEXT vmsize"),
            (HEADER_LEN + 48, "__TEXT filesize"),
            (LINKEDIT_CMD + 24, "__LINKEDIT vmaddr"),
            (LINKEDIT_CMD + 40, "__LINKEDIT fileoff"),
            (LINKEDIT_CMD + 56, "__LINKEDIT maxprot"),
            (SIGNATURE_CMD + 8, "signature dataoff"),
        ] {
            let mut b = a.clone();
            b[at] ^= 1;
            assert!(same_build(&a, &b, &[]).is_err(), "{what}");
        }
        for (at, what) in [
            (LINKEDIT_CMD + 32, "__LINKEDIT vmsize"),
            (LINKEDIT_CMD + 48, "__LINKEDIT filesize"),
            (SIGNATURE_CMD + 12, "signature datasize"),
        ] {
            let mut b = a.clone();
            b[at] ^= 1;
            assert_eq!(same_build(&a, &b, &[]), Ok(()), "{what}");
        }
    }

    #[test]
    fn a_site_masks_exactly_its_own_bytes() {
        let a = image(&[1; 32], &[]);
        let site = TEXT_OFFSET + 4..TEXT_OFFSET + 6;
        for (at, same) in [
            (TEXT_OFFSET + 3, false),
            (TEXT_OFFSET + 4, true),
            (TEXT_OFFSET + 5, true),
            (TEXT_OFFSET + 6, false),
        ] {
            let mut b = a.clone();
            b[at] ^= 1;
            assert_eq!(
                same_build(&a, &b, std::slice::from_ref(&site)).is_ok(),
                same,
                "{at:#x}"
            );
        }
    }

    #[test]
    fn parses_the_text_section() {
        let data = image(&[0x90; 64], &[0xAA; 32]);
        let img = Image::parse(&data).unwrap();
        let text = img.section("__TEXT", "__text").unwrap();
        assert_eq!(text.file_range(), TEXT_OFFSET..TEXT_OFFSET + 64);
    }

    #[test]
    fn an_image_of_sections_lays_them_one_after_another() {
        let data = testing::image_of(&[
            ("__TEXT", "__text", &[0x90; 20]),
            ("__TEXT", "__cstring", &[0x41; 8]),
            ("__DATA", "__const", &[0xAA; 4]),
        ]);
        let img = Image::parse(&data).unwrap();
        let range = |segment, section| img.section(segment, section).unwrap().file_range();
        assert_eq!(range("__TEXT", "__text"), 0x400..0x414);
        assert_eq!(range("__TEXT", "__cstring"), 0x420..0x428);
        assert_eq!(range("__DATA", "__const"), 0x430..0x434);
        assert_eq!(&data[0x420..0x428], &[0x41; 8]);
        // ncmds, at 16 in mach_header_64: each segment, __LINKEDIT and the
        // code signature command.
        assert_eq!(read_u32(&data, 16), Some(4));
        let one = testing::image_of(&[("__TEXT", "__text", &[0x90; 4])]);
        assert_eq!(read_u32(&one, 16), Some(3));
    }

    #[test]
    fn refuses_what_is_not_a_thin_mach_o() {
        assert!(Image::parse(b"not a mach-o file").is_err());
        assert!(Image::parse(&[0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 2]).is_err());
    }

    #[test]
    fn refuses_truncated_load_commands() {
        let data = image(&[0; 8], &[]);
        assert!(Image::parse(&data[..100]).is_err());
    }

    #[test]
    fn resigned_copy_is_the_same_build() {
        let a = image(&[1; 32], &[0xAA; 16]);
        let b = image(&[1; 32], &[0xBB; 24]); // longer signature
        assert_eq!(same_build(&a, &b, &[]), Ok(()));
    }

    #[test]
    fn change_inside_a_site_is_allowed() {
        let a = image(&[1; 32], &[]);
        let mut b = a.clone();
        b[TEXT_OFFSET + 4] = 9;
        let site = TEXT_OFFSET + 4..TEXT_OFFSET + 6;
        assert_eq!(same_build(&a, &b, &[site]), Ok(()));
    }

    #[test]
    fn change_outside_the_sites_is_another_build() {
        let a = image(&[1; 32], &[]);
        let mut b = a.clone();
        b[TEXT_OFFSET + 10] = 9;
        let site = TEXT_OFFSET + 4..TEXT_OFFSET + 6;
        assert!(same_build(&a, &b, &[site]).is_err());
    }

    #[test]
    fn change_in_a_load_command_outside_signing_fields_is_another_build() {
        let a = image(&[1; 32], &[]);
        let mut b = a.clone();
        b[HEADER_LEN + 24] ^= 1; // __TEXT vmaddr
        assert!(same_build(&a, &b, &[]).is_err());
    }

    #[test]
    fn codesign_signs_an_image_without_its_made_up_signature() {
        use crate::patch::{Codesign, Signer};
        let dir = crate::testing::tempdir();
        let made_up = dir.path().join("made-up");
        let data = image(&[0x90; 64], b"VENDOR LINKEDIT");
        std::fs::write(&made_up, &data).unwrap();
        assert!(
            Codesign.sign(&made_up, None).is_err(),
            "codesign refuses it"
        );
        let unsigned = dir.path().join("unsigned");
        let stripped = super::testing::unsigned(&data);
        std::fs::write(&unsigned, &stripped).unwrap();
        Codesign.sign(&unsigned, None).unwrap();
        Codesign.verify(&unsigned).unwrap();
        let signed = std::fs::read(&unsigned).unwrap();
        let text = Image::parse(&signed)
            .unwrap()
            .section("__TEXT", "__text")
            .unwrap()
            .file_range();
        assert_eq!(signed[text.clone()], data[text], "the code is untouched");
    }

    #[test]
    fn an_unsigned_image_loses_only_its_signature_and_the_bytes_it_covered() {
        let data = image(&[0x90; 64], b"SIGNATURE");
        let stripped = super::testing::unsigned(&data);
        assert_eq!(stripped.len(), data.len() - b"SIGNATURE".len());
        // One command fewer, 16 bytes fewer of them.
        assert_eq!(read_u32(&stripped, 16), read_u32(&data, 16).map(|n| n - 1));
        assert_eq!(read_u32(&stripped, 20), read_u32(&data, 20).map(|n| n - 16));
        // __TEXT and its section stay as they were; __LINKEDIT is empty.
        let text = HEADER_LEN..HEADER_LEN + SEGMENT_COMMAND_LEN + SECTION_LEN;
        assert_eq!(stripped[text.clone()], data[text.clone()]);
        let linkedit = text.end;
        for field in [32, 48] {
            assert_eq!(read_u64(&stripped, linkedit + field), Some(0));
        }
        assert_eq!(
            Image::parse(&stripped).unwrap().sections,
            Image::parse(&data).unwrap().sections
        );
        assert_eq!(
            super::testing::unsigned(&stripped),
            stripped,
            "nothing left to take"
        );
    }
}

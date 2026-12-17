//! Just enough of the Mach-O format to find sections in a file, to find
//! the thin binaries a universal file holds, and to tell whether two files
//! are the same build.

use std::ops::Range;

/// Thin 64-bit Mach-O, little-endian: the only layout the patch sites hold for.
pub(crate) const MH_MAGIC_64: u32 = 0xFEED_FACF;
/// Universal ("fat") files, read big-endian, in either byte order.
const FAT_MAGICS: [u32; 2] = [0xCAFE_BABE, 0xBEBA_FECA];
/// A universal file as `lipo` writes it: a big-endian header, then one
/// 20-byte `fat_arch` per slice (cputype, cpusubtype, offset, size, align).
pub(crate) const FAT_MAGIC: u32 = 0xCAFE_BABE;
/// The universal layout with 64-bit offsets, for slices past 4 GiB, which
/// no binary the engine patches comes near.
const FAT_MAGIC_64: u32 = 0xCAFE_BABF;
const FAT_HEADER_LEN: usize = 8;
const FAT_ARCH_LEN: usize = 20;
/// Where a `fat_arch` keeps its offset and size. What comes before them,
/// the processor, must match between two files of one build; where a slice
/// is, how long and how aligned are not, as codesign grows a slice, moves
/// the ones after it and may align them anew.
const FAT_ARCH_OFFSET: usize = 8;
const FAT_ARCH_SIZE: usize = 12;
/// Most slices a universal file is read with: one per processor the engine
/// reads, as `lipo` refuses two of one processor. More is a hostile file.
const MAX_SLICES: usize = CPU_TYPES.len();
pub(crate) const CPU_TYPE_X86_64: u32 = 0x0100_0007;
/// Wine's arm64 Unix side, such as CrossOver 27's `aarch64-unix/ntdll.so`.
pub(crate) const CPU_TYPE_ARM64: u32 = 0x0100_000C;
/// The processors whose thin binaries the engine reads.
const CPU_TYPES: [u32; 2] = [CPU_TYPE_X86_64, CPU_TYPE_ARM64];
pub(crate) const HEADER_LEN: usize = 32;
/// Where a mach_header_64 holds `ncmds`, the number of load commands.
const NCMDS: usize = 16;
/// Where a mach_header_64 holds `sizeofcmds`, the load commands' length.
const SIZEOFCMDS: usize = 20;
/// The smallest load command: its `cmd` and `cmdsize` fields alone.
const MIN_COMMAND_LEN: usize = 8;
const LC_SEGMENT_64: u32 = 0x19;
pub(crate) const LC_CODE_SIGNATURE: u32 = 0x1D;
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
/// 27.0.0.41303's winemac.so and win32u.so and on D3DMetal 4.0b3). A
/// signature command that comes last, as codesign writes it, is left out
/// whole ([`without_signature_command`]); its datasize here is for one that
/// does not.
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
    /// Its type, the low byte of its flags.
    kind: u32,
    /// For pointers to other libraries: which entry of the indirect symbol
    /// table is the first's (`reserved1`).
    first_symbol: u32,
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
                    let kind = read_u32(data, s + 64).ok_or(TRUNCATED)? & SECTION_TYPE_MASK;
                    let section = Section {
                        name: name16(data, s).ok_or(TRUNCATED)?,
                        segment: name16(data, s + 16).ok_or(TRUNCATED)?,
                        addr: read_u64(data, s + 32).ok_or(TRUNCATED)?,
                        size: read_u64(data, s + 40).ok_or(TRUNCATED)?,
                        offset: read_u32(data, s + 48).ok_or(TRUNCATED)?,
                        zerofill: ZEROFILL_TYPES.contains(&kind),
                        kind,
                        first_symbol: read_u32(data, s + 68).ok_or(TRUNCATED)?,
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

/// The load command that says where the symbol table is.
const LC_SYMTAB: u32 = 0x2;
/// Bytes of one 64-bit symbol table entry, an `nlist_64`.
const NLIST_LEN: usize = 16;
/// `n_type` bits that mark a debugging entry rather than a symbol.
const N_STAB: u8 = 0xe0;
/// `n_type` bits that say what kind of symbol it is.
const N_TYPE: u8 = 0x0e;
/// The kind of a symbol defined in a section of the file.
const N_SECT: u8 = 0x0e;

/// The load command that says, among others, where the indirect symbol table
/// is: which symbol each pointer to another library is for.
const LC_DYSYMTAB: u32 = 0xB;
/// Where that command gives the table's offset and its count of entries.
const INDIRECT_OFFSET: usize = 56;
const INDIRECT_COUNT: usize = 60;
/// The type of a section of such pointers (S_NON_LAZY_SYMBOL_POINTERS).
const SYMBOL_POINTERS: u32 = 0x6;
/// Bytes of one such pointer.
const POINTER_LEN: u64 = 8;

const SYMBOLS_TRUNCATED: &str = "the symbol table is truncated";

/// Where the first load command `wanted` of `data` is.
fn load_command(data: &[u8], wanted: u32) -> Result<Option<usize>, String> {
    let ncmds = read_u32(data, NCMDS).ok_or(TRUNCATED)?;
    let mut at = HEADER_LEN;
    for _ in 0..ncmds {
        let size = read_u32(data, at + 4).ok_or(TRUNCATED)? as usize;
        if size < MIN_COMMAND_LEN {
            return Err(TRUNCATED.into());
        }
        if read_u32(data, at) == Some(wanted) {
            return Ok(Some(at));
        }
        at += size;
    }
    Ok(None)
}

/// Where the symbol table of `data` is, its count of entries, and where
/// their names are; `None` when there is none.
fn symbol_table(data: &[u8]) -> Result<Option<(usize, usize, usize)>, String> {
    let Some(at) = load_command(data, LC_SYMTAB)? else {
        return Ok(None);
    };
    let field = |i: usize| read_u32(data, at + 8 + 4 * i).ok_or(TRUNCATED);
    Ok(Some((
        field(0)? as usize,
        field(1)? as usize,
        field(2)? as usize,
    )))
}

/// How many of the pointers thin `data` calls other libraries through are
/// for `name`, as the symbol table spells it.
pub(crate) fn pointers_to(data: &[u8], name: &str) -> Result<usize, String> {
    let (Some(symbols), Some(dysymtab)) = (symbol_table(data)?, load_command(data, LC_DYSYMTAB)?)
    else {
        return Ok(0);
    };
    let (symoff, nsyms, stroff) = symbols;
    let table = read_u32(data, dysymtab + INDIRECT_OFFSET).ok_or(TRUNCATED)? as usize;
    let entries = u64::from(read_u32(data, dysymtab + INDIRECT_COUNT).ok_or(TRUNCATED)?);
    let wanted = [name.as_bytes(), &[0]].concat();
    let mut found = 0;
    for section in Image::parse(data)?.sections {
        if section.kind != SYMBOL_POINTERS {
            continue;
        }
        let first = u64::from(section.first_symbol);
        let end = first + section.size / POINTER_LEN;
        if end > entries {
            return Err(SYMBOLS_TRUNCATED.into());
        }
        for entry in first..end {
            let symbol =
                read_u32(data, table + entry as usize * 4).ok_or(SYMBOLS_TRUNCATED)? as usize;
            // A pointer within the file has a mark here, past any symbol.
            if symbol >= nsyms {
                continue;
            }
            let strx = read_u32(data, symoff + symbol * NLIST_LEN).ok_or(SYMBOLS_TRUNCATED)?;
            let start = stroff + strx as usize;
            found += usize::from(data.get(start..start + wanted.len()) == Some(&wanted[..]));
        }
    }
    Ok(found)
}

/// The address of `name`, as the symbol table spells it, defined in a
/// section of thin `data`; `None` when the file defines no such symbol.
pub(crate) fn symbol_address(data: &[u8], name: &str) -> Result<Option<u64>, String> {
    let truncated = || SYMBOLS_TRUNCATED.to_owned();
    let Some((symoff, nsyms, stroff)) = symbol_table(data)? else {
        return Ok(None);
    };
    let wanted = [name.as_bytes(), &[0]].concat();
    for i in 0..nsyms {
        let entry = symoff + i * NLIST_LEN;
        let strx = read_u32(data, entry).ok_or_else(truncated)? as usize;
        let kind = *data.get(entry + 4).ok_or_else(truncated)?;
        if kind & N_STAB != 0 || kind & N_TYPE != N_SECT {
            continue;
        }
        let start = stroff + strx;
        if data.get(start..start + wanted.len()) == Some(wanted.as_slice()) {
            return read_u64(data, entry + 8).ok_or_else(truncated).map(Some);
        }
    }
    Ok(None)
}

/// One thin binary of a file: the processor it is built for and where its
/// bytes are in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Slice {
    pub cpu: u32,
    pub range: Range<usize>,
}

/// The name of the processor `cpu`, as `lipo` writes it.
pub(crate) fn cpu_name(cpu: u32) -> &'static str {
    match cpu {
        CPU_TYPE_X86_64 => "x86_64",
        CPU_TYPE_ARM64 => "arm64",
        _ => "unknown",
    }
}

/// Every thin binary in `data`: the file itself when it is thin, else each
/// slice of the universal file, in the order its header lists them. Each
/// must be a thin binary [`Image::parse`] reads, lie inside the file apart
/// from the others, and be for a processor no other slice is for.
pub(crate) fn slices(data: &[u8]) -> Result<Vec<Slice>, String> {
    let magic = data
        .get(..4)
        .and_then(|bytes| bytes.try_into().ok())
        .map(u32::from_be_bytes)
        .ok_or("the file is too short to be a Mach-O binary")?;
    if magic == FAT_MAGIC_64 {
        return Err("the file is a universal binary with 64-bit offsets, which is not read".into());
    }
    if magic != FAT_MAGIC {
        Image::parse(data)?;
        let cpu = read_u32(data, 4).ok_or(TRUNCATED)?;
        return Ok(vec![Slice {
            cpu,
            range: 0..data.len(),
        }]);
    }
    let count = read_be(data, 4).ok_or(FAT_TRUNCATED)? as usize;
    if count == 0 || count > MAX_SLICES {
        return Err(format!(
            "the universal file lists {count} slices, where the engine reads 1 to {MAX_SLICES}"
        ));
    }
    let header_end = FAT_HEADER_LEN + count * FAT_ARCH_LEN;
    let mut found: Vec<Slice> = Vec::with_capacity(count);
    for i in 0..count {
        let at = FAT_HEADER_LEN + i * FAT_ARCH_LEN;
        let cpu = read_be(data, at).ok_or(FAT_TRUNCATED)?;
        let offset = read_be(data, at + FAT_ARCH_OFFSET).ok_or(FAT_TRUNCATED)? as usize;
        let size = read_be(data, at + FAT_ARCH_SIZE).ok_or(FAT_TRUNCATED)? as usize;
        let range = offset..offset.checked_add(size).ok_or(FAT_TRUNCATED)?;
        let name = cpu_name(cpu);
        if range.start < header_end || range.end > data.len() {
            return Err(format!(
                "the universal file's {name} slice lies outside the file"
            ));
        }
        if found.iter().any(|s| s.cpu == cpu) {
            return Err(format!("the universal file holds two {name} slices"));
        }
        if found
            .iter()
            .any(|s| s.range.start < range.end && range.start < s.range.end)
        {
            return Err(format!(
                "the universal file's {name} slice overlaps another"
            ));
        }
        Image::parse(&data[range.clone()])
            .map_err(|why| format!("the universal file's {name} slice: {why}"))?;
        if read_u32(&data[range.clone()], 4) != Some(cpu) {
            return Err(format!(
                "the universal file's {name} slice is built for another processor"
            ));
        }
        found.push(Slice { cpu, range });
    }
    Ok(found)
}

const FAT_TRUNCATED: &str = "the universal file's header is truncated";

/// Whether `data` starts as a universal file [`slices`] reads.
pub(crate) fn is_universal(data: &[u8]) -> bool {
    read_be(data, 0) == Some(FAT_MAGIC)
}

fn read_be(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// Whether `a` and `b` are the same build, as [`same_build_masked`] with
/// the same sites masked in both: the tests' shorthand.
#[cfg(test)]
pub(crate) fn same_build(a: &[u8], b: &[u8], masked: &[Range<usize>]) -> Result<(), String> {
    same_build_masked(a, b, masked, masked)
}

/// Whether `a` and `b` are the same build, one possibly patched and
/// re-signed, with `in_a` and `in_b` the patch sites of each as file
/// offsets. Both must hold the same slices, for the same processors in the
/// same order; a universal file's header must match but for where each
/// slice is, how long and how aligned, which signing changes. Each pair of slices is
/// compared as [`same_thin_build`] compares thin files, with the sites of
/// both masked. Returns why not.
pub(crate) fn same_build_masked(
    a: &[u8],
    b: &[u8],
    in_a: &[Range<usize>],
    in_b: &[Range<usize>],
) -> Result<(), String> {
    let (of_a, of_b) = (slices(a)?, slices(b)?);
    let cpus = |slices: &[Slice]| slices.iter().map(|s| s.cpu).collect::<Vec<_>>();
    if cpus(&of_a) != cpus(&of_b) {
        return Err("the files hold binaries for different processors".into());
    }
    let universal = is_universal(a);
    if universal != is_universal(b) {
        return Err("one file is universal and the other thin".into());
    }
    if universal {
        for i in 0..of_a.len() {
            let at = FAT_HEADER_LEN + i * FAT_ARCH_LEN;
            let processor = at..at + FAT_ARCH_OFFSET;
            if a.get(processor.clone()) != b.get(processor) {
                return Err("the universal headers differ".into());
            }
        }
    }
    for (x, y) in of_a.iter().zip(&of_b) {
        let mut masked = within(in_a, &x.range);
        masked.extend(within(in_b, &y.range));
        same_thin_build(&a[x.range.clone()], &b[y.range.clone()], &masked).map_err(|why| {
            if universal {
                format!("its {} slice: {why}", cpu_name(x.cpu))
            } else {
                why
            }
        })?;
    }
    Ok(())
}

/// The ranges of `ranges` that lie in `slice`, as offsets into it.
fn within(ranges: &[Range<usize>], slice: &Range<usize>) -> Vec<Range<usize>> {
    ranges
        .iter()
        .filter(|r| r.start >= slice.start && r.end <= slice.end)
        .map(|r| r.start - slice.start..r.end - slice.start)
        .collect()
}

/// Whether thin binaries `a` and `b` are the same build, one possibly
/// patched, re-signed or with its signature removed. Both are compared
/// [`without_signature_command`]; then the header must be identical; load
/// commands identical except [`SIGNING_FIELDS`]; every section outside
/// __LINKEDIT byte-identical except inside `masked` (the patch sites, as
/// file offsets, which are the same in both once the load commands agree).
/// Returns why not.
fn same_thin_build(a: &[u8], b: &[u8], masked: &[Range<usize>]) -> Result<(), String> {
    let (a, b) = (&without_signature_command(a), &without_signature_command(b));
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

/// `data`, a thin image, as it was before codesign first signed it:
/// without a last LC_CODE_SIGNATURE command, which signing adds to a file
/// that has none and `codesign --remove-signature` takes off. The command's
/// room is zeroed, as the linker leaves it, and the header counts one
/// command fewer. Anything else, including a signature command that runs
/// past the end of the file, is returned as it is.
pub(crate) fn without_signature_command(data: &[u8]) -> Vec<u8> {
    let mut out = data.to_vec();
    let Some((at, LC_CODE_SIGNATURE, size)) = last_command(data) else {
        return out;
    };
    // last_command read past the header and stepped past this command, so
    // the counts are there and `at + size` does not overflow.
    let (Some(ncmds), Some(sizeofcmds)) = (read_u32(data, NCMDS), read_u32(data, SIZEOFCMDS))
    else {
        return out;
    };
    if at + size > data.len() {
        return out;
    }
    out[at..at + size].fill(0);
    out[NCMDS..NCMDS + 4].copy_from_slice(&(ncmds - 1).to_le_bytes());
    let sizeofcmds = sizeofcmds.saturating_sub(size as u32);
    out[SIZEOFCMDS..SIZEOFCMDS + 4].copy_from_slice(&sizeofcmds.to_le_bytes());
    out
}

/// The last load command of `data`: where it starts, its type and size.
/// None when the header or a command cannot be read, or a command is
/// shorter than [`MIN_COMMAND_LEN`].
fn last_command(data: &[u8]) -> Option<(usize, u32, usize)> {
    let ncmds = read_u32(data, NCMDS)?;
    let mut at = HEADER_LEN;
    let mut last = None;
    for _ in 0..ncmds {
        let cmd = read_u32(data, at)?;
        let size = read_u32(data, at.checked_add(4)?)? as usize;
        if size < MIN_COMMAND_LEN {
            return None;
        }
        last = Some((at, cmd, size));
        at = at.checked_add(size)?;
    }
    last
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

    /// `data`, an image built here, with a symbol table defining each of
    /// `symbols` at its address: the table's command after the last load
    /// command, its entries and names after the end of the file.
    pub(crate) fn with_symbols(data: &[u8], symbols: &[(&str, u64)]) -> Vec<u8> {
        let entries: Vec<(&str, u8, u64)> = symbols
            .iter()
            .map(|&(name, addr)| (name, N_SECT, addr))
            .collect();
        with_symbol_entries(data, &entries)
    }

    /// [`with_symbols`] with each entry's `n_type` given.
    pub(crate) fn with_symbol_entries(data: &[u8], symbols: &[(&str, u8, u64)]) -> Vec<u8> {
        let ncmds = read_u32(data, 16).unwrap();
        let sizeofcmds = read_u32(data, 20).unwrap();
        let symoff = data.len();
        let stroff = symoff + symbols.len() * NLIST_LEN;
        let mut table = Vec::new();
        // The string table starts with a byte no symbol names.
        let mut strings = vec![b' '];
        for (name, kind, addr) in symbols {
            table.extend(u32s(&[strings.len() as u32]));
            table.extend([*kind, 1, 0, 0]);
            table.extend(u64s(&[*addr]));
            strings.extend(name.as_bytes());
            strings.push(0);
        }
        let mut out = data.to_vec();
        let end = HEADER_LEN + sizeofcmds as usize;
        let command = u32s(&[
            LC_SYMTAB,
            24,
            symoff as u32,
            symbols.len() as u32,
            stroff as u32,
            strings.len() as u32,
        ]);
        out[end..end + command.len()].copy_from_slice(&command);
        out[16..20].copy_from_slice(&(ncmds + 1).to_le_bytes());
        out[20..24].copy_from_slice(&(sizeofcmds + 24).to_le_bytes());
        out.extend(table);
        out.extend(strings);
        out
    }

    /// The place of the pointers to other libraries' functions.
    pub(crate) const POINTERS: (&str, &str) = ("__DATA", "__got");

    /// The bytes of [`POINTERS`] for `count` of them.
    pub(crate) fn empty_pointers(count: usize) -> Vec<u8> {
        vec![0; count * POINTER_LEN as usize]
    }

    /// `image`, built by [`image_of`] with a section at [`POINTERS`] for as
    /// many, calling each of `pointers` in another library, in order: the
    /// symbol table, the list of whose symbol each pointer is and the names
    /// fill __LINKEDIT, as a linker lays them out.
    pub(crate) fn with_pointers(image: &[u8], pointers: &[&str]) -> Vec<u8> {
        /// The command of the rest of the symbol tables is this long, and
        /// says at this offset how many symbols are other libraries'.
        const DYSYMTAB_LEN: usize = 80;
        const UNDEFINED_COUNT: usize = 28;
        let count = pointers.len() as u32;
        // The names start with a byte no symbol uses.
        let mut names = vec![b' '];
        let mut out = image.to_vec();
        let symbols = out.len() as u32;
        for name in pointers {
            // Undefined here, so another library's.
            out.extend(u32s(&[names.len() as u32, 1]));
            out.extend(u64s(&[0]));
            names.extend(name.as_bytes());
            names.push(0);
        }
        let indirect = out.len() as u32;
        out.extend(u32s(&(0..count).collect::<Vec<_>>()));
        let strings = out.len() as u32;
        names.resize(names.len().next_multiple_of(POINTER_LEN as usize), 0);
        out.extend(&names);
        let len = (out.len() - image.len()) as u64;

        let mut dysymtab = vec![0; DYSYMTAB_LEN];
        dysymtab[..8].copy_from_slice(&u32s(&[LC_DYSYMTAB, DYSYMTAB_LEN as u32]));
        dysymtab[UNDEFINED_COUNT..UNDEFINED_COUNT + 4].copy_from_slice(&u32s(&[count]));
        dysymtab[INDIRECT_OFFSET..INDIRECT_OFFSET + 8].copy_from_slice(&u32s(&[indirect, count]));
        let commands = [
            u32s(&[LC_SYMTAB, 24, symbols, count, strings, names.len() as u32]),
            dysymtab,
            u32s(&[LC_CODE_SIGNATURE, 16, out.len() as u32, 0]),
        ]
        .concat();
        let (ncmds, sizeofcmds) = (read_u32(image, 16).unwrap(), read_u32(image, 20).unwrap());
        // The signature's command comes last, after __LINKEDIT's.
        let signature = HEADER_LEN + sizeofcmds as usize - 16;
        assert_eq!(read_u32(image, signature), Some(LC_CODE_SIGNATURE));
        assert!(
            signature + commands.len() <= SECTIONS_OFFSET,
            "too many sections"
        );
        out[signature..signature + commands.len()].copy_from_slice(&commands);
        out[16..20].copy_from_slice(&(ncmds + 2).to_le_bytes());
        let sizeofcmds = sizeofcmds + (commands.len() - 16) as u32;
        out[20..24].copy_from_slice(&sizeofcmds.to_le_bytes());
        // Its vmsize and filesize.
        for field in [32, 48] {
            let at = signature - SEGMENT_COMMAND_LEN + field;
            out[at..at + 8].copy_from_slice(&len.to_le_bytes());
        }
        let section = name(POINTERS.1.as_bytes());
        let section = image
            .windows(section.len())
            .position(|bytes| bytes == section)
            .expect("the image has a section for the pointers");
        out[section + 64..section + 68].copy_from_slice(&SYMBOL_POINTERS.to_le_bytes());
        out
    }

    /// A binary for `cpu` that holds `strings`, each with a zero before and
    /// after it, and calls other libraries through a pointer for each of
    /// `pointers`, in order.
    pub(crate) fn calling(cpu: u32, strings: &[&str], pointers: &[&str]) -> Vec<u8> {
        let text = strings.iter().fold(vec![0], |mut text, string| {
            text.extend(string.as_bytes());
            text.push(0);
            text
        });
        let image = image_of(&[
            ("__TEXT", "__cstring", &text),
            (POINTERS.0, POINTERS.1, &empty_pointers(pointers.len())),
        ]);
        for_cpu(with_pointers(&image, pointers), cpu)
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
    ///
    /// Each slice of a universal file loses its own.
    pub(crate) fn unsigned(data: &[u8]) -> Vec<u8> {
        if data.starts_with(&FAT_MAGIC.to_be_bytes()) {
            let slices = super::slices(data).unwrap();
            let thin: Vec<_> = slices
                .iter()
                .map(|s| unsigned(&data[s.range.clone()]))
                .collect();
            return universal(&thin);
        }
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

    /// Where [`universal`] aligns each slice, as `lipo` aligns them to a
    /// page; small, to keep made-up files small.
    pub(crate) const SLICE_ALIGN: usize = 0x1000;
    /// `log2` of [`SLICE_ALIGN`], as a `fat_arch` writes alignment.
    const SLICE_ALIGN_LOG2: u32 = SLICE_ALIGN.trailing_zeros();

    /// A universal file of `thin`, each a thin image built here, in that
    /// order, each at the next multiple of [`SLICE_ALIGN`].
    pub(crate) fn universal(thin: &[Vec<u8>]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(FAT_MAGIC.to_be_bytes());
        out.extend((thin.len() as u32).to_be_bytes());
        // The fat header and the few entries made here fit in the first
        // page, so the first slice starts at the second.
        let mut at = SLICE_ALIGN;
        let mut placed = Vec::new();
        for slice in thin {
            let cpu = read_u32(slice, 4).unwrap();
            let subtype = read_u32(slice, 8).unwrap();
            for field in [
                cpu,
                subtype,
                at as u32,
                slice.len() as u32,
                SLICE_ALIGN_LOG2,
            ] {
                out.extend(field.to_be_bytes());
            }
            placed.push(at);
            at = (at + slice.len()).next_multiple_of(SLICE_ALIGN);
        }
        for (slice, at) in thin.iter().zip(placed) {
            out.resize(at, 0);
            out.extend(slice);
        }
        out
    }

    /// Where the slice for `cpu` is in `data`, a universal file built here.
    pub(crate) fn slice_of(data: &[u8], cpu: u32) -> Range<usize> {
        super::slices(data)
            .unwrap()
            .into_iter()
            .find(|s| s.cpu == cpu)
            .unwrap()
            .range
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
    fn a_symbol_is_found_by_name_among_others_defined_in_a_section() {
        let data = super::testing::with_symbol_entries(
            &image(b"code", &[]),
            &[
                ("_Other", N_SECT, 0x10),
                // Undefined here, a debugging entry, and an undefined
                // external, all of the name, come before the definition.
                ("_Wanted", 0x00, 0x20),
                ("_Wanted", 0xee, 0x30),
                ("_Wanted", 0x01, 0x40),
                ("_Wanted", N_SECT | 0x01, 0x50),
                ("_WantedToo", N_SECT, 0x60),
            ],
        );
        assert_eq!(symbol_address(&data, "_Wanted"), Ok(Some(0x50)));
        assert_eq!(symbol_address(&data, "_WantedToo"), Ok(Some(0x60)));
        assert_eq!(symbol_address(&data, "_Want"), Ok(None));
        assert_eq!(symbol_address(&image(b"code", &[]), "_Wanted"), Ok(None));
    }

    #[test]
    fn pointers_to_other_libraries_are_counted_by_the_symbol_they_are_for() {
        let calling = |pointers| super::testing::calling(CPU_TYPE_X86_64, &["_getenv"], pointers);
        let count = |pointers| pointers_to(&calling(pointers), "_getenv");
        assert_eq!(count(&["_free", "_getenv", "_getenv_np"]), Ok(1));
        assert_eq!(count(&["_getenv", "_free", "_getenv"]), Ok(2));
        assert_eq!(count(&["_free"]), Ok(0));
        assert_eq!(count(&[]), Ok(0));
        // No table of symbols, then none of pointers.
        assert_eq!(pointers_to(&image(b"code", &[]), "_getenv"), Ok(0));
        let symbols = super::testing::with_symbols(&image(b"code", &[]), &[("_getenv", 1)]);
        assert_eq!(pointers_to(&symbols, "_getenv"), Ok(0));
    }

    #[test]
    fn a_made_up_binary_with_pointers_counts_its_load_commands() {
        let data = super::testing::calling(CPU_TYPE_X86_64, &[], &["_getenv"]);
        let (count, size) = (read_u32(&data, 16).unwrap(), read_u32(&data, 20).unwrap());
        let mut end = HEADER_LEN;
        for _ in 0..count {
            end += read_u32(&data, end + 4).unwrap() as usize;
        }
        assert_eq!(end, HEADER_LEN + size as usize);
    }

    /// Where the list of whose symbol each pointer of `data` is starts.
    fn indirect_table(data: &[u8]) -> usize {
        let command = load_command(data, LC_DYSYMTAB).unwrap().unwrap();
        read_u32(data, command + INDIRECT_OFFSET).unwrap() as usize
    }

    #[test]
    fn a_pointer_within_the_file_is_for_no_symbol() {
        let mut data = super::testing::calling(CPU_TYPE_X86_64, &[], &["_getenv", "_getenv"]);
        let second = indirect_table(&data) + 4;
        // INDIRECT_SYMBOL_LOCAL.
        data[second..second + 4].copy_from_slice(&0x8000_0000u32.to_le_bytes());
        assert_eq!(pointers_to(&data, "_getenv"), Ok(1));
    }

    #[test]
    fn pointers_without_a_whole_table_are_refused() {
        let data = super::testing::calling(CPU_TYPE_X86_64, &[], &["_free", "_getenv"]);
        // The second pointer's entry lacks its last byte.
        let cut = &data[..indirect_table(&data) + 7];
        assert_eq!(pointers_to(cut, "_getenv"), Err(SYMBOLS_TRUNCATED.into()));
        // One entry fewer than the section has pointers.
        let mut fewer = data.clone();
        let at = load_command(&data, LC_DYSYMTAB).unwrap().unwrap() + INDIRECT_COUNT;
        fewer[at..at + 4].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(
            pointers_to(&fewer, "_getenv"),
            Err(SYMBOLS_TRUNCATED.into())
        );
    }

    #[test]
    fn a_load_command_too_short_to_be_one_stops_the_symbol_search() {
        for size in [0, 4, 7] {
            let data = raw(&[u32s_le(&[0x99, size])], &[0; 8]);
            assert!(symbol_address(&data, "_Wanted").is_err(), "{size}");
        }
        let data = raw(&[u32s_le(&[0x99, 8])], &[]);
        assert_eq!(symbol_address(&data, "_Wanted"), Ok(None));
    }

    fn u32s_le(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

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
    fn only_linkedit_s_sizes_and_the_signature_command_may_differ() {
        let a = image(&[1; 32], &[0xAA; 16]);
        for (at, what) in [
            (HEADER_LEN + 32, "__TEXT vmsize"),
            (HEADER_LEN + 48, "__TEXT filesize"),
            (LINKEDIT_CMD + 24, "__LINKEDIT vmaddr"),
            (LINKEDIT_CMD + 40, "__LINKEDIT fileoff"),
            (LINKEDIT_CMD + 56, "__LINKEDIT maxprot"),
        ] {
            let mut b = a.clone();
            b[at] ^= 1;
            assert!(same_build(&a, &b, &[]).is_err(), "{what}");
        }
        for (at, what) in [
            (LINKEDIT_CMD + 32, "__LINKEDIT vmsize"),
            (LINKEDIT_CMD + 48, "__LINKEDIT filesize"),
            // The signature's command is the signature's, and left out.
            (SIGNATURE_CMD + 8, "signature dataoff"),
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

    fn arm64_image(text: &[u8]) -> Vec<u8> {
        super::testing::for_cpu(image(text, &[0xAA; 16]), CPU_TYPE_ARM64)
    }

    #[test]
    fn a_thin_file_is_its_own_one_slice() {
        let data = image(&[0x90; 16], &[]);
        assert_eq!(
            slices(&data),
            Ok(vec![Slice {
                cpu: CPU_TYPE_X86_64,
                range: 0..data.len()
            }])
        );
        assert!(slices(b"not a mach-o file").is_err());
    }

    #[test]
    fn a_universal_file_s_slices_are_read_in_the_order_its_header_lists() {
        let (intel, arm) = (image(&[0x90; 16], &[0xAA; 8]), arm64_image(&[0x1F; 16]));
        let data = super::testing::universal(&[intel.clone(), arm.clone()]);
        let found = slices(&data).unwrap();
        assert_eq!(
            found.iter().map(|s| s.cpu).collect::<Vec<_>>(),
            vec![CPU_TYPE_X86_64, CPU_TYPE_ARM64]
        );
        assert_eq!(&data[found[0].range.clone()], &intel[..]);
        assert_eq!(&data[found[1].range.clone()], &arm[..]);
        assert_eq!(
            Image::parse(&data).unwrap_err(),
            "the file is a universal binary, not a thin one"
        );
    }

    /// Sets field `field` of `fat_arch` number `arch` in a universal file.
    fn set_arch_field(data: &mut [u8], arch: usize, field: usize, value: u32) {
        let at = FAT_HEADER_LEN + arch * FAT_ARCH_LEN + field;
        data[at..at + 4].copy_from_slice(&value.to_be_bytes());
    }

    #[test]
    fn a_universal_file_that_does_not_hold_its_slices_is_refused() {
        let (intel, arm) = (image(&[0x90; 16], &[]), arm64_image(&[0x1F; 16]));
        let data = super::testing::universal(&[intel.clone(), arm]);
        let arm_at = super::testing::slice_of(&data, CPU_TYPE_ARM64).start as u32;
        let refused = |change: &dyn Fn(&mut Vec<u8>), why: &str| {
            let mut bad = data.clone();
            change(&mut bad);
            let error = slices(&bad).unwrap_err();
            assert!(error.contains(why), "{error}");
        };
        refused(
            &|d| set_arch_field(d, 1, 0, CPU_TYPE_X86_64),
            "two x86_64 slices",
        );
        refused(
            &|d| d.truncate(arm_at as usize + 8),
            "arm64 slice lies outside",
        );
        refused(
            &|d| set_arch_field(d, 1, FAT_ARCH_OFFSET, 4),
            "arm64 slice lies outside",
        );
        refused(
            &|d| set_arch_field(d, 1, FAT_ARCH_SIZE, arm_at + 0x100),
            "lies outside",
        );
        refused(
            &|d| set_arch_field(d, 0, FAT_ARCH_SIZE, arm_at),
            "x86_64 slice lies outside",
        );
        refused(
            &|d| set_arch_field(d, 1, FAT_ARCH_OFFSET, super::testing::SLICE_ALIGN as u32),
            "arm64 slice overlaps another",
        );
        refused(
            &|d| d[arm_at as usize + 4] = 0x07,
            "arm64 slice is built for another",
        );
        refused(
            &|d| d[arm_at as usize] = 0,
            "arm64 slice: the file is not a 64-bit",
        );
        refused(&|d| d[7] = 0, "lists 0 slices");
        refused(&|d| d[7] = 3, "lists 3 slices");
        refused(&|d| d[3] = 0xBF, "64-bit offsets");
        refused(&|d| d.truncate(20), "header is truncated");
        // One slice alone is a universal file too.
        let one = super::testing::universal(&[intel]);
        assert_eq!(slices(&one).unwrap().len(), 1);
    }

    /// A universal file of `thin` with no gaps: the first slice right after
    /// the header, each other right after the one before.
    fn packed(thin: &[Vec<u8>]) -> Vec<u8> {
        let mut out = [FAT_MAGIC.to_be_bytes(), (thin.len() as u32).to_be_bytes()].concat();
        let mut at = FAT_HEADER_LEN + thin.len() * FAT_ARCH_LEN;
        for slice in thin {
            let cpu = read_u32(slice, 4).unwrap();
            for field in [cpu, 3, at as u32, slice.len() as u32, 0] {
                out.extend(field.to_be_bytes());
            }
            at += slice.len();
        }
        out.extend(thin.concat());
        out
    }

    #[test]
    fn slices_may_start_right_after_the_header_and_touch_each_other() {
        let (intel, arm) = (image(&[0x90; 16], &[]), arm64_image(&[0x1F; 16]));
        let data = packed(&[intel.clone(), arm.clone()]);
        let header_end = FAT_HEADER_LEN + 2 * FAT_ARCH_LEN;
        let found = slices(&data).unwrap();
        assert_eq!(found[0].range, header_end..header_end + intel.len());
        assert_eq!(found[1].range, found[0].range.end..data.len());
        // Listed in another order than they lie in the file.
        let mut swapped = packed(&[arm.clone(), intel.clone()]);
        let entries = FAT_HEADER_LEN..header_end;
        let header = swapped[entries.clone()].to_vec();
        let (first, second) = header.split_at(FAT_ARCH_LEN);
        swapped[entries].copy_from_slice(&[second, first].concat());
        let found = slices(&swapped).unwrap();
        assert_eq!(found[1].range.end, found[0].range.start);
        let mut early = data.clone();
        set_arch_field(&mut early, 0, FAT_ARCH_OFFSET, header_end as u32 - 1);
        let error = slices(&early).unwrap_err();
        assert!(error.contains("x86_64 slice lies outside"), "{error}");
    }

    #[test]
    fn universal_files_are_one_build_slice_by_slice() {
        let (intel, arm) = (image(&[1; 32], &[0xAA; 16]), arm64_image(&[2; 32]));
        let a = super::testing::universal(&[intel.clone(), arm.clone()]);
        // Re-signed: each slice's signature is longer, which moves the
        // second slice.
        let b = super::testing::universal(&[
            image(&[1; 32], &[0xBB; 24]),
            super::testing::for_cpu(image(&[2; 32], &[0xCC; 0x1100]), CPU_TYPE_ARM64),
        ]);
        assert_ne!(
            super::testing::slice_of(&a, CPU_TYPE_ARM64),
            super::testing::slice_of(&b, CPU_TYPE_ARM64)
        );
        assert_eq!(same_build(&a, &b, &[]), Ok(()));
        // A site in the arm64 slice, at its own place in each file.
        let site = TEXT_OFFSET + 4..TEXT_OFFSET + 6;
        let at = |data: &[u8]| {
            let start = super::testing::slice_of(data, CPU_TYPE_ARM64).start;
            start + site.start..start + site.end
        };
        let mut patched = b.clone();
        patched[at(&b).start] = 9;
        let error = same_build(&a, &patched, &[]).unwrap_err();
        assert!(error.starts_with("its arm64 slice: section"), "{error}");
        assert_eq!(
            same_build_masked(&a, &patched, &[at(&a)], &[at(&b)]),
            Ok(())
        );
        // The x86_64 slice's site masks nothing in the arm64 slice.
        let in_intel = TEXT_OFFSET + 4 + super::testing::slice_of(&b, CPU_TYPE_X86_64).start;
        let intel_site = in_intel..in_intel + 2;
        assert!(same_build_masked(&a, &patched, &[], std::slice::from_ref(&intel_site)).is_err());
    }

    #[test]
    fn universal_files_differing_but_for_where_slices_are_are_other_builds() {
        let (intel, arm) = (image(&[1; 32], &[]), arm64_image(&[2; 32]));
        let a = super::testing::universal(&[intel.clone(), arm.clone()]);
        let reversed = super::testing::universal(&[arm.clone(), intel.clone()]);
        assert!(same_build(&a, &reversed, &[]).is_err(), "slice order");
        assert!(same_build(&a, &intel, &[]).is_err(), "universal and thin");
        let one = super::testing::universal(std::slice::from_ref(&intel));
        assert_eq!(
            same_build(&one, &intel, &[]).unwrap_err(),
            "one file is universal and the other thin"
        );
        for arch in [0, 1] {
            let mut other = a.clone();
            set_arch_field(&mut other, arch, 4, 7);
            assert_eq!(
                same_build(&a, &other, &[]).unwrap_err(),
                "the universal headers differ",
                "slice {arch}'s cpusubtype"
            );
        }
        // codesign may align slices anew: no other build for that.
        let mut realigned = a.clone();
        set_arch_field(&mut realigned, 1, FAT_ARCH_LEN - 4, 14);
        assert_eq!(same_build(&a, &realigned, &[]), Ok(()));
    }

    #[test]
    fn processors_are_named_as_lipo_names_them() {
        assert_eq!(cpu_name(CPU_TYPE_X86_64), "x86_64");
        assert_eq!(cpu_name(CPU_TYPE_ARM64), "arm64");
        assert_eq!(cpu_name(CPU_TYPE_I386), "unknown");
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
    fn a_signature_command_is_taken_off_only_when_it_is_last_and_whole() {
        let signed = image(&[1; 32], &[0xAA; 16]);
        let ncmds = read_u32(&signed, NCMDS).unwrap();
        let sizeofcmds = read_u32(&signed, SIZEOFCMDS).unwrap();
        let end = HEADER_LEN + sizeofcmds as usize;
        let taken = without_signature_command(&signed);
        assert_eq!(read_u32(&taken, NCMDS), Some(ncmds - 1));
        assert_eq!(read_u32(&taken, SIZEOFCMDS), Some(sizeofcmds - 16));
        assert!(taken[end - 16..end].iter().all(|&b| b == 0));
        assert_eq!(taken[..NCMDS], signed[..NCMDS]);
        assert_eq!(
            taken[SIZEOFCMDS + 4..end - 16],
            signed[SIZEOFCMDS + 4..end - 16]
        );
        assert_eq!(taken[end..], signed[end..]);
        // A last command of another kind stays.
        let other_last = raw(&[other(0x32, 16)], &[]);
        assert_eq!(without_signature_command(&other_last), other_last);
        // One that ends the file, after a command of the smallest size, is
        // taken off.
        let whole = raw(&[other(0x32, 8), other(LC_CODE_SIGNATURE, 16)], &[]);
        let taken = without_signature_command(&whole);
        assert_eq!(read_u32(&taken, NCMDS), Some(1));
        assert_eq!(read_u32(&taken, SIZEOFCMDS), Some(8));
        // One running past the end of the file stays.
        let cut = whole[..whole.len() - 4].to_vec();
        assert_eq!(without_signature_command(&cut), cut);
        // And one too short to be a load command.
        let short = raw(&[other(LC_CODE_SIGNATURE, 4)], &[]);
        assert_eq!(without_signature_command(&short), short);
    }

    #[test]
    fn a_copy_whose_signature_was_removed_is_the_same_build() {
        let signed = image(&[1; 32], &[0xAA; 16]);
        let removed = super::testing::unsigned(&signed);
        assert_eq!(same_build(&signed, &removed, &[]), Ok(()));
        assert_eq!(same_build(&removed, &signed, &[]), Ok(()));
    }

    #[test]
    fn a_copy_whose_signature_was_removed_still_differs_anywhere_else() {
        let signed = image(&[1; 32], &[0xAA; 16]);
        let mut text = super::testing::unsigned(&signed);
        text[TEXT_OFFSET + 4] = 9;
        assert_eq!(
            same_build(&signed, &text, &[]),
            Err("section __TEXT,__text differs outside the patch sites".into())
        );
        // The header's other fields are compared still: here its flags.
        let mut flags = super::testing::unsigned(&signed);
        flags[SIZEOFCMDS + 4] ^= 1;
        assert_eq!(
            same_build(&signed, &flags, &[]),
            Err("the Mach-O headers differ".into())
        );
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

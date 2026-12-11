//! 64-bit DLLs written byte by byte, laid out as DXMT's `nvapi64.dll` is
//! where it matters: GetArchInfo and GetFullName in `.text` with their
//! `.pdata` entries, the branch format in `.rdata`, and base relocations.
//! The arm64 ones hold GetArchInfo's code and the full name and branch
//! format once per view, as DXMT's ARM64X build does.

use std::ops::Range;

/// `.text`, `.rdata` and a discardable section, as their flags say.
pub(crate) const CODE: u32 = 0x6000_0020;
pub(crate) const READ_ONLY: u32 = 0x4000_0040;
pub(crate) const DISCARDABLE: u32 = 0x4200_0040;
/// `IMAGE_REL_BASED_DIR64` and `IMAGE_REL_BASED_ABSOLUTE`, the padding.
pub(crate) const DIR64: u16 = 10;
pub(crate) const ABSOLUTE: u16 = 0;
/// The sections `Dll::shipped` has, by index.
pub(crate) const TEXT: usize = 0;
pub(crate) const RDATA: usize = 1;

/// GetArchInfo in `.text`: it checks the caller's structure against
/// version 1 and 2, then stores the architecture pair.
pub(crate) const ARCH_INFO: Range<u32> = 16..43;
pub(crate) const ARCH_AT: u32 = 34;
/// GetFullName in `.text`: it stores the name's last 8 bytes as an
/// immediate.
pub(crate) const FULL_NAME: Range<u32> = 64..75;
pub(crate) const NAME_AT: u32 = 66;
/// GetArchInfo in `.text` as DXMT v0.80's release build has it: after both
/// version checks it loads the architecture pair from `.rdata` and stores
/// it in the caller's structure.
pub(crate) const LOADED_ARCH_INFO: Range<u32> = 16..53;
/// That load, `mov rax, [rip+disp32]`: its REX prefix, and its end.
pub(crate) const LOAD_AT: u32 = 32;
pub(crate) const LOAD_END: u32 = 39;
/// The store after it, `mov [rdx+4], rax`.
pub(crate) const STORE_AT: u32 = 46;
/// The pair in `.rdata`, which the release build keeps right after 16
/// bytes another function reads.
pub(crate) const CONSTANT_AT: u32 = 48;
/// That function in `.text`: a `movdqa xmm0, [rip+disp32]` of the 16
/// bytes before the pair, then `ret`.
pub(crate) const MOVDQA: Range<u32> = 80..89;
/// The branch format in `.rdata`.
pub(crate) const BRANCH_AT: u32 = 10;
/// Free room in `.rdata` where a variant puts a second string.
pub(crate) const NAME_COPY_AT: u32 = 32;

const HEADERS: usize = 0x400;
const FILE_ALIGNMENT: usize = 0x200;
const SECTION_ALIGNMENT: u32 = 0x1000;
/// After the DOS header and Wine's builtin mark, as Wine's DLLs are.
const PE_HEADER: usize = 0x80;
const BUILTIN_MARK: &[u8] = b"Wine builtin DLL\0";
const BUILTIN_MARK_AT: usize = 0x40;
const OPTIONAL_LEN: usize = 240;
const AMD64: u16 = 0x8664;
/// `IMAGE_FILE_MACHINE_ARM64`.
pub(crate) const ARM64: u16 = 0xAA64;
/// The section only an ARM64X image has.
const ARM64X_SECTION: &str = ".a64xrm";

/// DXMT's arm64 GetArchInfo, as its ARM64X build has it in both views:
/// the version checks, the architecture pair, its stores, `ret`.
pub(crate) const ARM64_ARCH_INFO: [u32; 15] = [
    0xB940_0028, // ldr w8, [x1]
    0x5140_8109, // sub w9, w8, #0x20, lsl #12
    0x7100_413F, // cmp w9, #0x10
    0x5400_00A0, // b.eq to the pair
    0x5280_0209, // mov w9, #0x10
    0x72A0_0029, // movk w9, #0x1, lsl #16
    0x6B09_011F, // cmp w8, w9
    0x5400_0101, // b.ne past ret
    0xD280_3208, // mov x8, #0x190
    0x2A1F_03E0, // mov w0, wzr
    0x1280_0009, // mov w9, #-1
    0xF2C0_0048, // movk x8, #0x2, lsl #32
    0xB900_0C29, // str w9, [x1, #0xc]
    0xF800_4028, // stur x8, [x1, #0x4]
    0xD65F_03C0, // ret
];
/// The pair's first instruction in it.
pub(crate) const ARM64_PAIR: usize = 8;
/// Each view's GetArchInfo in `.text`, and its `.rdata`: the branch format
/// and the full name at these offsets from the view's start.
pub(crate) const ARM64_VIEW_CODE: [u32; 2] = [0x10, 0x60];
pub(crate) const ARM64_VIEW_DATA: [u32; 2] = [0, 0x40];
pub(crate) const ARM64_BRANCH_AT: u32 = 10;
pub(crate) const ARM64_FULL_NAME_AT: u32 = 24;
/// The card name in the full name, after "NVIDIA GeForce ".
pub(crate) const ARM64_NAME_AT: u32 = ARM64_FULL_NAME_AT + b"NVIDIA GeForce ".len() as u32;
/// Free room after both views, in `.text` and `.rdata`, where a variant
/// puts a third copy.
pub(crate) const ARM64_SPARE_CODE: u32 = 0xB0;
pub(crate) const ARM64_SPARE_DATA: u32 = 0x80;
const ARM64_TEXT_LEN: usize = 0x100;
const ARM64_RDATA_LEN: usize = 0xC0;

/// `words` as the little-endian bytes arm64 code is.
pub(crate) fn arm64_code(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}
/// Exception, security and base relocation directories.
const EXCEPTION: usize = 3;
const SECURITY: usize = 4;
const BASERELOC: usize = 5;

/// Where the image is loaded, as its header says.
pub(crate) const IMAGE_BASE: u64 = 0x1_8000_0000;

/// The RVA of `at` in a section.
pub(crate) fn rva(section: usize, at: u32) -> u32 {
    SECTION_ALIGNMENT * (section as u32 + 1) + at
}

/// The displacement of a RIP-relative operand in an instruction ending at
/// `end` in section `from`, reaching `at` in section `to`.
pub(crate) fn rip(from: usize, end: u32, to: usize, at: u32) -> [u8; 4] {
    (rva(to, at) as i32 - rva(from, end) as i32).to_le_bytes()
}

pub(crate) struct Section {
    name: &'static str,
    pub(crate) data: Vec<u8>,
    pub(crate) flags: u32,
    /// The virtual size, when less than the data.
    pub(crate) loaded: Option<u32>,
}

pub(crate) struct Dll {
    pub(crate) sections: Vec<Section>,
    /// Functions `.pdata` lists: a section and the range in it.
    pub(crate) functions: Vec<(usize, Range<u32>)>,
    /// Base relocations: a section, the offset in it, and the kind.
    pub(crate) relocations: Vec<(usize, u32, u16)>,
    pub(crate) signed: bool,
    pub(crate) machine: u16,
}

impl Dll {
    /// A DLL with DXMT's bytes at the three places.
    pub(crate) fn shipped() -> Dll {
        let mut text = vec![0xcc; 96];
        let arch_info = [
            &[0x81, 0x3a][..],
            &0x0001_0010u32.to_le_bytes(),
            &[0x74, 0x0b, 0x81, 0x3a],
            &0x0002_0010u32.to_le_bytes(),
            &[0x75, 0x0e, 0x48, 0xb8],
            &[0x90, 0x01, 0, 0, 0x02, 0, 0, 0],
            &[0xc3],
        ]
        .concat();
        text[ARCH_INFO.start as usize..ARCH_INFO.end as usize].copy_from_slice(&arch_info);
        let full_name = [&[0x48, 0xb8][..], b"RTX 4090", &[0xc3]].concat();
        text[FULL_NAME.start as usize..FULL_NAME.end as usize].copy_from_slice(&full_name);
        let mut rdata = [&b"place_aux\0"[..], b"r{}_000\0", b"basic_string::\0"].concat();
        rdata.resize(64, 0);
        Dll {
            sections: vec![
                Section {
                    name: ".text",
                    data: text,
                    flags: CODE,
                    loaded: None,
                },
                Section {
                    name: ".rdata",
                    data: rdata,
                    flags: READ_ONLY,
                    loaded: None,
                },
            ],
            functions: vec![(TEXT, ARCH_INFO), (TEXT, FULL_NAME)],
            relocations: vec![(TEXT, 0, DIR64), (RDATA, 24, DIR64), (RDATA, 0, ABSOLUTE)],
            signed: false,
            machine: AMD64,
        }
    }

    /// DXMT's arm64 NVAPI as its ARM64X build ships it: each place once
    /// in each view, and `.pdata` listing no function, since arm64's
    /// entries are not x64's.
    pub(crate) fn arm64x() -> Dll {
        let mut dll = Dll::arm64(&ARM64_VIEW_CODE, &ARM64_VIEW_DATA);
        dll.section(ARM64X_SECTION, &[0; 16], READ_ONLY);
        dll
    }

    /// DXMT's arm64 NVAPI as a plain arm64 build would ship it, with
    /// GetArchInfo at each of `code` in `.text` and the branch format and
    /// full name at each of `data` in `.rdata`.
    pub(crate) fn arm64(code: &[u32], data: &[u32]) -> Dll {
        let mut text = vec![0; ARM64_TEXT_LEN];
        for &at in code {
            let at = at as usize;
            let bytes = arm64_code(&ARM64_ARCH_INFO);
            text[at..at + bytes.len()].copy_from_slice(&bytes);
        }
        let mut rdata = vec![0; ARM64_RDATA_LEN];
        for &view in data {
            for (at, bytes) in [
                (ARM64_BRANCH_AT, &b"r{}_000\0"[..]),
                (ARM64_FULL_NAME_AT, b"NVIDIA GeForce RTX 4090\0"),
            ] {
                let at = (view + at) as usize;
                rdata[at..at + bytes.len()].copy_from_slice(bytes);
            }
        }
        Dll {
            sections: vec![
                Section {
                    name: ".text",
                    data: text,
                    flags: CODE,
                    loaded: None,
                },
                Section {
                    name: ".rdata",
                    data: rdata,
                    flags: READ_ONLY,
                    loaded: None,
                },
            ],
            functions: Vec::new(),
            relocations: vec![(TEXT, 0, DIR64), (RDATA, 0, ABSOLUTE)],
            signed: false,
            machine: ARM64,
        }
    }

    /// DXMT's NVAPI as its builds before GetFullName ship it: no code names
    /// a card or checks the architecture.
    pub(crate) fn names_no_card() -> Dll {
        let mut dll = Dll::shipped();
        for code in [ARCH_INFO, FULL_NAME] {
            dll.put(
                TEXT,
                code.start,
                &vec![0xcc; (code.end - code.start) as usize],
            );
        }
        dll
    }

    /// DXMT's NVAPI as shipped with `name` in `.rdata` too, as DXMT
    /// f0f9000's build has its card name, so Cuvee cannot patch it.
    pub(crate) fn names_card_twice(name: &[u8]) -> Dll {
        let mut dll = Dll::shipped();
        dll.put(RDATA, NAME_COPY_AT, name);
        dll
    }

    /// DXMT's NVAPI as v0.80's release build ships it: GetArchInfo loads
    /// the architecture pair from `.rdata` rather than holding it.
    pub(crate) fn release() -> Dll {
        let mut dll = Dll::shipped();
        let arch_info = [
            &[0x8b, 0x02, 0x3d][..],
            &0x0001_0010u32.to_le_bytes(),
            &[0x74, 0x07, 0x3d],
            &0x0002_0010u32.to_le_bytes(),
            &[0x75, 0x13],
            &[0x48, 0x8b, 0x05],
            &rip(TEXT, LOAD_END, RDATA, CONSTANT_AT),
            &[0xc7, 0x42, 0x0c, 0xff, 0xff, 0xff, 0xff],
            &[0x48, 0x89, 0x42, 0x04],
            &[0x31, 0xc0, 0xc3],
        ]
        .concat();
        assert_eq!(arch_info.len(), LOADED_ARCH_INFO.len());
        dll.put(TEXT, LOADED_ARCH_INFO.start, &arch_info);
        dll.put(RDATA, CONSTANT_AT, &[0x90, 0x01, 0, 0, 0x02, 0, 0, 0]);
        dll.movdqa(CONSTANT_AT - 16);
        dll.functions = vec![(TEXT, LOADED_ARCH_INFO), (TEXT, FULL_NAME), (TEXT, MOVDQA)];
        dll
    }

    /// Makes the `movdqa` function read the 16 bytes at `at` in `.rdata`.
    pub(crate) fn movdqa(&mut self, at: u32) {
        let code = [
            &[0x66, 0x0f, 0x6f, 0x05][..],
            &rip(TEXT, MOVDQA.end - 1, RDATA, at),
            &[0xc3],
        ]
        .concat();
        self.put(TEXT, MOVDQA.start, &code);
    }

    /// Adds a section; returns its index.
    pub(crate) fn section(&mut self, name: &'static str, data: &[u8], flags: u32) -> usize {
        self.sections.push(Section {
            name,
            data: data.to_vec(),
            flags,
            loaded: None,
        });
        self.sections.len() - 1
    }

    /// Writes `bytes` at `at` in a section.
    pub(crate) fn put(&mut self, section: usize, at: u32, bytes: &[u8]) {
        let at = at as usize;
        self.sections[section].data[at..at + bytes.len()].copy_from_slice(bytes);
    }

    /// Where `at` in a section lands in the file.
    pub(crate) fn offset(&self, section: usize, at: u32) -> usize {
        self.layout()[section] + at as usize
    }

    fn layout(&self) -> Vec<usize> {
        let mut at = HEADERS;
        let mut starts = Vec::new();
        for len in self
            .sections
            .iter()
            .map(|section| section.data.len())
            .chain([self.functions.len() * 12, 0x200, 0])
        {
            starts.push(at);
            at += len.div_ceil(FILE_ALIGNMENT).max(1) * FILE_ALIGNMENT;
        }
        starts
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        let rva = |index: usize| rva(index, 0);
        let mut pdata = Vec::new();
        for (section, range) in &self.functions {
            for value in [rva(*section) + range.start, rva(*section) + range.end, 0] {
                pdata.extend(value.to_le_bytes());
            }
        }
        let mut reloc = Vec::new();
        for section in 0..self.sections.len() {
            let mut entries: Vec<u16> = self
                .relocations
                .iter()
                .filter(|(of, _, _)| *of == section)
                .map(|(_, at, kind)| (kind << 12) | *at as u16)
                .collect();
            if entries.is_empty() {
                continue;
            }
            if entries.len() % 2 == 1 {
                entries.push(0);
            }
            reloc.extend(rva(section).to_le_bytes());
            reloc.extend((8 + 2 * entries.len() as u32).to_le_bytes());
            for entry in entries {
                reloc.extend(entry.to_le_bytes());
            }
        }
        let mut all: Vec<(&str, &[u8], u32, Option<u32>)> = self
            .sections
            .iter()
            .map(|s| (s.name, s.data.as_slice(), s.flags, s.loaded))
            .collect();
        let pdata_index = all.len();
        all.push((".pdata", &pdata, READ_ONLY, None));
        all.push((".reloc", &reloc, DISCARDABLE, None));

        let starts = self.layout();
        let mut out = vec![0u8; HEADERS];
        out[..2].copy_from_slice(b"MZ");
        out[0x3c..0x40].copy_from_slice(&(PE_HEADER as u32).to_le_bytes());
        out[BUILTIN_MARK_AT..BUILTIN_MARK_AT + BUILTIN_MARK.len()].copy_from_slice(BUILTIN_MARK);
        let mut header = b"PE\0\0".to_vec();
        header.extend(self.machine.to_le_bytes());
        header.extend((all.len() as u16).to_le_bytes());
        header.extend([0; 12]);
        header.extend((OPTIONAL_LEN as u16).to_le_bytes());
        header.extend(0x2022u16.to_le_bytes());
        let mut optional = vec![0u8; OPTIONAL_LEN];
        let put = |o: &mut [u8], at: usize, v: &[u8]| o[at..at + v.len()].copy_from_slice(v);
        put(&mut optional, 0, &0x20bu16.to_le_bytes());
        put(&mut optional, 24, &IMAGE_BASE.to_le_bytes());
        put(&mut optional, 32, &SECTION_ALIGNMENT.to_le_bytes());
        put(&mut optional, 36, &(FILE_ALIGNMENT as u32).to_le_bytes());
        put(&mut optional, 40, &6u16.to_le_bytes());
        put(&mut optional, 48, &6u16.to_le_bytes());
        put(&mut optional, 56, &rva(all.len()).to_le_bytes());
        put(&mut optional, 60, &(HEADERS as u32).to_le_bytes());
        put(&mut optional, 68, &3u16.to_le_bytes());
        put(&mut optional, 108, &16u32.to_le_bytes());
        let directory = |o: &mut [u8], index: usize, at: u32, len: usize| {
            put(o, 112 + 8 * index, &at.to_le_bytes());
            put(o, 116 + 8 * index, &(len as u32).to_le_bytes());
        };
        if !pdata.is_empty() {
            directory(&mut optional, EXCEPTION, rva(pdata_index), pdata.len());
        }
        if !reloc.is_empty() {
            directory(&mut optional, BASERELOC, rva(pdata_index + 1), reloc.len());
        }
        let end = *starts.last().unwrap_or(&HEADERS);
        if self.signed {
            directory(&mut optional, SECURITY, end as u32, 16);
        }
        header.extend(&optional);
        for (index, (name, data, flags, loaded)) in all.iter().enumerate() {
            let mut entry = [0u8; 40];
            entry[..name.len()].copy_from_slice(name.as_bytes());
            let size = data.len().div_ceil(FILE_ALIGNMENT).max(1) * FILE_ALIGNMENT;
            let virtual_size = loaded.unwrap_or(data.len().max(1) as u32);
            entry[8..12].copy_from_slice(&virtual_size.to_le_bytes());
            entry[12..16].copy_from_slice(&rva(index).to_le_bytes());
            entry[16..20].copy_from_slice(&(size as u32).to_le_bytes());
            entry[20..24].copy_from_slice(&(starts[index] as u32).to_le_bytes());
            entry[36..40].copy_from_slice(&flags.to_le_bytes());
            header.extend(entry);
        }
        out[PE_HEADER..PE_HEADER + header.len()].copy_from_slice(&header);
        for (index, (_, data, _, _)) in all.iter().enumerate() {
            out.resize(starts[index], 0);
            out.extend_from_slice(data);
        }
        out.resize(end, 0);
        if self.signed {
            out.extend(16u32.to_le_bytes());
            out.extend(0x0200u16.to_le_bytes());
            out.extend(0x0002u16.to_le_bytes());
            out.extend([0x30; 8]);
        }
        out
    }
}

//! DXMT's NVAPI made to tell a runner's card. As shipped, DXMT's
//! `nvapi64.dll` answers as an RTX 4090 (AD100, AD102), driver 999.99, on
//! branch `r57218_000`. Its name, architecture and branch make NVAPI tell
//! an identity's card instead, so it agrees with the runner's Wine and DXGI.
//!
//! The rules, each tested in `nvapi::tests`:
//!
//! 1. Each place is found exactly once, holding DXMT's bytes or the
//!    identity's: the branch in the whole file, the architecture inside
//!    the code that checks both versions of NVAPI's architecture
//!    structure, which is only GetArchInfo: a function `.pdata` lists, or,
//!    as DXMT f0f9000's build has it as a leaf function, a stretch of code
//!    `.pdata` lists no function in. When GetArchInfo does not hold it, as
//!    in DXMT v0.80's release build, it is an 8-byte constant in data,
//!    found once in the whole file, that GetArchInfo loads exactly once
//!    with a `mov r64, [rip+disp32]` and then stores from that register,
//!    and that no other code appears to read (see
//!    [`Layout::loaded_constant`]). The name is found once in the
//!    whole file, or as exactly two places of known kinds and nothing
//!    else: once as the immediate of a `mov r64, imm64` inside a function
//!    in code, which is what GetFullName copies after the full name's
//!    first 16 bytes, and once as the end of the full name, "NVIDIA
//!    GeForce " and the name with its terminator, in data. No code reads
//!    that end, as DXMT f0f9000's build has it, but it is patched too so
//!    the file never names two cards. Any other occurrence is refused.
//!
//!    An arm64 build, which DXMT ships as an ARM64X image, holds each place
//!    once for each view of the image ([`crate::pe::Image::one_per_view`]):
//!    twice, both in one form, in an ARM64X image. Its GetFullName copies
//!    the whole full name from data, so the name counts only as the end of
//!    a full name there, and any other occurrence is refused. Its
//!    GetArchInfo writes the architecture with four instructions, `mov x8,
//!    #architecture`, `mov w0, wzr`, `mov w9, #-1`, `movk x8,
//!    #implementation, lsl #32`, between the two version checks and the
//!    stores to the caller's structure; only those four are its place, and
//!    an architecture or implementation wider than the 16 bits of their
//!    immediates cannot be written.
//! 2. A place lies in a section Windows loads and keeps, and no base
//!    relocation touches it.
//! 3. DXMT's bytes at every place is a file as shipped; the identity's at
//!    every place is a patched one. A mix, or a place rule 1 or 2 refuses,
//!    is not a file Cuvee can tell, and the reason is kept.
//! 4. Only a file as shipped and unsigned is patched, and only at its
//!    places. An identity DXMT already answers with leaves it as it is;
//!    one whose driver differs from DXMT's is refused, since the driver is
//!    not one of the places.
//! 5. A file with no place that names a card tells no card, and is left as
//!    it is with nothing to do: no code checks the architecture structure,
//!    no name of DXMT's or of a card Cuvee writes occurs anywhere, and the
//!    branch is found as DXMT ships it. DXMT's builds before GetFullName and
//!    GetArchInfo are such files; games take the card from DXGI.

use std::ops::Range;

use object::LittleEndian as LE;
use object::Object as _;
use object::pe::{
    IMAGE_DIRECTORY_ENTRY_EXCEPTION, IMAGE_DIRECTORY_ENTRY_SECURITY, IMAGE_REL_BASED_ABSOLUTE,
    IMAGE_SCN_CNT_CODE, IMAGE_SCN_MEM_DISCARDABLE,
};
use object::read::pe::{DataDirectories, PeFile64, SectionTable};

use crate::identity::{Card, DriverVersion, GpuIdentity, arch};
use crate::pattern::Pattern;
use crate::pe::Image;

/// What DXMT's NVAPI answers as shipped (nvapi.cpp: GetFullName,
/// GetArchInfo, GetDriverAndBranchVersion).
pub(crate) const SHIPPED_NAME: &[u8; 8] = b"RTX 4090";
const SHIPPED_ARCHITECTURE: u32 = arch::AD100;
const SHIPPED_IMPLEMENTATION: u32 = arch::AD102;
pub(crate) const SHIPPED_DRIVER: DriverVersion = DriverVersion(99_999);
/// The branch DXMT answers: its format below, filled in with the NVAPI SDK
/// version its headers carry, 57218.
pub(crate) const SHIPPED_BRANCH: &str = "r57218_000";
/// That format, with its terminator. A branch of the same length replaces
/// it, and the unused argument is ignored.
const SHIPPED_BRANCH_FORMAT: &[u8; 8] = b"r{}_000\0";
/// `NV_GPU_ARCH_INFO_VER_1` and `_VER_2`: the structure's size with its
/// version in the high half. GetArchInfo checks a caller's structure
/// against both.
const ARCH_INFO_V1: u32 = 0x0001_0010;
const ARCH_INFO_V2: u32 = 0x0002_0010;
/// One `.pdata` entry: a function's start, end and unwind data, as RVAs.
const FUNCTION_ENTRY_LEN: usize = 12;
/// What one base relocation may change, taken for every kind: the 8 bytes
/// of `IMAGE_REL_BASED_DIR64`, so no relocated byte is missed.
const RELOCATED_LEN: u32 = 8;
/// What a full name holds before the short one, in DXMT's GetFullName.
const FULL_NAME_PREFIX: &[u8] = b"NVIDIA GeForce ";
/// The REX prefixes of a `mov r64, imm64`: W, and W with B for r8 to r15.
const MOV_IMM64_REX: [u8; 2] = [0x48, 0x49];
/// Its opcodes, `B8+r`, one per register.
const MOV_IMM64_OPCODES: std::ops::RangeInclusive<u8> = 0xB8..=0xBF;
/// The prefix and opcode before the immediate.
const MOV_IMM64_LEN: usize = 2;
/// A REX prefix with W, which makes the operand 64 bits, under the mask
/// that leaves out its R, X and B bits.
const REX_W: u8 = 0x48;
const REX_W_MASK: u8 = 0xF8;
/// REX's R bit, the high bit of ModRM's register.
const REX_R: u8 = 0x04;
/// `mov r64, r/m64` and `mov r/m64, r64`.
const MOV_LOAD: u8 = 0x8B;
const MOV_STORE: u8 = 0x89;
/// ModRM with mod 00 and r/m 101: memory at RIP plus a 32-bit
/// displacement. The mask picks those two fields.
const RIP_RELATIVE: u8 = 0x05;
const MOD_RM_MASK: u8 = 0xC7;
/// ModRM's reg field, the register a `mov` loads or stores.
const REG_SHIFT: u8 = 3;
const REG_MASK: u8 = 0x7;
/// ModRM's mod field; 11 names a register, not memory.
const MOD_MASK: u8 = 0xC0;
const MOD_REGISTER: u8 = 0xC0;
/// The bytes of a `mov r64, [rip+disp32]`: REX, opcode, ModRM, disp32.
const RIP_LOAD_LEN: usize = 7;
/// A displacement's bytes.
const DISP_LEN: usize = 4;
/// The widest read the readers check counts: 16 bytes, an SSE load such
/// as the `movdqa` DXMT v0.80's release build has right before the
/// architecture, which ends where the architecture starts.
const WIDEST_READ: u32 = 16;

/// `IMAGE_FILE_MACHINE_ARM64`: DXMT's arm64 build, whose GetArchInfo is
/// found by its arm64 code and whose `.pdata` entries are not x64's.
const ARM64: u16 = object::pe::IMAGE_FILE_MACHINE_ARM64.0;
/// An arm64 instruction's bytes.
const ARM64_INSTRUCTION: usize = 4;
/// A whole arm64 instruction, every bit of it as DXMT has it.
const WHOLE: u32 = u32::MAX;
/// What of a `b.cond` must match: its opcode and condition, not where it
/// branches to.
const B_COND_KEEP: u32 = 0xFF00_001F;
/// What of a `movz` or `movk` must match: all but its 16-bit immediate,
/// which starts at bit 5.
const IMM16_KEEP: u32 = 0xFFE0_001F;
const IMM16_SHIFT: u32 = 5;
/// The arm64 pair's instructions with zero immediates: `mov x8, #imm`
/// (`movz`), `mov w0, wzr`, `mov w9, #-1` (`movn w9, #0`) and `movk x8,
/// #imm, lsl #32`.
const MOVZ_X8: u32 = 0xD280_0008;
const MOV_W0_WZR: u32 = 0x2A1F_03E0;
const MOV_W9_ALL_ONES: u32 = 0x1280_0009;
const MOVK_X8_HIGH: u32 = 0xF2C0_0008;
/// DXMT's arm64 GetArchInfo before the pair: it loads the caller's version
/// (`ldr w8, [x1]`), checks it against version 2 (`sub w9, w8, #0x20, lsl
/// #12`, `cmp w9, #0x10`, `b.eq`) and version 1 (`mov w9, #0x10`, `movk w9,
/// #0x1, lsl #16`, `cmp w8, w9`, `b.ne`).
const ARM64_VERSION_CHECKS: [(u32, u32); 8] = [
    (0xB940_0028, WHOLE),
    (0x5140_8109, WHOLE),
    (0x7100_413F, WHOLE),
    (0x5400_00A0, B_COND_KEEP),
    (0x5280_0209, WHOLE),
    (0x72A0_0029, WHOLE),
    (0x6B09_011F, WHOLE),
    (0x5400_0101, B_COND_KEEP),
];
/// The pair, whatever its immediates.
const ARM64_PAIR: [(u32, u32); 4] = [
    (MOVZ_X8, IMM16_KEEP),
    (MOV_W0_WZR, WHOLE),
    (MOV_W9_ALL_ONES, WHOLE),
    (MOVK_X8_HIGH, IMM16_KEEP),
];
/// After the pair: the revision and the pair stored in the caller's
/// structure (`str w9, [x1, #0xc]`, `stur x8, [x1, #0x4]`).
const ARM64_ARCH_STORES: [(u32, u32); 2] = [(0xB900_0C29, WHOLE), (0xF800_4028, WHOLE)];

/// Why a file every place of which holds DXMT's bytes tells no card of
/// Cuvee's: Cuvee can patch it and has not.
pub const AS_SHIPPED: &str = "it answers as DXMT ships it";

/// Why a file whose places hold some of an identity's bytes is left alone.
pub(crate) const PARTLY_PATCHED: &str = "it is partly patched";

/// What became of a build's NVAPI for one runner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NvapiIdentity {
    /// It answers as this card, with the runner kind's driver.
    Patched { card: Card },
    /// It is left as DXMT ships it, since it is not a build Cuvee can
    /// patch, for this reason.
    AsShipped { why: String },
    /// It names no card at all, so there is nothing to tell: games take
    /// the card from DXGI. It answers only DXMT's driver and branch.
    NoCard,
}

/// What an `nvapi64.dll` holds at the places an identity changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NvapiState {
    /// DXMT's bytes at every place.
    Original,
    /// The identity's bytes at every place, where they differ from DXMT's.
    Patched,
    /// Every place found, holding neither DXMT's bytes everywhere nor the
    /// identity's.
    PartlyPatched,
    /// Not a build Cuvee can tell, for this reason.
    Unrecognised { why: String },
    /// A file with no place that names a card; see [`NvapiIdentity::NoCard`].
    TellsNoCard,
}

/// What `data` holds at the places that make NVAPI answer as `identity`.
pub(crate) fn inspect(data: &[u8], identity: &GpuIdentity) -> NvapiState {
    match located(data, identity) {
        Ok(found) if found.iter().all(|place| place.holds == Holds::Shipped) => {
            NvapiState::Original
        }
        Ok(found)
            if found
                .iter()
                .all(|place| place.holds == Holds::Identity || place.unchanged) =>
        {
            NvapiState::Patched
        }
        Ok(_) => NvapiState::PartlyPatched,
        Err(_) if names_no_card(data, std::slice::from_ref(identity)) => NvapiState::TellsNoCard,
        Err(why) => NvapiState::Unrecognised { why },
    }
}

/// What an installed `nvapi64.dll` tells a runner whose kind's identities
/// are `identities`: the card whose bytes every place holds, which for an
/// identity DXMT already answers with is DXMT's file as shipped; otherwise
/// why none.
pub(crate) fn tells(data: &[u8], identities: &[GpuIdentity; 4]) -> NvapiIdentity {
    let holds_all = |identity: &GpuIdentity| {
        located(data, identity).is_ok_and(|found| {
            found
                .iter()
                .all(|place| place.holds == Holds::Identity || place.unchanged)
        })
    };
    if let Some(card) = Card::ALL
        .into_iter()
        .find(|card| holds_all(&identities[card.index()]))
    {
        return NvapiIdentity::Patched { card };
    }
    if names_no_card(data, identities) {
        return NvapiIdentity::NoCard;
    }
    // Why none: read against the default card, or against the first card
    // whose places are all found, since some places of one card hold
    // bytes another's do not.
    let found = located(data, &identities[Card::DEFAULT.index()]).or_else(|why| {
        identities
            .iter()
            .find_map(|identity| located(data, identity).ok())
            .ok_or(why)
    });
    let why = match found {
        Ok(found) if found.iter().all(|place| place.holds == Holds::Shipped) => {
            AS_SHIPPED.to_owned()
        }
        Ok(_) => PARTLY_PATCHED.to_owned(),
        Err(why) => why,
    };
    NvapiIdentity::AsShipped { why }
}

/// Whether any place of `identity` in `data` holds the identity's bytes
/// where they differ from DXMT's: a file patched, or partly.
pub(crate) fn changed(data: &[u8], identity: &GpuIdentity) -> bool {
    located(data, identity).is_ok_and(|found| {
        found
            .iter()
            .any(|place| place.holds == Holds::Identity && !place.unchanged)
    })
}

/// The one name of `names` that `data` holds, however many times, when it
/// holds no other of them; `None` when it holds none or several. A file
/// whose places Cuvee cannot find still tells games the name it holds.
pub(crate) fn named<'a>(data: &[u8], names: &[&'a str]) -> Option<&'a str> {
    let mut held = names
        .iter()
        .copied()
        .filter(|name| occurrences(data, name.as_bytes()).next().is_some());
    let first = held.next()?;
    held.all(|other| other == first).then_some(first)
}

/// The driver and branch of the one branch `data` holds among DXMT's
/// format and those `identities` write, however many times; `None` when it
/// holds none or several.
pub(crate) fn branch_held(
    data: &[u8],
    identities: &[GpuIdentity],
) -> Option<(DriverVersion, &'static str)> {
    let shipped = (
        SHIPPED_BRANCH_FORMAT.to_vec(),
        SHIPPED_DRIVER,
        SHIPPED_BRANCH,
    );
    let written = identities.iter().filter_map(|identity| {
        let bytes = identity.branch_bytes().ok()?;
        Some((bytes.to_vec(), identity.driver, identity.branch))
    });
    let mut held = std::iter::once(shipped)
        .chain(written)
        .filter(|(bytes, _, _)| occurrences(data, bytes).next().is_some())
        .map(|(_, driver, branch)| (driver, branch));
    let first = held.next()?;
    held.all(|other| other == first).then_some(first)
}

/// `data` made to answer as `identity`, or why it cannot be.
pub(crate) fn patch(data: &[u8], identity: &GpuIdentity) -> Result<Vec<u8>, String> {
    if Layout::of(data)?.signed {
        return Err("it is signed, and a change would break its signature".into());
    }
    let found = located(data, identity)?;
    if found.iter().any(|place| place.holds != Holds::Shipped) {
        return Err(match inspect(data, identity) {
            NvapiState::Patched => "it is already patched".into(),
            _ => PARTLY_PATCHED.into(),
        });
    }
    let mut out = data.to_vec();
    for place in found {
        out[place.at..place.at + place.bytes.len()].copy_from_slice(&place.bytes);
    }
    Ok(out)
}

/// One place an identity changes.
struct Site {
    what: &'static str,
    shipped: Vec<u8>,
    identity: Vec<u8>,
    /// Found only inside GetArchInfo, since the bytes also occur elsewhere.
    in_arch_info: bool,
    /// The card name, which may be found as GetFullName's immediate and
    /// the end of the full name in data (rule 1).
    is_name: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holds {
    Shipped,
    Identity,
}

/// A site found: where, what it holds, and the identity's bytes for it.
struct Place {
    at: usize,
    holds: Holds,
    bytes: Vec<u8>,
    /// The identity's bytes are DXMT's.
    unchanged: bool,
}

/// The places of `identity`, in an arm64 build when `arm64`.
fn sites(identity: &GpuIdentity, arm64: bool) -> Result<[Site; 3], String> {
    if identity.driver != SHIPPED_DRIVER {
        return Err(format!(
            "DXMT's NVAPI answers driver {}, and Cuvee does not change it",
            SHIPPED_DRIVER.0
        ));
    }
    let name = identity
        .nvapi_name_bytes()
        .map_err(|error| error.to_string())?;
    let branch = if identity.branch == SHIPPED_BRANCH {
        SHIPPED_BRANCH_FORMAT.to_vec()
    } else {
        identity
            .branch_bytes()
            .map_err(|error| error.to_string())?
            .to_vec()
    };
    let arch = |architecture: u32, implementation: u32| {
        if arm64 {
            arm64_pair(architecture, implementation)
        } else {
            Ok([architecture, implementation]
                .map(u32::to_le_bytes)
                .concat())
        }
    };
    Ok([
        Site {
            what: "card name",
            shipped: SHIPPED_NAME.to_vec(),
            identity: name.to_vec(),
            in_arch_info: false,
            is_name: true,
        },
        Site {
            what: "architecture",
            shipped: arch(SHIPPED_ARCHITECTURE, SHIPPED_IMPLEMENTATION)?,
            identity: arch(identity.architecture, identity.implementation)?,
            in_arch_info: true,
            is_name: false,
        },
        Site {
            what: "branch",
            shipped: SHIPPED_BRANCH_FORMAT.to_vec(),
            identity: branch,
            in_arch_info: false,
            is_name: false,
        },
    ])
}

/// The arm64 pair's bytes for an architecture and implementation, or why
/// one does not fit its instruction.
fn arm64_pair(architecture: u32, implementation: u32) -> Result<Vec<u8>, String> {
    let immediate = |value: u32, what: &str| {
        u16::try_from(value)
            .map(|value| u32::from(value) << IMM16_SHIFT)
            .map_err(|_| format!("its {what} does not fit the instruction that writes it"))
    };
    // An immediate's bits are clear in its instruction, so adding sets
    // them. Unlike `|`, no other operator gives the same word, so mutants
    // are caught.
    let words = [
        MOVZ_X8 + immediate(architecture, "architecture")?,
        MOV_W0_WZR,
        MOV_W9_ALL_ONES,
        MOVK_X8_HIGH + immediate(implementation, "implementation")?,
    ];
    Ok(words.iter().flat_map(|word| word.to_le_bytes()).collect())
}

/// True when `data` is DXMT's NVAPI with no place that names a card (rule
/// 5): no code checks the architecture structure, so there is no
/// GetArchInfo; neither DXMT's name nor any of `identities`' occurs
/// anywhere; and the branch is found as DXMT ships it, by rules 1 and 2.
/// Any one missing leaves the file unrecognised.
fn names_no_card(data: &[u8], identities: &[GpuIdentity]) -> bool {
    let Ok(layout) = Layout::of(data) else {
        return false;
    };
    let arch_info = layout.arch_info(data);
    if !arch_info.is_empty() {
        return false;
    }
    let named = |name: &[u8]| occurrences(data, name).next().is_some();
    if named(SHIPPED_NAME)
        || identities
            .iter()
            .any(|identity| identity.nvapi_name_bytes().is_ok_and(|name| named(&name)))
    {
        return false;
    }
    let branch = Site {
        what: "branch",
        shipped: SHIPPED_BRANCH_FORMAT.to_vec(),
        identity: SHIPPED_BRANCH_FORMAT.to_vec(),
        in_arch_info: false,
        is_name: false,
    };
    locate(data, &layout, &arch_info, &branch)
        .is_ok_and(|places| places.iter().all(|place| place.holds == Holds::Shipped))
}

/// Each site of `identity` in `data`, checked by rules 1 and 2.
fn located(data: &[u8], identity: &GpuIdentity) -> Result<Vec<Place>, String> {
    let layout = Layout::of(data)?;
    let arch_info = layout.arch_info(data);
    let mut found = Vec::new();
    for site in sites(identity, layout.arm64)? {
        found.extend(locate(data, &layout, &arch_info, &site)?);
    }
    Ok(found)
}

/// Where `site` is in `data`, checked by rules 1 and 2: one place, or two
/// for a name; `arch_info` is the code GetArchInfo may be.
fn locate(
    data: &[u8],
    layout: &Layout,
    arch_info: &[Range<usize>],
    site: &Site,
) -> Result<Vec<Place>, String> {
    let mut candidates: Vec<(usize, Holds)> = occurrences(data, &site.shipped)
        .map(|at| (at, Holds::Shipped))
        .collect();
    // Bytes DXMT already has are found once, as DXMT's.
    if site.identity != site.shipped {
        candidates.extend(occurrences(data, &site.identity).map(|at| (at, Holds::Identity)));
    }
    if site.in_arch_info {
        candidates.retain(|&(at, _)| {
            arch_info
                .iter()
                .any(|function| function.start <= at && at + site.shipped.len() <= function.end)
        });
        if candidates.is_empty() && !layout.arm64 {
            candidates.push(layout.loaded_constant(data, arch_info, site)?);
        }
    }
    let len = site.shipped.len();
    let places = if layout.arm64 {
        layout.one_per_view(data, candidates, site)?
    } else {
        one_or_name(data, layout, candidates, site)?
    };
    places
        .into_iter()
        .map(|(at, holds)| {
            layout.check(at..at + len, site.what)?;
            Ok(Place {
                at,
                holds,
                unchanged: site.identity == site.shipped,
                bytes: site.identity.clone(),
            })
        })
        .collect()
}

/// An x64 build's places of `site` among `candidates`: one, or for a name
/// two of the kinds rule 1 accepts.
fn one_or_name(
    data: &[u8],
    layout: &Layout,
    candidates: Vec<(usize, Holds)>,
    site: &Site,
) -> Result<Vec<(usize, Holds)>, String> {
    let len = site.shipped.len();
    Ok(match candidates.as_slice() {
        [one] => vec![*one],
        [] => return Err(format!("its {} is not there", site.what)),
        many if site.is_name && layout.name_kinds(data, many, len) => many.to_vec(),
        many => {
            return Err(format!("its {} is found {} times", site.what, many.len()));
        }
    })
}

/// Where `needle` starts in `data`.
fn occurrences<'a>(data: &'a [u8], needle: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
    data.windows(needle.len())
        .enumerate()
        .filter(move |(_, window)| *window == needle)
        .map(|(at, _)| at)
}

/// What rules 1 and 2 need of the PE file.
struct Layout {
    sections: Vec<Section>,
    /// Each function's code, as file offsets.
    functions: Vec<Range<usize>>,
    /// What base relocations change, as RVAs.
    relocated: Vec<Range<u32>>,
    /// Where the image is meant to load, which a relocated pointer holds
    /// plus an RVA.
    image_base: u64,
    signed: bool,
    /// The image's views, which an arm64 build's places are counted by.
    image: Image,
    /// An arm64 build.
    arm64: bool,
}

/// A section's bytes Windows loads.
struct Section {
    file: Range<usize>,
    rva: u32,
    discardable: bool,
    code: bool,
}

impl Layout {
    fn of(data: &[u8]) -> Result<Layout, String> {
        let pe = PeFile64::parse(data).map_err(|_| "it is not a 64-bit Windows DLL".to_owned())?;
        let image_base = pe.relative_address_base();
        let table = pe.section_table();
        let directories = pe.data_directories();
        let sections: Vec<Section> = table
            .iter()
            .map(|header| {
                let start = header.pointer_to_raw_data.get(LE) as usize;
                let loaded = header
                    .size_of_raw_data
                    .get(LE)
                    .min(header.virtual_size.get(LE)) as usize;
                Section {
                    file: start..start + loaded,
                    rva: header.virtual_address.get(LE),
                    discardable: header
                        .characteristics
                        .get(LE)
                        .contains(IMAGE_SCN_MEM_DISCARDABLE),
                    code: header.characteristics.get(LE).contains(IMAGE_SCN_CNT_CODE),
                }
            })
            .collect();
        let image = Image::parse(data)?;
        let arm64 = image.machine == ARM64;
        // Its GetArchInfo is found by its code alone.
        let functions = if arm64 {
            Vec::new()
        } else {
            functions(data, &directories, &table, &sections)?
        };
        let relocated = relocated(data, &directories, &table)?;
        let signed = directories
            .get(IMAGE_DIRECTORY_ENTRY_SECURITY)
            .is_some_and(|directory| directory.size.get(LE) != 0);
        Ok(Layout {
            sections,
            functions,
            relocated,
            image_base,
            signed,
            image,
            arm64,
        })
    }

    /// The code holding both versions of the architecture structure: the
    /// functions `.pdata` lists, and the stretches of code it lists none in,
    /// where a leaf function, which needs no unwind entry, lies.
    fn arch_info(&self, data: &[u8]) -> Vec<Range<usize>> {
        if self.arm64 {
            return self.arm64_arch_info(data);
        }
        let holds =
            |code: &[u8], value: u32| occurrences(code, &value.to_le_bytes()).next().is_some();
        self.functions
            .iter()
            .cloned()
            .chain(self.uncovered())
            .filter(|code| {
                data.get(code.clone())
                    .is_some_and(|code| holds(code, ARCH_INFO_V1) && holds(code, ARCH_INFO_V2))
            })
            .collect()
    }

    /// An arm64 build's GetArchInfo: each place in code holding its version
    /// checks, a pair and its stores; only the pair's four instructions,
    /// where the architecture is found.
    fn arm64_arch_info(&self, data: &[u8]) -> Vec<Range<usize>> {
        let shape: Vec<(u32, u32)> =
            [&ARM64_VERSION_CHECKS[..], &ARM64_PAIR, &ARM64_ARCH_STORES].concat();
        let shape = Pattern::arm64(&shape);
        let pair = ARM64_VERSION_CHECKS.len() * ARM64_INSTRUCTION;
        shape
            .find_all(data)
            .into_iter()
            .filter(|&at| {
                self.section(&(at..at + shape.len()))
                    .is_some_and(|section| section.code)
            })
            .map(|at| at + pair..at + pair + ARM64_PAIR.len() * ARM64_INSTRUCTION)
            .collect()
    }

    /// An arm64 build's places of `site` among `candidates`: one per view
    /// of the image, in one form, and a name only as the end of a full
    /// name.
    fn one_per_view(
        &self,
        data: &[u8],
        candidates: Vec<(usize, Holds)>,
        site: &Site,
    ) -> Result<Vec<(usize, Holds)>, String> {
        let len = site.shipped.len();
        let what = site.what;
        if candidates.is_empty() {
            return Err(format!("its {what} is not there"));
        }
        if site.is_name
            && candidates
                .iter()
                .any(|&(at, _)| !self.ends_full_name(data, at, len))
        {
            return Err(format!("its {what} is found outside the full name"));
        }
        let hits: Vec<usize> = candidates.iter().map(|&(at, _)| at).collect();
        self.image
            .one_per_view(data, &hits, len)
            .map_err(|why| format!("its {what} is {why}"))?;
        Ok(candidates)
    }

    /// Each stretch of a code section no function `.pdata` lists covers.
    /// Between functions that touch, a stretch is empty and holds nothing.
    fn uncovered(&self) -> Vec<Range<usize>> {
        let mut stretches = Vec::new();
        for section in self.sections.iter().filter(|section| section.code) {
            let mut covered: Vec<&Range<usize>> = self
                .functions
                .iter()
                .filter(|function| section.file.contains(&function.start))
                .collect();
            covered.sort_by_key(|function| function.start);
            let mut at = section.file.start;
            for function in covered {
                stretches.push(at..function.start);
                at = at.max(function.end);
            }
            stretches.push(at..section.file.end);
        }
        stretches
    }

    /// The loaded section holding all of `place`.
    fn section(&self, place: &Range<usize>) -> Option<&Section> {
        self.sections
            .iter()
            .find(|section| section.file.start <= place.start && place.end <= section.file.end)
    }

    /// Whether the name's `found` places, each `len` bytes, are the two
    /// kinds rule 1 accepts: exactly one immediate in code and one end of
    /// the full name in data.
    fn name_kinds(&self, data: &[u8], found: &[(usize, Holds)], len: usize) -> bool {
        let immediates = found
            .iter()
            .filter(|&&(at, _)| self.is_immediate(data, at, len))
            .count();
        let ends = found
            .iter()
            .filter(|&&(at, _)| self.ends_full_name(data, at, len))
            .count();
        found.len() == 2 && immediates == 1 && ends == 1
    }

    /// Whether the `len` bytes at `at` are the immediate of a `mov r64,
    /// imm64` inside a function in a code section.
    fn is_immediate(&self, data: &[u8], at: usize, len: usize) -> bool {
        let Some(start) = at.checked_sub(MOV_IMM64_LEN) else {
            return false;
        };
        let end = at + len;
        MOV_IMM64_REX.contains(&data[start])
            && MOV_IMM64_OPCODES.contains(&data[start + 1])
            && self
                .section(&(start..end))
                .is_some_and(|section| section.code)
            && self
                .functions
                .iter()
                .any(|function| function.start <= start && end <= function.end)
    }

    /// Whether the `len` bytes at `at` end a full name in a data section:
    /// "NVIDIA GeForce " before them and a terminator after.
    fn ends_full_name(&self, data: &[u8], at: usize, len: usize) -> bool {
        let Some(start) = at.checked_sub(FULL_NAME_PREFIX.len()) else {
            return false;
        };
        let end = at + len;
        data.get(start..at) == Some(FULL_NAME_PREFIX)
            && data.get(end) == Some(&0)
            && self
                .section(&(start..end + 1))
                .is_some_and(|section| !section.code)
    }

    /// The architecture as a constant GetArchInfo loads (rule 1), as DXMT
    /// v0.80's release build has it: `site`'s bytes found once in the whole
    /// file, in a data section; loaded exactly once inside `arch_info` by a
    /// `mov r64, [rip+disp32]` aimed at their start; that register then
    /// stored to memory by a 64-bit `mov` later in the same code; and no
    /// other reader seen.
    ///
    /// A reader is any RIP-relative operand in code, or any relocated
    /// pointer, aimed from 15 bytes before the constant to its last byte,
    /// so a 16-byte read that overlaps it counts. Without a decoder, every
    /// byte of code that looks like such a ModRM counts, and a false one
    /// only refuses a file. What this cannot see is a base address built
    /// some other way, such as with `lea`, and read at an offset; a read
    /// wider than 16 bytes; and, since an operand is taken to end the
    /// instruction, a 16-byte read with an immediate after its displacement
    /// that reaches only the constant's first byte. That is accepted:
    /// GetArchInfo's own load is aimed at the constant's exact start, the
    /// constant occurs once in the file, and anything else found refuses.
    fn loaded_constant(
        &self,
        data: &[u8],
        arch_info: &[Range<usize>],
        site: &Site,
    ) -> Result<(usize, Holds), String> {
        let what = site.what;
        let not_there = || format!("its {what} is not there");
        if arch_info.is_empty() {
            return Err(not_there());
        }
        let mut found: Vec<(usize, Holds)> = occurrences(data, &site.shipped)
            .map(|at| (at, Holds::Shipped))
            .collect();
        if site.identity != site.shipped {
            found.extend(occurrences(data, &site.identity).map(|at| (at, Holds::Identity)));
        }
        let (at, holds) = match found.as_slice() {
            [one] => *one,
            [] => return Err(not_there()),
            many => return Err(format!("its {what} is found {} times", many.len())),
        };
        // Rule 2, checked after, refuses a constant reaching past what
        // Windows loads.
        let start = match self
            .sections
            .iter()
            .find(|section| section.file.contains(&at))
        {
            Some(section) if !section.code => section.rva + (at - section.file.start) as u32,
            _ => return Err(not_there()),
        };
        let loads: Vec<(usize, &Range<usize>)> = arch_info
            .iter()
            .flat_map(|code| {
                (code.start..code.end.saturating_sub(RIP_LOAD_LEN - 1))
                    .filter(|&load| self.loads(data, load, start))
                    .map(move |load| (load, code))
            })
            .collect();
        let (load, code) = match loads.as_slice() {
            [one] => *one,
            [] => return Err(format!("GetArchInfo does not load its {what}")),
            many => return Err(format!("GetArchInfo loads its {what} {} times", many.len())),
        };
        let register = register(data[load], data[load + 2]);
        if !(load + RIP_LOAD_LEN..code.end.saturating_sub(2))
            .any(|store| stores(data, store, register))
        {
            return Err(format!("GetArchInfo does not store the {what} it loads"));
        }
        let first = i64::from(start) - i64::from(WIDEST_READ - 1);
        let reach = first..i64::from(start) + site.shipped.len() as i64;
        if self.rip_reader(data, &reach, load + 2) || self.pointer_into(data, &reach) {
            return Err(format!("other code may read its {what}"));
        }
        Ok((at, holds))
    }

    /// Whether the bytes at `at` are a `mov r64, [rip+disp32]` of the RVA
    /// `target`.
    fn loads(&self, data: &[u8], at: usize, target: u32) -> bool {
        data[at] & REX_W_MASK == REX_W
            && data[at + 1] == MOV_LOAD
            && data[at + 2] & MOD_RM_MASK == RIP_RELATIVE
            && self.rip_target(data, at + 2) == Some(i64::from(target))
    }

    /// Where a RIP-relative operand whose ModRM is at `modrm` points, as an
    /// RVA, taking the instruction to end with its displacement.
    fn rip_target(&self, data: &[u8], modrm: usize) -> Option<i64> {
        let end = modrm + 1 + DISP_LEN;
        let disp = data.get(modrm + 1..end)?;
        let disp = i32::from_le_bytes([disp[0], disp[1], disp[2], disp[3]]);
        let section = self.section(&(modrm..end))?;
        let end = section.rva + (end - section.file.start) as u32;
        Some(i64::from(end) + i64::from(disp))
    }

    /// Whether any byte of code but `except` looks like the ModRM of a
    /// RIP-relative operand aimed into `reach`.
    fn rip_reader(&self, data: &[u8], reach: &Range<i64>, except: usize) -> bool {
        self.sections
            .iter()
            .filter(|section| section.code)
            .flat_map(|section| section.file.clone())
            .filter(|&modrm| modrm != except && data[modrm] & MOD_RM_MASK == RIP_RELATIVE)
            .any(|modrm| {
                self.rip_target(data, modrm)
                    .is_some_and(|to| reach.contains(&to))
            })
    }

    /// Whether a base relocation's pointer is aimed into `reach`.
    fn pointer_into(&self, data: &[u8], reach: &Range<i64>) -> bool {
        self.relocated.iter().any(|relocated| {
            file_offset(&self.sections, relocated.start)
                .and_then(|at| data.get(at..at + RELOCATED_LEN as usize))
                .and_then(|bytes| bytes.try_into().ok())
                .map(u64::from_le_bytes)
                .and_then(|pointer| pointer.checked_sub(self.image_base))
                .and_then(|rva| i64::try_from(rva).ok())
                .is_some_and(|rva| reach.contains(&rva))
        })
    }

    /// Rule 2 for the bytes at `place`.
    fn check(&self, place: Range<usize>, what: &str) -> Result<(), String> {
        let section = self
            .section(&place)
            .ok_or_else(|| format!("its {what} lies outside what Windows loads"))?;
        if section.discardable {
            return Err(format!("its {what} lies in a section Windows discards"));
        }
        let start = section.rva + (place.start - section.file.start) as u32;
        let rva = start..start + (place.end - place.start) as u32;
        if self
            .relocated
            .iter()
            .any(|changed| changed.start < rva.end && rva.start < changed.end)
        {
            return Err(format!("a relocation changes its {what}"));
        }
        Ok(())
    }
}

/// Whether the bytes at `at` store the 64-bit `register` (0 to 15) to
/// memory with a `mov r/m64, r64`.
fn stores(data: &[u8], at: usize, register: u8) -> bool {
    let [rex, opcode, modrm] = [data[at], data[at + 1], data[at + 2]];
    rex & REX_W_MASK == REX_W
        && opcode == MOV_STORE
        && modrm & MOD_MASK != MOD_REGISTER
        && self::register(rex, modrm) == register
}

/// The register, 0 to 15, of a ModRM's reg field and its REX's R bit.
fn register(rex: u8, modrm: u8) -> u8 {
    ((rex & REX_R) << 1) + ((modrm >> REG_SHIFT) & REG_MASK)
}

/// Each function `.pdata` lists, as file offsets.
fn functions(
    data: &[u8],
    directories: &DataDirectories<'_>,
    table: &SectionTable<'_>,
    sections: &[Section],
) -> Result<Vec<Range<usize>>, String> {
    let Some(directory) = directories.get(IMAGE_DIRECTORY_ENTRY_EXCEPTION) else {
        return Ok(Vec::new());
    };
    let entries = directory
        .data(data, table)
        .map_err(|_| "its function table lies outside the file".to_owned())?;
    Ok(entries
        .as_chunks::<FUNCTION_ENTRY_LEN>()
        .0
        .iter()
        .filter_map(|entry| {
            let rva = |at: usize| {
                u32::from_le_bytes([entry[at], entry[at + 1], entry[at + 2], entry[at + 3]])
            };
            let start = file_offset(sections, rva(0))?;
            let end = start + rva(4).checked_sub(rva(0))? as usize;
            Some(start..end)
        })
        .collect())
}

/// Where the byte at `rva` lies in the file, when a section loads it.
fn file_offset(sections: &[Section], rva: u32) -> Option<usize> {
    sections.iter().find_map(|section| {
        let offset = rva.checked_sub(section.rva)? as usize;
        (offset < section.file.len()).then_some(section.file.start + offset)
    })
}

/// What the base relocations change, as RVAs.
fn relocated(
    data: &[u8],
    directories: &DataDirectories<'_>,
    table: &SectionTable<'_>,
) -> Result<Vec<Range<u32>>, String> {
    let broken = |_| "its relocations are not ones Cuvee reads".to_owned();
    let mut relocated = Vec::new();
    let Some(mut blocks) = directories.relocation_blocks(data, table).map_err(broken)? else {
        return Ok(relocated);
    };
    while let Some(block) = blocks.next().map_err(broken)? {
        for relocation in block {
            if relocation.typ != IMAGE_REL_BASED_ABSOLUTE {
                let start = relocation.virtual_address;
                relocated.push(start..start.saturating_add(RELOCATED_LEN));
            }
        }
    }
    Ok(relocated)
}

/// DLLs written byte by byte, laid out as DXMT's `nvapi64.dll` is.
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
pub(crate) mod testing;
#[cfg(test)]
mod tests;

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
//!    `.pdata` lists no function in. The name is found once in the
//!    whole file, or as exactly two places of known kinds and nothing
//!    else: once as the immediate of a `mov r64, imm64` inside a function
//!    in code, which is what GetFullName copies after the full name's
//!    first 16 bytes, and once as the end of the full name, "NVIDIA
//!    GeForce " and the name with its terminator, in data. No code reads
//!    that end, as DXMT f0f9000's build has it, but it is patched too so
//!    the file never names two cards. Any other occurrence is refused.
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
use object::pe::{
    IMAGE_DIRECTORY_ENTRY_EXCEPTION, IMAGE_DIRECTORY_ENTRY_SECURITY, IMAGE_REL_BASED_ABSOLUTE,
    IMAGE_SCN_CNT_CODE, IMAGE_SCN_MEM_DISCARDABLE,
};
use object::read::pe::{DataDirectories, PeFile64, SectionTable};

use crate::identity::{Card, DriverVersion, GpuIdentity, arch};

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
            "it answers as DXMT ships it".to_owned()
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

fn sites(identity: &GpuIdentity) -> Result<[Site; 3], String> {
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
        [architecture, implementation]
            .map(u32::to_le_bytes)
            .concat()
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
            shipped: arch(SHIPPED_ARCHITECTURE, SHIPPED_IMPLEMENTATION),
            identity: arch(identity.architecture, identity.implementation),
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
    for site in sites(identity)? {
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
    }
    let len = site.shipped.len();
    let places = match candidates.as_slice() {
        [one] => vec![*one],
        [] => return Err(format!("its {} is not there", site.what)),
        many if site.is_name && layout.name_kinds(data, many, len) => many.to_vec(),
        many => {
            return Err(format!("its {} is found {} times", site.what, many.len()));
        }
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
    signed: bool,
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
                    discardable: header.characteristics.get(LE) & IMAGE_SCN_MEM_DISCARDABLE != 0,
                    code: header.characteristics.get(LE) & IMAGE_SCN_CNT_CODE != 0,
                }
            })
            .collect();
        let functions = functions(data, &directories, &table, &sections)?;
        let relocated = relocated(data, &directories, &table)?;
        let signed = directories
            .get(IMAGE_DIRECTORY_ENTRY_SECURITY)
            .is_some_and(|directory| directory.size.get(LE) != 0);
        Ok(Layout {
            sections,
            functions,
            relocated,
            signed,
        })
    }

    /// The code holding both versions of the architecture structure: the
    /// functions `.pdata` lists, and the stretches of code it lists none in,
    /// where a leaf function, which needs no unwind entry, lies.
    fn arch_info(&self, data: &[u8]) -> Vec<Range<usize>> {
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
    let file_offset = |rva: u32| {
        sections.iter().find_map(|section| {
            let offset = rva.checked_sub(section.rva)? as usize;
            (offset < section.file.len()).then_some(section.file.start + offset)
        })
    };
    Ok(entries
        .as_chunks::<FUNCTION_ENTRY_LEN>()
        .0
        .iter()
        .filter_map(|entry| {
            let rva = |at: usize| {
                u32::from_le_bytes([entry[at], entry[at + 1], entry[at + 2], entry[at + 3]])
            };
            let start = file_offset(rva(0))?;
            let end = start + rva(4).checked_sub(rva(0))? as usize;
            Some(start..end)
        })
        .collect())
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

//! Raising the limit of Metal's shader cache.
//!
//! Metal keeps each program's compiled shaders in a file of at most 1 GiB
//! and compiles what does not fit again on every launch. It opens that file
//! through one function of another system library, to which it passes the
//! limit. The shim puts its own function in front, which asks for more.
//!
//! Metal reaches the function through a stub: a few instructions that load a
//! pointer and jump to it. [`find_pointer`] finds that pointer by following
//! every call in Metal's code, never by a macOS version or an address, and
//! only when all of them go through it. Anything else is left alone.

#[cfg(test)]
mod tests;

use std::ffi::CStr;

/// Bytes in a MiB.
pub const MIB: u64 = 1 << 20;

/// The limit Metal passes unless it was set lower: 1 GiB.
const METAL_LIMIT: u64 = 1024 * MIB;

/// The most the library asks for: 50 GiB, past the largest size Cuvee
/// offers.
const MOST: u64 = 51_200 * MIB;

/// The function Metal opens its shader cache with, as `dlsym` takes it.
pub const OPEN: &CStr = c"fscache_open_with_key";

/// Metal's install name, by which it is known among the images a process
/// loads.
pub const METAL: &CStr = c"/System/Library/Frameworks/Metal.framework/Versions/A/Metal";

/// A limit for the shader cache, in bytes: above Metal's own and at most
/// 50 GiB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit(u64);

impl Limit {
    /// The largest limit there is.
    pub const LARGEST: Self = Self(MOST);

    /// `bytes` as a limit; `None` when it raises nothing or is too large.
    #[must_use]
    pub fn new(bytes: u64) -> Option<Self> {
        (METAL_LIMIT < bytes && bytes <= MOST).then_some(Self(bytes))
    }

    /// The limit in bytes.
    #[must_use]
    pub fn bytes(self) -> u64 {
        self.0
    }

    /// The limit to ask for where Metal asks for `asked` bytes; `None` when
    /// that stands. Only Metal's own limit is raised, so one lowered through
    /// `MTL_SHADER_CACHE_SIZE` stays as it is.
    #[must_use]
    pub fn instead_of(self, asked: u64) -> Option<u64> {
        (asked == METAL_LIMIT).then_some(self.0)
    }
}

/// The variable CrossOver's Wine sets in each process to the graphics
/// backend it picked for that program, and its value where that is
/// D3DMetal. Wine's own `win32u.so` tells D3DMetal apart by the same test.
pub const BACKEND: &CStr = c"CX_ACTIVE_GRAPHICS_BACKEND";
const D3DMETAL: &[u8] = b"d3dmetal";

/// Wine's Mac driver. Listing the GPUs, it makes the process's first Metal
/// device, which fixes the folder of Metal's shader cache for good; it loads
/// only after the backend is picked and the program named.
const WINEMAC: &[u8] = b"winemac.so";

/// How D3DMetal's folder for Metal's cache ends, by which its format is told
/// from D3DMetal's other strings.
const FOLDER_END: &[u8] = b"/shaders.cache/";

/// The places D3DMetal's format fills, and how many: the user's cache
/// folder first, then the program's name.
const PLACE: &[u8] = b"%s";
const PLACES: usize = 2;

/// Where D3DMetal has Metal keep each program's compiled shaders: the
/// format D3DMetal fills with the user's cache folder, then the program's
/// name. It is read from D3DMetal's own strings, never written here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder(Vec<u8>);

impl Folder {
    /// `format` as a folder; `None` unless it is shaped as D3DMetal's.
    #[must_use]
    pub fn parse(format: &[u8]) -> Option<Self> {
        let percents = format.iter().filter(|&&b| b == b'%').count();
        let shaped = format.starts_with(PLACE)
            && format.ends_with(FOLDER_END)
            && percents == PLACES
            && places(format) == PLACES
            && format.iter().all(u8::is_ascii_graphic);
        shaped.then(|| Self(format.to_vec()))
    }

    /// The format, as read.
    #[must_use]
    pub fn format(&self) -> &[u8] {
        &self.0
    }

    /// The folder for the program named `program`, with `cache` the user's
    /// cache folder; `None` when either would put it elsewhere.
    #[must_use]
    pub fn path(&self, cache: &[u8], program: &[u8]) -> Option<Vec<u8>> {
        let cache = cache.strip_suffix(b"/").unwrap_or(cache);
        let cache_ok = cache.starts_with(b"/") && !cache.contains(&0);
        let program_ok = !matches!(program, b"" | b"." | b"..")
            && !program.contains(&b'/')
            && !program.contains(&0);
        if !cache_ok || !program_ok {
            return None;
        }
        // `parse` let in only a format that starts with the cache folder's
        // place and has the program's further on.
        let rest = self.0.strip_prefix(PLACE)?;
        let at = rest.windows(PLACE.len()).position(|w| w == PLACE)?;
        let (between, after) = (&rest[..at], &rest[at + PLACE.len()..]);
        Some([cache, between, program, after].concat())
    }
}

/// How many times [`PLACE`] stands in `format`.
fn places(format: &[u8]) -> usize {
    format.windows(PLACE.len()).filter(|w| *w == PLACE).count()
}

/// Whether the folder is set as the image whose file is named `image` is
/// added, in a process whose backend variable holds `backend`.
#[must_use]
pub fn sets_folder(image: &[u8], backend: Option<&[u8]>) -> bool {
    is_mac_driver(image) && backend == Some(D3DMETAL)
}

/// Whether the image whose file is named `image` is Wine's Mac driver, the
/// point at which the folder is set or left.
#[must_use]
pub fn is_mac_driver(image: &[u8]) -> bool {
    image == WINEMAC
}

/// The processor whose code is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    X86_64,
    Arm64,
}

/// Why the limit cannot be raised here, as a clause.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Unsupported {
    #[error("Metal did not load")]
    NoMetal,
    #[error("the function that opens the shader cache is missing")]
    NoFunction,
    #[error("Metal's code could not be read")]
    NoCode,
    #[error("no call in Metal's code opens the shader cache through a pointer")]
    NoCall,
    #[error("Metal's code calls the function that opens the shader cache directly")]
    Direct,
    #[error("Metal's code opens the shader cache through more than one pointer")]
    SeveralPointers,
    #[error("the pointer Metal opens the shader cache through cannot be changed")]
    Fixed,
}

/// The longest stub read.
const STUB_LEN: usize = 16;

/// The bytes of a pointer.
const POINTER_LEN: usize = 8;

/// The address of the one pointer through which `text`, Metal's code loaded
/// at `address`, calls the function at `function`. `read` fills its buffer
/// from an address of the process, and answers false when it cannot.
///
/// # Errors
///
/// When no call or not every call goes through one pointer.
pub fn find_pointer(
    code: Code,
    text: &[u8],
    address: u64,
    function: u64,
    read: impl Fn(u64, &mut [u8]) -> bool,
) -> Result<u64, Unsupported> {
    let mut targets = match code {
        Code::X86_64 => x86_64_calls(text, address),
        Code::Arm64 => arm64_calls(text, address),
    };
    if targets.contains(&function) {
        return Err(Unsupported::Direct);
    }
    let own = address..address.saturating_add(text.len() as u64);
    targets.retain(|target| !own.contains(target));
    targets.sort_unstable();
    targets.dedup();
    let mut found = None;
    for target in targets {
        let mut stub = [0; STUB_LEN];
        if !read(target, &mut stub) {
            continue;
        }
        let pointer = match code {
            Code::X86_64 => x86_64_stub(target, &stub),
            Code::Arm64 => arm64_stub(target, &stub),
        };
        // A pointer is changed in one write, which takes an aligned one.
        let Some(pointer) = pointer.filter(|p| p % POINTER_LEN as u64 == 0) else {
            continue;
        };
        let mut value = [0; POINTER_LEN];
        if !read(pointer, &mut value) || u64::from_le_bytes(value) != function {
            continue;
        }
        match found {
            Some(other) if other != pointer => return Err(Unsupported::SeveralPointers),
            _ => found = Some(pointer),
        }
    }
    found.ok_or(Unsupported::NoCall)
}

/// `call rel32` and `jmp rel32`.
const X86_64_CALLS: [u8; 2] = [0xe8, 0xe9];

/// The bytes of either: the opcode and a 32-bit displacement.
const X86_64_CALL_LEN: usize = 5;

/// Where every call and jump in `text`, loaded at `address`, goes. An x86
/// instruction may start at any byte, so bytes inside others are read as
/// calls too; those lead to no stub that reaches the function.
fn x86_64_calls(text: &[u8], address: u64) -> Vec<u64> {
    text.windows(X86_64_CALL_LEN)
        .zip(address..)
        .filter_map(|(bytes, at)| match bytes {
            [opcode, a, b, c, d] if X86_64_CALLS.contains(opcode) => {
                Some(relative(at, X86_64_CALL_LEN, [*a, *b, *c, *d]))
            }
            _ => None,
        })
        .collect()
}

/// `jmp [rip + disp32]`'s opcode.
const X86_64_JUMP: [u8; 2] = [0xff, 0x25];

/// The bytes of the jump: its opcode and the displacement.
const X86_64_JUMP_LEN: usize = 6;

/// The pointer the x86_64 stub at `at` jumps through; `None` when the bytes
/// are no stub.
fn x86_64_stub(at: u64, stub: &[u8; STUB_LEN]) -> Option<u64> {
    let [a, b, c, d, ..] = stub.strip_prefix(&X86_64_JUMP)? else {
        return None;
    };
    Some(relative(at, X86_64_JUMP_LEN, [*a, *b, *c, *d]))
}

/// What the 32-bit `displacement` that ends an instruction of `len` bytes at
/// `at` refers to.
fn relative(at: u64, len: usize, displacement: [u8; 4]) -> u64 {
    at.wrapping_add(len as u64)
        .wrapping_add_signed(i32::from_le_bytes(displacement).into())
}

/// The bytes of an arm64 instruction.
const ARM64_LEN: usize = 4;

/// `b` and `bl`: their opcode, without the bit that tells them apart, and
/// the bits it takes. The other 26 are the distance in instructions.
const ARM64_BRANCH: (u32, u32) = (0x1400_0000, 0x7c00_0000);
const ARM64_BRANCH_BITS: u32 = 26;

/// Where every call and jump in `text`, loaded at `address`, goes.
fn arm64_calls(text: &[u8], address: u64) -> Vec<u64> {
    words(text)
        .zip((address..).step_by(ARM64_LEN))
        .filter(|(word, _)| is(*word, ARM64_BRANCH))
        .map(|(word, at)| {
            let distance = signed(word, ARM64_BRANCH_BITS) * ARM64_LEN as i64;
            at.wrapping_add_signed(distance)
        })
        .collect()
}

/// Instructions of a stub, each with the bits its opcode takes:
/// `adrp xD, page`; `add xD, xN, #imm12`; `ldr xT, [xN, #imm12 * 8]`.
const ADRP: (u32, u32) = (0x9000_0000, 0x9f00_0000);
const ADD: (u32, u32) = (0x9100_0000, 0xffc0_0000);
const LDR: (u32, u32) = (0xf940_0000, 0xffc0_0000);
/// `br xN`, and `braa xN, xM`, which checks the pointer's signature where
/// the process has them on.
const BR: (u32, u32) = (0xd61f_0000, 0xffff_fc1f);
const BRAA: (u32, u32) = (0xd71f_0800, 0xffff_fc00);

/// An `adrp`'s page is 4 KiB whatever the kernel's pages are.
const ADRP_PAGE: u64 = 0x1000;

/// The pointer the arm64 stub at `at` jumps through; `None` when the bytes
/// are no stub. It is `adrp`, `ldr` and a jump, with an `add` before the
/// `ldr` where the pointer is signed, each on the register before it.
fn arm64_stub(at: u64, stub: &[u8; STUB_LEN]) -> Option<u64> {
    let mut code = words(stub);
    let adrp = code.next().filter(|w| is(*w, ADRP))?;
    let page = (at & !(ADRP_PAGE - 1)).wrapping_add_signed(adrp_pages(adrp) * ADRP_PAGE as i64);
    let mut register = target_register(adrp);
    let mut next = code.next()?;
    let mut offset = 0;
    if is(next, ADD) && source_register(next) == register {
        offset = imm12(next);
        register = target_register(next);
        next = code.next()?;
    }
    if !is(next, LDR) || source_register(next) != register {
        return None;
    }
    offset += imm12(next) * POINTER_LEN as u64;
    let jump = code.next()?;
    let jumps = is(jump, BR) || is(jump, BRAA);
    (jumps && source_register(jump) == target_register(next)).then(|| page.wrapping_add(offset))
}

/// The instructions in `code`.
fn words(code: &[u8]) -> impl Iterator<Item = u32> {
    let (words, _) = code.as_chunks::<ARM64_LEN>();
    words.iter().map(|word| u32::from_le_bytes(*word))
}

/// Whether `word` is the instruction `(opcode, mask)`.
fn is(word: u32, (opcode, mask): (u32, u32)) -> bool {
    word & mask == opcode
}

/// The low `bits` of `value`, as a signed number.
fn signed(value: u32, bits: u32) -> i64 {
    let unused = u32::BITS - bits;
    i64::from(((value << unused) as i32) >> unused)
}

/// How many pages away `adrp` points: 19 bits at bit 5, then two at bit 29.
fn adrp_pages(word: u32) -> i64 {
    const LOW: u32 = 2;
    const HIGH: u32 = 19;
    let high = word >> 5 & ((1 << HIGH) - 1);
    let low = word >> 29 & ((1 << LOW) - 1);
    signed((high << LOW) + low, HIGH + LOW)
}

/// The 12-bit offset at bit 10.
fn imm12(word: u32) -> u64 {
    u64::from(word >> 10 & 0xfff)
}

/// The register an instruction writes, in its low five bits.
fn target_register(word: u32) -> u32 {
    word & 0x1f
}

/// The register an instruction reads, at bit 5.
fn source_register(word: u32) -> u32 {
    word >> 5 & 0x1f
}

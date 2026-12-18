//! The places in CrossOver's `winegstreamer.dll` the switch changes, in
//! each build of it read so far.
//!
//! All are in Wine's `dlls/winegstreamer/video_decoder.c`, the code of the
//! H.264 decoder and the DLL's other video decoders, in three blocks:
//!
//! - `transform_GetOutputAvailableType` skips NV12 when the host is macOS.
//!   The jump that leaves the skip out on other hosts is taken always.
//! - `transform_ProcessMessage` stores the Direct3D manager a player hands
//!   over. The call that stores it becomes the answer `E_NOTIMPL`, and the
//!   failure check after the call, left as it is, returns that answer.
//! - The decoder's creation sets `MF_SA_D3D_AWARE` and
//!   `MF_SA_D3D11_AWARE` to 1. Both become 0.
//!
//! Each block is kept as its bytes, with those a rebuild moves (the
//! displacements of calls and jumps, and the addresses of data) free. A
//! site is found by the rest of its block, exactly once in `.text`. Every
//! form keeps the site's length, so no code moves.
//!
//! In the i386 builds the attributes around the two are set to 0 by the
//! same code the changed ones then have. Their block starts at the call
//! that makes the attributes, which tells the two apart by their place.
//!
//! The arm64 build is ARM64X: its `.text` holds the decoder twice, once as
//! arm64 code for arm64 programs and once as ARM64EC code for x64 programs
//! in an Arm bottle. The two copies are compiled differently, so each has
//! its own blocks, and each block is found once. An arm64 instruction
//! keeps its offsets in bits that share bytes with its opcode, so these
//! blocks are words masked by bit ([`Pattern::arm64`]). A changed word
//! keeps its length, as on x86, but a branch cannot be retargeted without
//! its offset, so the NV12 check changes the call before the branch:
//! `strcmp(sysname, "Darwin")` answers 1, as on any host but macOS, and
//! `cbnz w0` takes the path other hosts take, the one a type other than
//! NV12 takes too. The manager's call answers `E_NOTIMPL`, and `tbnz` on
//! its sign returns it at once, as when the allocator turns the manager
//! down: nothing after reads what the call would have done, and that path
//! frees nothing. In the ARM64EC code the check of the call's target still
//! runs before the changed words.

use std::ops::Range;

use crate::patch::{Locator, Site};
use crate::pattern::{ANY, Pattern};

/// The section the DLL keeps its code in.
pub(crate) const SECTION: &str = ".text";

/// `jmp` with an 8-bit displacement, in place of a `jne` with one.
const JMP_SHORT: u8 = 0xeb;
/// `mov eax, E_NOTIMPL` (0x80004001), which Media Foundation has a decoder
/// answer when it does not take a Direct3D manager.
const MOV_EAX_E_NOTIMPL: [u8; 5] = [0xb8, 0x01, 0x40, 0x00, 0x80];
/// The one-byte `nop` the rest of the replaced call becomes.
const NOP: u8 = 0x90;
/// What a Direct3D attribute is set to: the decoder does not take it.
const NOT_AWARE: u8 = 0;

/// The label of each site, as a report names it.
const NV12: &str = "the NV12 check";
const MANAGER: &str = "the Direct3D manager";
const D3D9: &str = "the Direct3D 9 attribute";
const D3D11: &str = "the Direct3D 11 attribute";
const NV12_ARM64: &str = "the NV12 check in the arm64 code";
const MANAGER_ARM64: &str = "the Direct3D manager in the arm64 code";
const D3D9_ARM64: &str = "the Direct3D 9 attribute in the arm64 code";
const D3D11_ARM64: &str = "the Direct3D 11 attribute in the arm64 code";
const NV12_ARM64EC: &str = "the NV12 check in the ARM64EC code";
const MANAGER_ARM64EC: &str = "the Direct3D manager in the ARM64EC code";
const D3D9_ARM64EC: &str = "the Direct3D 9 attribute in the ARM64EC code";
const D3D11_ARM64EC: &str = "the Direct3D 11 attribute in the ARM64EC code";

/// `mov w0, #1`: what `strcmp(sysname, "Darwin")` answers when the host
/// is not macOS, in place of the call.
const MOV_W0_1: u32 = 0x5280_0020;
/// `movz w0, #0x4001` and `movk w0, #0x8000, lsl #16`: `E_NOTIMPL`
/// (0x80004001) in w0, in place of the two words that make the call.
const MOV_W0_E_NOTIMPL: [u32; 2] = [0x5288_0020, 0x72b0_0000];
/// `mov w2, wzr`: the attribute's value 0, set as the compiler sets the
/// attributes around it.
const MOV_W2_WZR: u32 = 0x2a1f_03e2;

/// The bits an arm64 word must keep. Every bit:
const WHOLE: u32 = u32::MAX;
/// `adrp`: its opcode and register; the page it names is the build's.
const ADRP: u32 = 0x9f00_001f;
/// An `add` or `ldr` of an offset into a page an `adrp` named: all but the
/// offset.
const PAGE_OFFSET: u32 = 0xffc0_03ff;
/// `bl` or `b`: the opcode; the offset is the build's.
const BRANCH: u32 = 0xfc00_0000;
/// `b.cond`, `cbz` or `cbnz`: opcode and condition or register, not the
/// offset.
const COND_BRANCH: u32 = 0xff00_001f;
/// `tbz` or `tbnz`: opcode, bit and register, not the offset.
const TEST_BRANCH: u32 = 0xfff8_001f;

const fn whole(word: u32) -> (u32, u32) {
    (word, WHOLE)
}
const fn adrp(word: u32) -> (u32, u32) {
    (word, ADRP)
}
const fn page_offset(word: u32) -> (u32, u32) {
    (word, PAGE_OFFSET)
}
const fn branch(word: u32) -> (u32, u32) {
    (word, BRANCH)
}
const fn cond_branch(word: u32) -> (u32, u32) {
    (word, COND_BRANCH)
}
const fn test_branch(word: u32) -> (u32, u32) {
    (word, TEST_BRANCH)
}

/// A block of code and the places in it that change.
pub(crate) struct Block {
    pub code: &'static [u16],
    pub places: &'static [Place],
}

/// A place in a [`Block`]: where in its code, and what it becomes.
pub(crate) struct Place {
    label: &'static str,
    pub at: Range<usize>,
    change: Change,
}

/// What the bytes of a [`Place`] become.
enum Change {
    /// The one byte given.
    Byte(u8),
    /// The answer `E_NOTIMPL`, and `nop`s up to the place's end.
    NotImplemented,
}

impl Place {
    fn patched(&self) -> Vec<u8> {
        match self.change {
            Change::Byte(byte) => vec![byte],
            Change::NotImplemented => {
                let mut code = MOV_EAX_E_NOTIMPL.to_vec();
                code.resize(self.at.len(), NOP);
                code
            }
        }
    }
}

impl Block {
    /// The block's sites, each found by the code around it with the
    /// block's other places free, since those change too.
    fn sites(&self) -> impl Iterator<Item = Site> + '_ {
        let places = self
            .places
            .iter()
            .map(|p| (p.label, p.at.clone(), p.patched()));
        sites_of(self.code, places, |_| ANY, Pattern::shape)
    }
}

/// The sites of a block of `code`, in units of a byte or a word: one per
/// place, each `(label, where in the code, what it becomes)`, found by the
/// code around it with the other places `freed`, since those change too.
fn sites_of<T: Copy>(
    code: &[T],
    places: impl Iterator<Item = (&'static str, Range<usize>, Vec<u8>)> + Clone,
    freed: fn(T) -> T,
    pattern: fn(&[T]) -> Pattern,
) -> impl Iterator<Item = Site> {
    let all: Vec<Range<usize>> = places.clone().map(|(_, at, _)| at).collect();
    let code = code.to_vec();
    places.map(move |(label, at, patched)| {
        let code: Vec<T> = code
            .iter()
            .enumerate()
            .map(|(i, &unit)| {
                let other = all.iter().any(|p| *p != at && p.contains(&i));
                if other { freed(unit) } else { unit }
            })
            .collect();
        let (before, rest) = code.split_at(at.start);
        let (original, after) = rest.split_at(at.len());
        Site::new(
            label,
            Locator::DllContext {
                section: SECTION,
                before: pattern(before),
                after: pattern(after),
            },
            pattern(original),
            patched,
            Vec::new(),
        )
    })
}

/// One build's three blocks: the NV12 check, the manager and the
/// attributes.
pub(crate) type Build = [Block; 3];

const fn nv12(at: usize) -> Place {
    Place {
        label: NV12,
        at: at..at + 1,
        change: Change::Byte(JMP_SHORT),
    }
}

const fn manager(at: Range<usize>) -> Place {
    Place {
        label: MANAGER,
        at,
        change: Change::NotImplemented,
    }
}

const fn attribute(label: &'static str, at: usize) -> Place {
    Place {
        label,
        at: at..at + 1,
        change: Change::Byte(NOT_AWARE),
    }
}

/// CrossOver Preview 27.0.0.41428, x86_64.
#[rustfmt::skip]
pub(crate) const X86_64_27: Build = [
    Block {
        code: &[
            0xff, 0x15, ANY, ANY, ANY, ANY,       // call [strcmp]
            0x85, 0xc0,                           // test eax, eax
            0x75, ANY,                            // jne: not macOS
            0x48, 0x8b, 0x47, 0x58,               // mov rax, [rdi+58h]: the types
            0x89, 0xd9,                           // mov ecx, ebx
            0x48, 0x8b, 0x04, 0xc8,               // mov rax, [rax+rcx*8]
        ],
        places: &[nv12(8)],
    },
    Block {
        code: &[
            0x81, 0xfb, 0x03, 0x00, 0x00, 0x10,   // cmp ebx, START_OF_STREAM
            0x0f, 0x84, ANY, ANY, ANY, ANY,       // je
            0x83, 0xfb, 0x02,                     // cmp ebx, SET_D3D_MANAGER
            0x75, ANY,                            // jne
            0x48, 0x8b, 0x8e, 0xd0, 0, 0, 0,      // mov rcx, [rsi+d0h]
            0x48, 0x8b, 0x01,                     // mov rax, [rcx]
            0x48, 0x89, 0xfa,                     // mov rdx, rdi
            0xff, 0x50, 0x18,                     // call [rax+18h]: SetD3DManager
            0x85, 0xc0,                           // test eax, eax
            0x0f, 0x88, ANY, ANY, ANY, ANY,       // js: return it
            0x48, 0x8b, 0x8e, 0xd0, 0, 0, 0,      // mov rcx, [rsi+d0h]
            0x48, 0x8b, 0x01,                     // mov rax, [rcx]
            0xff, 0x50, 0x20,                     // call [rax+20h]
        ],
        places: &[manager(17..33)],
    },
    Block {
        code: &[
            0x48, 0x8b, 0x0b,                     // mov rcx, [rbx]
            0x48, 0x8b, 0x01,                     // mov rax, [rcx]
            0x48, 0x8b, 0x15, ANY, ANY, ANY, ANY, // mov rdx, [MF_SA_D3D_AWARE]
            0x41, 0xb8, 1, 0, 0, 0,               // mov r8d, 1
            0xff, 0x90, 0xa8, 0, 0, 0,            // call [rax+a8h]: SetUINT32
            0x85, 0xc0,                           // test eax, eax
            0x0f, 0x88, ANY, ANY, ANY, ANY,       // js
            0x48, 0x8b, 0x0b,                     // mov rcx, [rbx]
            0x48, 0x8b, 0x01,                     // mov rax, [rcx]
            0x48, 0x8b, 0x15, ANY, ANY, ANY, ANY, // mov rdx, [MF_SA_D3D11_AWARE]
            0x41, 0xb8, 1, 0, 0, 0,               // mov r8d, 1
            0xff, 0x90, 0xa8, 0, 0, 0,            // call [rax+a8h]: SetUINT32
            0x85, 0xc0,                           // test eax, eax
            0x0f, 0x88, ANY, ANY, ANY, ANY,       // js
            0x48, 0x8b, 0x0b,                     // mov rcx, [rbx]
            0x48, 0x8b, 0x01,                     // mov rax, [rcx]
            0x48, 0x8b, 0x15, ANY, ANY, ANY, ANY, // mov rdx, [the next one]
            0x45, 0x31, 0xc0,                     // xor r8d, r8d
        ],
        places: &[attribute(D3D9, 15), attribute(D3D11, 48)],
    },
];

/// CrossOver 26.3.0.39832, x86_64. Its video processor sets
/// both attributes too, in the other order and from another register.
#[rustfmt::skip]
pub(crate) const X86_64_26: Build = [
    Block {
        code: &[
            0xff, 0x15, ANY, ANY, ANY, ANY,       // call [strcmp]
            0x89, 0xc2,                           // mov edx, eax
            0x89, 0xf0,                           // mov eax, esi
            0x85, 0xd2,                           // test edx, edx
            0x48, 0x8b, 0x53, 0x58,               // mov rdx, [rbx+58h]: the types
            0x48, 0x8b, 0x14, 0xc2,               // mov rdx, [rdx+rax*8]
            0x75, ANY,                            // jne: not macOS
            0x48, 0x8b, 0x05, ANY, ANY, ANY, ANY, // mov rax, [MFVideoFormat_NV12]
            0x48, 0x39, 0x02,                     // cmp [rdx], rax
        ],
        places: &[nv12(20)],
    },
    Block {
        code: &[
            0x83, 0xfb, 0x02,                     // cmp ebx, SET_D3D_MANAGER
            0x0f, 0x85, ANY, ANY, ANY, ANY,       // jne
            0x48, 0x8b, 0x8e, 0xd0, 0, 0, 0,      // mov rcx, [rsi+d0h]
            0x48, 0x89, 0xfa,                     // mov rdx, rdi
            0x48, 0x8b, 0x01,                     // mov rax, [rcx]
            0xff, 0x50, 0x18,                     // call [rax+18h]: SetD3DManager
            0x85, 0xc0,                           // test eax, eax
            0x0f, 0x88, ANY, ANY, ANY, ANY,       // js: return it
            0x48, 0x8b, 0x8e, 0xd0, 0, 0, 0,      // mov rcx, [rsi+d0h]
            0x48, 0x8b, 0x01,                     // mov rax, [rcx]
            0xff, 0x50, 0x20,                     // call [rax+20h]
        ],
        places: &[manager(9..25)],
    },
    Block {
        code: &[
            0x48, 0x8b, 0x4b, 0x38,               // mov rcx, [rbx+38h]
            0x41, 0xb8, 1, 0, 0, 0,               // mov r8d, 1
            0x48, 0x8d, 0x15, ANY, ANY, ANY, ANY, // lea rdx, MF_SA_D3D_AWARE
            0x48, 0x8b, 0x01,                     // mov rax, [rcx]
            0xff, 0x90, 0xa8, 0, 0, 0,            // call [rax+a8h]: SetUINT32
            0x85, 0xc0,                           // test eax, eax
            0x89, 0xc6,                           // mov esi, eax
            0x0f, 0x88, ANY, ANY, ANY, ANY,       // js
            0x48, 0x8b, 0x4b, 0x38,               // mov rcx, [rbx+38h]
            0x41, 0xb8, 1, 0, 0, 0,               // mov r8d, 1
            0x48, 0x8d, 0x15, ANY, ANY, ANY, ANY, // lea rdx, MF_SA_D3D11_AWARE
            0x48, 0x8b, 0x01,                     // mov rax, [rcx]
            0xff, 0x90, 0xa8, 0, 0, 0,            // call [rax+a8h]: SetUINT32
            0x85, 0xc0,                           // test eax, eax
            0x89, 0xc6,                           // mov esi, eax
            0x0f, 0x88, ANY, ANY, ANY, ANY,       // js
            0x48, 0x8b, 0x4b, 0x38,               // mov rcx, [rbx+38h]
            0x48, 0x8d, 0x15, ANY, ANY, ANY, ANY, // lea rdx, the next one
            0x45, 0x31, 0xc0,                     // xor r8d, r8d
        ],
        places: &[attribute(D3D9, 6), attribute(D3D11, 42)],
    },
];

/// CrossOver Preview 27.0.0.41428, i386.
#[rustfmt::skip]
pub(crate) const I386_27: Build = [
    Block {
        code: &[
            0xff, 0x15, ANY, ANY, ANY, ANY,       // call [strcmp]
            0x83, 0xc4, 0x08,                     // add esp, 8
            0x85, 0xc0,                           // test eax, eax
            0x75, ANY,                            // jne: not macOS
            0x8b, 0x46, 0x2c,                     // mov eax, [esi+2ch]: the types
            0x8b, 0x04, 0x98,                     // mov eax, [eax+ebx*4]
        ],
        places: &[nv12(11)],
    },
    Block {
        code: &[
            0x81, 0xfb, 0x03, 0x00, 0x00, 0x10,   // cmp ebx, START_OF_STREAM
            0x74, ANY,                            // je
            0x83, 0xfb, 0x02,                     // cmp ebx, SET_D3D_MANAGER
            0x75, ANY,                            // jne
            0x8b, 0x86, 0x98, 0, 0, 0,            // mov eax, [esi+98h]
            0x8b, 0x08,                           // mov ecx, [eax]
            0x57, 0x50,                           // push edi; push eax
            0xff, 0x51, 0x0c,                     // call [ecx+0ch]: pops both
            0x85, 0xc0,                           // test eax, eax
            0x0f, 0x88, ANY, ANY, ANY, ANY,       // js: return it
            0x8b, 0x86, 0x98, 0, 0, 0,            // mov eax, [esi+98h]
            0x8b, 0x08,                           // mov ecx, [eax]
            0x50,                                 // push eax
            0xff, 0x51, 0x10,                     // call [ecx+10h]
        ],
        places: &[manager(13..26)],
    },
    Block {
        code: &[
            0x6a, 0x10,                           // push 16
            0x53,                                 // push ebx
            0xe8, ANY, ANY, ANY, ANY,             // call MFCreateAttributes
            0x85, 0xc0,                           // test eax, eax
            0x0f, 0x88, ANY, ANY, ANY, ANY,       // js
            0x8b, 0x03,                           // mov eax, [ebx]
            0x8b, 0x08,                           // mov ecx, [eax]
            0x6a, 0,                              // push 0
            0x68, ANY, ANY, ANY, ANY,             // push MF_LOW_LATENCY
            0x50,                                 // push eax
            0xff, 0x51, 0x54,                     // call [ecx+54h]: SetUINT32
            0x85, 0xc0,                           // test eax, eax
            0x0f, 0x88, ANY, ANY, ANY, ANY,       // js
            0x8b, 0x03,                           // mov eax, [ebx]
            0x8b, 0x08,                           // mov ecx, [eax]
            0x6a, 1,                              // push 1
            0x68, ANY, ANY, ANY, ANY,             // push MF_SA_D3D_AWARE
            0x50,                                 // push eax
            0xff, 0x51, 0x54,                     // call [ecx+54h]: SetUINT32
            0x85, 0xc0,                           // test eax, eax
            0x0f, 0x88, ANY, ANY, ANY, ANY,       // js
            0x8b, 0x03,                           // mov eax, [ebx]
            0x8b, 0x08,                           // mov ecx, [eax]
            0x6a, 1,                              // push 1
            0x68, ANY, ANY, ANY, ANY,             // push MF_SA_D3D11_AWARE
            0x50,                                 // push eax
            0xff, 0x51, 0x54,                     // call [ecx+54h]: SetUINT32
            0x85, 0xc0,                           // test eax, eax
            0x0f, 0x88, ANY, ANY, ANY, ANY,       // js
            0x8b, 0x03,                           // mov eax, [ebx]
            0x8b, 0x08,                           // mov ecx, [eax]
            0x6a, 0,                              // push 0
        ],
        places: &[attribute(D3D9, 44), attribute(D3D11, 67)],
    },
];

/// CrossOver 26.3.0.39832, i386. Its video processor sets both
/// attributes too, in the other order and from another register.
#[rustfmt::skip]
pub(crate) const I386_26: Build = [
    Block {
        code: &[
            0xff, 0x15, ANY, ANY, ANY, ANY,       // call [strcmp]
            0x8d, 0x0c, 0x9d, 0, 0, 0, 0,         // lea ecx, [ebx*4]
            0x85, 0xc0,                           // test eax, eax
            0x8b, 0x46, 0x2c,                     // mov eax, [esi+2ch]: the types
            0x8b, 0x04, 0x98,                     // mov eax, [eax+ebx*4]
            0x75, ANY,                            // jne: not macOS
            0x8b, 0x15, ANY, ANY, ANY, ANY,       // mov edx, [MFVideoFormat_NV12]
            0x39, 0x10,                           // cmp [eax], edx
        ],
        places: &[nv12(21)],
    },
    Block {
        code: &[
            0x83, 0xfb, 0x02,                     // cmp ebx, SET_D3D_MANAGER
            0x0f, 0x85, ANY, ANY, ANY, ANY,       // jne
            0x8b, 0x86, 0x94, 0, 0, 0,            // mov eax, [esi+94h]
            0x8b, 0x4d, 0x10,                     // mov ecx, [ebp+10h]
            0x8b, 0x10,                           // mov edx, [eax]
            0x89, 0x04, 0x24,                     // mov [esp], eax
            0x89, 0x4c, 0x24, 0x04,               // mov [esp+4], ecx
            0xff, 0x52, 0x0c,                     // call [edx+0ch]: pops 8 bytes,
            0x83, 0xec, 0x08,                     // sub esp, 8: taken again
            0x85, 0xc0,                           // test eax, eax
            0x0f, 0x88, ANY, ANY, ANY, ANY,       // js: return it
            0x8b, 0x86, 0x94, 0, 0, 0,            // mov eax, [esi+94h]
            0x8b, 0x10,                           // mov edx, [eax]
            0x89, 0x04, 0x24,                     // mov [esp], eax
            0xff, 0x52, 0x10,                     // call [edx+10h]
        ],
        places: &[manager(9..33)],
    },
    Block {
        code: &[
            0xe8, ANY, ANY, ANY, ANY,             // call MFCreateAttributes
            0x83, 0xec, 0x08,                     // sub esp, 8
            0x85, 0xc0,                           // test eax, eax
            0x89, 0xc6,                           // mov esi, eax
            0x0f, 0x88, ANY, ANY, ANY, ANY,       // js
            0x8b, 0x43, 0x1c,                     // mov eax, [ebx+1ch]
            0x8b, 0x08,                           // mov ecx, [eax]
            0xc7, 0x44, 0x24, 0x08, 0, 0, 0, 0,   // mov [esp+8], 0
            0xc7, 0x44, 0x24, 0x04,               // mov [esp+4],
            ANY, ANY, ANY, ANY,                   //     MF_LOW_LATENCY
            0x89, 0x04, 0x24,                     // mov [esp], eax
            0xff, 0x51, 0x54,                     // call [ecx+54h]: SetUINT32
            0x83, 0xec, 0x0c,                     // sub esp, 0ch
            0x85, 0xc0,                           // test eax, eax
            0x89, 0xc6,                           // mov esi, eax
            0x0f, 0x88, ANY, ANY, ANY, ANY,       // js
            0x8b, 0x43, 0x1c,                     // mov eax, [ebx+1ch]
            0x8b, 0x08,                           // mov ecx, [eax]
            0xc7, 0x44, 0x24, 0x08, 1, 0, 0, 0,   // mov [esp+8], 1
            0xc7, 0x44, 0x24, 0x04,               // mov [esp+4],
            ANY, ANY, ANY, ANY,                   //     MF_SA_D3D_AWARE
            0x89, 0x04, 0x24,                     // mov [esp], eax
            0xff, 0x51, 0x54,                     // call [ecx+54h]: SetUINT32
            0x83, 0xec, 0x0c,                     // sub esp, 0ch
            0x85, 0xc0,                           // test eax, eax
            0x89, 0xc6,                           // mov esi, eax
            0x0f, 0x88, ANY, ANY, ANY, ANY,       // js
            0x8b, 0x43, 0x1c,                     // mov eax, [ebx+1ch]
            0x8b, 0x08,                           // mov ecx, [eax]
            0xc7, 0x44, 0x24, 0x08, 1, 0, 0, 0,   // mov [esp+8], 1
            0xc7, 0x44, 0x24, 0x04,               // mov [esp+4],
            ANY, ANY, ANY, ANY,                   //     MF_SA_D3D11_AWARE
            0x89, 0x04, 0x24,                     // mov [esp], eax
            0xff, 0x51, 0x54,                     // call [ecx+54h]: SetUINT32
            0x83, 0xec, 0x0c,                     // sub esp, 0ch
            0x85, 0xc0,                           // test eax, eax
            0x89, 0xc6,                           // mov esi, eax
            0x0f, 0x88, ANY, ANY, ANY, ANY,       // js
            0x8b, 0x43, 0x1c,                     // mov eax, [ebx+1ch]
            0x8b, 0x08,                           // mov ecx, [eax]
            0xc7, 0x44, 0x24, 0x08, 0, 0, 0, 0,   // mov [esp+8], 0
        ],
        places: &[attribute(D3D9, 67), attribute(D3D11, 107)],
    },
];

/// A block of arm64 code, as words and the bits of each that must hold,
/// and the places in it that change.
pub(crate) struct Arm64Block {
    pub code: &'static [(u32, u32)],
    pub places: &'static [Arm64Place],
}

/// A place in an [`Arm64Block`]: which words, and the words they become.
pub(crate) struct Arm64Place {
    label: &'static str,
    pub at: Range<usize>,
    pub words: &'static [u32],
}

const fn arm64_place(label: &'static str, at: Range<usize>, words: &'static [u32]) -> Arm64Place {
    Arm64Place { label, at, words }
}

impl Arm64Block {
    /// As [`Block::sites`], by word.
    fn sites(&self) -> impl Iterator<Item = Site> + '_ {
        let places = self.places.iter().map(|p| {
            let patched = p.words.iter().flat_map(|w| w.to_le_bytes()).collect();
            (p.label, p.at.clone(), patched)
        });
        sites_of(self.code, places, |(word, _)| (word, 0), Pattern::arm64)
    }
}

/// The arm64 build's blocks: the NV12 check, the manager and the
/// attributes, in its arm64 code and again in its ARM64EC code.
pub(crate) type Arm64Build = [Arm64Block; 6];

/// CrossOver Preview 27.0.0.41428, arm64 (ARM64X).
#[rustfmt::skip]
pub(crate) const ARM64_27: Arm64Build = [
    // The arm64 code.
    Arm64Block {
        code: &[
            adrp(0xb000_03c8),        // adrp x8
            whole(0xf940_17e0),       // ldr x0, [sp, #0x28]
            adrp(0xf000_0421),        // adrp x1
            page_offset(0x9135_c021), // add x1, x1, #0xd70
            page_offset(0xf940_6d08), // ldr x8, [x8, #0xd8]
            whole(0xd63f_0100),       // blr x8: strcmp(sysname, "Darwin")
            cond_branch(0x3500_0340), // cbnz w0: not macOS, to where not NV12 goes
            whole(0xf940_2ea8),       // ldr x8, [x21, #0x58]: the types
            adrp(0xf000_03e9),        // adrp x9
            page_offset(0x9136_4129), // add x9, x9, #0xd90
            whole(0xa940_252a),       // ldp x10, x9, [x9]
            whole(0xf874_5908),       // ldr x8, [x8, w20, uxtw #3]
            whole(0xa940_210b),       // ldp x11, x8, [x8]
            whole(0xeb0a_017f),       // cmp x11, x10
            whole(0xfa49_0100),       // ccmp x8, x9, #0x0, eq
            cond_branch(0x5400_0221), // b.ne: not NV12
        ],
        places: &[
            arm64_place(NV12_ARM64, 5..6, &[MOV_W0_1]),
        ],
    },
    Arm64Block {
        code: &[
            whole(0x5280_0068),       // mov w8, #0x3
            whole(0x72a2_0008),       // movk w8, #0x1000, lsl #16: START_OF_STREAM
            whole(0x6b08_02bf),       // cmp w21, w8
            cond_branch(0x5400_04c0), // b.eq
            whole(0x7100_0abf),       // cmp w21, #0x2: SET_D3D_MANAGER
            cond_branch(0x5400_0221), // b.ne
            whole(0xf940_6a60),       // ldr x0, [x19, #0xd0]
            whole(0xaa14_03e1),       // mov x1, x20
            whole(0xf940_0008),       // ldr x8, [x0]
            whole(0xf940_0d08),       // ldr x8, [x8, #0x18]: SetD3DManager
            whole(0xd63f_0100),       // blr x8
            test_branch(0x37f8_04e0), // tbnz w0, #0x1f: failed: return w0
            whole(0xf940_6a60),       // ldr x0, [x19, #0xd0]
            whole(0xf940_0008),       // ldr x8, [x0]
            whole(0xf940_1108),       // ldr x8, [x8, #0x20]
            whole(0xd63f_0100),       // blr x8
        ],
        places: &[
            arm64_place(MANAGER_ARM64, 9..11, &MOV_W0_E_NOTIMPL),
        ],
    },
    Arm64Block {
        code: &[
            whole(0x9100_e260),       // add x0, x19, #0x38
            whole(0x5280_0201),       // mov w1, #0x10
            branch(0x9400_68fb),      // bl: MFCreateAttributes
            test_branch(0x37f8_0860), // tbnz w0, #0x1f
            whole(0xf843_8260),       // ldur x0, [x19, #0x38]
            adrp(0xb000_0401),        // adrp x1
            page_offset(0x9133_c021), // add x1, x1, #0xcf0
            whole(0x2a1f_03e2),       // mov w2, wzr
            whole(0xf940_0008),       // ldr x8, [x0]
            whole(0xf940_5508),       // ldr x8, [x8, #0xa8]
            whole(0xd63f_0100),       // blr x8
            test_branch(0x37f8_0760), // tbnz w0, #0x1f
            whole(0xf843_8260),       // ldur x0, [x19, #0x38]
            adrp(0xf000_03e1),        // adrp x1
            page_offset(0x911d_c021), // add x1, x1, #0x770: MF_SA_D3D_AWARE
            whole(0x5280_0022),       // mov w2, #0x1
            whole(0xf940_0008),       // ldr x8, [x0]
            whole(0xf940_5508),       // ldr x8, [x8, #0xa8]
            whole(0xd63f_0100),       // blr x8: SetUINT32
            test_branch(0x37f8_0660), // tbnz w0, #0x1f
            whole(0xf843_8260),       // ldur x0, [x19, #0x38]
            adrp(0xf000_03e1),        // adrp x1
            page_offset(0x911e_4021), // add x1, x1, #0x790: MF_SA_D3D11_AWARE
            whole(0x5280_0022),       // mov w2, #0x1
            whole(0xf940_0008),       // ldr x8, [x0]
            whole(0xf940_5508),       // ldr x8, [x8, #0xa8]
            whole(0xd63f_0100),       // blr x8
            test_branch(0x37f8_0560), // tbnz w0, #0x1f
            whole(0xf843_8260),       // ldur x0, [x19, #0x38]
            adrp(0xf000_03e1),        // adrp x1
            page_offset(0x9122_8021), // add x1, x1, #0x8a0
            whole(0x2a1f_03e2),       // mov w2, wzr
        ],
        places: &[
            arm64_place(D3D9_ARM64, 15..16, &[MOV_W2_WZR]),
            arm64_place(D3D11_ARM64, 23..24, &[MOV_W2_WZR]),
        ],
    },
    // The ARM64EC code: variadic arguments go on the stack, and each
    // call through a pointer is checked first.
    Arm64Block {
        code: &[
            adrp(0x9000_03e8),        // adrp x8
            whole(0xf940_27e0),       // ldr x0, [sp, #0x48]
            adrp(0x9000_0321),        // adrp x1
            page_offset(0x9101_8021), // add x1, x1, #0x60
            page_offset(0xf940_6d08), // ldr x8, [x8, #0xd8]
            whole(0xd63f_0100),       // blr x8: strcmp(sysname, "Darwin")
            cond_branch(0x3500_0380), // cbnz w0: not macOS, to where not NV12 goes
            whole(0xf940_2ea8),       // ldr x8, [x21, #0x58]: the types
            adrp(0x9000_02e9),        // adrp x9
            page_offset(0x9102_0129), // add x9, x9, #0x80
            whole(0xa940_252a),       // ldp x10, x9, [x9]
            whole(0xf874_5908),       // ldr x8, [x8, w20, uxtw #3]
            whole(0xa940_210b),       // ldp x11, x8, [x8]
            whole(0xeb0a_017f),       // cmp x11, x10
            whole(0xfa49_0100),       // ccmp x8, x9, #0x0, eq
            cond_branch(0x5400_0261), // b.ne: not NV12
        ],
        places: &[
            arm64_place(NV12_ARM64EC, 5..6, &[MOV_W0_1]),
        ],
    },
    Arm64Block {
        code: &[
            whole(0x5280_0068),       // mov w8, #0x3
            whole(0x72a2_0008),       // movk w8, #0x1000, lsl #16: START_OF_STREAM
            whole(0x6b08_02bf),       // cmp w21, w8
            cond_branch(0x5400_0640), // b.eq
            whole(0x7100_0abf),       // cmp w21, #0x2: SET_D3D_MANAGER
            cond_branch(0x5400_0341), // b.ne
            whole(0xf940_6a60),       // ldr x0, [x19, #0xd0]
            adrp(0xd000_0415),        // adrp x21
            adrp(0xf000_00ea),        // adrp x10
            page_offset(0x910f_814a), // add x10, x10, #0x3e0
            whole(0xf940_0008),       // ldr x8, [x0]
            whole(0xf940_0d0b),       // ldr x11, [x8, #0x18]
            page_offset(0xf940_52a8), // ldr x8, [x21, #0xa0]: the call checker
            whole(0xd63f_0100),       // blr x8
            whole(0xaa14_03e1),       // mov x1, x20
            whole(0xd63f_0160),       // blr x11: SetD3DManager
            test_branch(0x37f8_05c0), // tbnz w0, #0x1f: failed: return w0
            whole(0xf940_6a60),       // ldr x0, [x19, #0xd0]
            adrp(0xf000_00ea),        // adrp x10
            page_offset(0x910e_414a), // add x10, x10, #0x390
            whole(0xf940_0008),       // ldr x8, [x0]
        ],
        places: &[
            arm64_place(MANAGER_ARM64EC, 14..16, &MOV_W0_E_NOTIMPL),
        ],
    },
    Arm64Block {
        code: &[
            whole(0x9100_e260),       // add x0, x19, #0x38
            whole(0x5280_0201),       // mov w1, #0x10
            branch(0x9400_7fb0),      // bl: MFCreateAttributes
            test_branch(0x37f8_0ac0), // tbnz w0, #0x1f
            whole(0xf843_8260),       // ldur x0, [x19, #0x38]
            adrp(0xb000_010a),        // adrp x10
            page_offset(0x910e_e14a), // add x10, x10, #0x3b8
            whole(0xf940_0008),       // ldr x8, [x0]
            whole(0xf940_550b),       // ldr x11, [x8, #0xa8]
            page_offset(0xf940_52a8), // ldr x8, [x21, #0xa0]
            whole(0xd63f_0100),       // blr x8
            adrp(0xb000_02e1),        // adrp x1
            page_offset(0x913f_8021), // add x1, x1, #0xfe0
            whole(0x2a1f_03e2),       // mov w2, wzr
            whole(0xd63f_0160),       // blr x11
            test_branch(0x37f8_0940), // tbnz w0, #0x1f
            whole(0xf843_8260),       // ldur x0, [x19, #0x38]
            adrp(0xb000_010a),        // adrp x10
            page_offset(0x910e_e14a), // add x10, x10, #0x3b8
            whole(0xf940_0008),       // ldr x8, [x0]
            whole(0xf940_550b),       // ldr x11, [x8, #0xa8]
            page_offset(0xf940_52a8), // ldr x8, [x21, #0xa0]
            whole(0xd63f_0100),       // blr x8
            adrp(0xf000_02c1),        // adrp x1
            page_offset(0x9129_8021), // add x1, x1, #0xa60: MF_SA_D3D_AWARE
            whole(0x5280_0022),       // mov w2, #0x1
            whole(0xd63f_0160),       // blr x11: SetUINT32
            test_branch(0x37f8_07c0), // tbnz w0, #0x1f
            whole(0xf843_8260),       // ldur x0, [x19, #0x38]
            adrp(0xb000_010a),        // adrp x10
            page_offset(0x910e_e14a), // add x10, x10, #0x3b8
            whole(0xf940_0008),       // ldr x8, [x0]
            whole(0xf940_550b),       // ldr x11, [x8, #0xa8]
            page_offset(0xf940_52a8), // ldr x8, [x21, #0xa0]
            whole(0xd63f_0100),       // blr x8
            adrp(0xf000_02c1),        // adrp x1
            page_offset(0x912a_0021), // add x1, x1, #0xa80: MF_SA_D3D11_AWARE
            whole(0x5280_0022),       // mov w2, #0x1
            whole(0xd63f_0160),       // blr x11
            test_branch(0x37f8_0640), // tbnz w0, #0x1f
            whole(0xf843_8260),       // ldur x0, [x19, #0x38]
            adrp(0xb000_010a),        // adrp x10
            page_offset(0x910e_e14a), // add x10, x10, #0x3b8
            whole(0xf940_0008),       // ldr x8, [x0]
            whole(0xf940_550b),       // ldr x11, [x8, #0xa8]
            page_offset(0xf940_52a8), // ldr x8, [x21, #0xa0]
            whole(0xd63f_0100),       // blr x8
            adrp(0xf000_02c1),        // adrp x1
            page_offset(0x912e_4021), // add x1, x1, #0xb90
            whole(0x2a1f_03e2),       // mov w2, wzr
        ],
        places: &[
            arm64_place(D3D9_ARM64EC, 25..26, &[MOV_W2_WZR]),
            arm64_place(D3D11_ARM64EC, 37..38, &[MOV_W2_WZR]),
        ],
    },
];

fn layouts(builds: &[Build]) -> Vec<Vec<Site>> {
    builds
        .iter()
        .map(|blocks| blocks.iter().flat_map(Block::sites).collect())
        .collect()
}

/// Every layout of the x86_64 DLL the engine knows.
pub(crate) fn x86_64() -> Vec<Vec<Site>> {
    layouts(&[X86_64_27, X86_64_26])
}

/// Every layout of the i386 DLL the engine knows.
pub(crate) fn i386() -> Vec<Vec<Site>> {
    layouts(&[I386_27, I386_26])
}

/// Every layout of the arm64 DLL the engine knows.
pub(crate) fn arm64() -> Vec<Vec<Site>> {
    [ARM64_27]
        .iter()
        .map(|blocks| blocks.iter().flat_map(Arm64Block::sites).collect())
        .collect()
}

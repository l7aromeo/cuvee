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
        self.places.iter().map(|place| {
            let code: Vec<u16> = self
                .code
                .iter()
                .enumerate()
                .map(|(i, &byte)| {
                    let other = self
                        .places
                        .iter()
                        .any(|p| p.at != place.at && p.at.contains(&i));
                    if other { ANY } else { byte }
                })
                .collect();
            let (before, rest) = code.split_at(place.at.start);
            let (original, after) = rest.split_at(place.at.len());
            Site::new(
                place.label,
                Locator::DllContext {
                    section: SECTION,
                    before: Pattern::shape(before),
                    after: Pattern::shape(after),
                },
                Pattern::shape(original),
                place.patched(),
                Vec::new(),
            )
        })
    }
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

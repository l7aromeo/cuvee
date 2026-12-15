//! The two places in Wine's `NtGetContextThread` the CPU switch rewrites,
//! so that a thread's debug registers live only in its TEB.
//!
//! Under Rosetta wineserver keeps no debug registers: it answers zeros.
//! CrossOver stores what `NtSetContextThread` is given in the TEB, but
//! `NtGetContextThread` then asks the server and copies its zeros over
//! those slots. The rewrites make a thread reading its own registers skip
//! the server, and turn the six copies around, TEB to `CONTEXT`, so the
//! library's breakpoints read back what was set.
//!
//! Each site is found by its bytes inside `__TEXT,__text`, after an anchor
//! where one is needed to tell it from the same bytes elsewhere, exactly
//! once. Every form keeps the site's length, so no code moves.

use crate::pattern::Pattern;

/// Where `CONTEXT` keeps Dr0-Dr3, Dr6 and Dr7 (Wine's
/// `include/winnt.h`, AMD64 `CONTEXT`): eight bytes apart from 0x48.
const CONTEXT_DEBUG_REGISTERS: [u8; 6] = [0x48, 0x50, 0x58, 0x60, 0x68, 0x70];
/// Where CrossOver's TEB keeps the same registers, in the same order:
/// the slots its `NtSetContextThread` stores them in.
const TEB_DEBUG_REGISTERS: [u32; 6] = [0x2f0, 0x2f8, 0x300, 0x308, 0x310, 0x318];

/// `testb $0x10,%r13b` (`CONTEXT_DEBUG_REGISTERS` asked for) as CrossOver
/// 27's `NtGetContextThread` tests it, before both of its sites.
const TEST_DEBUG_R13: [u8; 4] = [0x41, 0xf6, 0xc5, 0x10];
/// The same test on `%r15b`, as CrossOver 26 makes it.
const TEST_DEBUG_R15: [u8; 4] = [0x41, 0xf6, 0xc7, 0x10];

/// `jne` with an 8-bit displacement, and two one-byte `nop`s of its length.
const JNE_SHORT: u8 = 0x75;
const NOP: u8 = 0x90;
/// `je` with an 8-bit displacement.
const JE_SHORT: u8 = 0x74;
/// `call` with a 32-bit displacement.
const CALL: u8 = 0xe8;
/// `jmp` with an 8-bit displacement.
const JMP_SHORT: u8 = 0xeb;
/// `int3`, the filler after the rewritten block's jump, never run.
const INT3: u8 = 0xcc;

/// CrossOver 27 jumps this far past the server request when the thread is
/// not the current one: the `jne` the first site makes two `nop`s.
const SERVER_SKIP_27: u8 = 0x08;
/// The `je` before each copy block jumps over it: its displacement is the
/// block's length, 66 bytes in 27 (six 11-byte pairs) and 96 in 26 (six
/// 16-byte triples).
const COPY_BLOCK_27: u8 = 66;
const COPY_BLOCK_26: u8 = 96;

/// CrossOver 26's first site: `cmpq $-2,%r14; sete %al` (the handle is the
/// current thread), then `testb $0x10,%r15b; sete %cl; andb %al,%cl`.
const SELF_CHECK_26: [u8; 7] = [0x49, 0x83, 0xfe, 0xfe, 0x0f, 0x94, 0xc0];
const SETE_CL: [u8; 3] = [0x0f, 0x94, 0xc1];
const AND_AL_CL: [u8; 2] = [0x20, 0xc1];
/// `movb $1,%cl`, then a five-byte `nop` (`nopl 0(%rax,%rax,1)`), the length
/// of the test and `sete` they replace: the thread reads its own registers
/// whenever the handle is the current thread.
const MOV_CL_1: [u8; 2] = [0xb1, 0x01];
const NOP5: [u8; 5] = [0x0f, 0x1f, 0x44, 0x00, 0x00];

/// How a site's bytes are rewritten.
#[derive(Debug, Clone)]
pub(crate) enum Form {
    /// One original and one patched form, byte for byte.
    Exact { original: Vec<u8>, patched: Vec<u8> },
    /// CrossOver 26's copy block, whose six copies each call
    /// `NtCurrentTeb`; the call's displacement depends on the build.
    /// Original: six times `movq DrN(%rbx),%r14; call NtCurrentTeb; movq
    /// %r14,slot(%rax)`. Patched: one `call NtCurrentTeb`, six times
    /// `movq slot(%rax),%r14; movq %r14,DrN(%rbx)`, then a `jmp` over
    /// `int3` filler to the block's end.
    TebCalls,
}

/// Bytes of one copy in [`Form::TebCalls`]' original: a 4-byte load, a
/// 5-byte call and a 7-byte store.
const TEB_CALL_STRIDE: usize = 16;
/// Where the call's displacement is in one copy of the original.
const TEB_CALL_REL: usize = 5;
/// Bytes of the patched block's call.
const CALL_LEN: usize = 5;

impl Form {
    fn len(&self) -> usize {
        match self {
            Form::Exact { original, .. } => original.len(),
            Form::TebCalls => usize::from(COPY_BLOCK_26),
        }
    }

    fn original(&self) -> Pattern {
        match self {
            Form::Exact { original, .. } => Pattern::exact(original),
            Form::TebCalls => {
                let bytes = teb_calls_original(0);
                let rel: Vec<_> = (0..TEB_DEBUG_REGISTERS.len())
                    .map(|i| {
                        let at = i * TEB_CALL_STRIDE + TEB_CALL_REL;
                        at..at + 4
                    })
                    .collect();
                Pattern::masked(&bytes, &rel)
            }
        }
    }

    fn patched(&self) -> Pattern {
        match self {
            Form::Exact { patched, .. } => Pattern::exact(patched),
            Form::TebCalls => {
                // The call's displacement, which every file has its own of.
                let rel = 1..CALL_LEN;
                Pattern::masked(&teb_calls_patched(0), std::slice::from_ref(&rel))
            }
        }
    }

    /// The patched form of `bytes`, an original; `None` when they are not
    /// one.
    pub(crate) fn patch(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        if !self.original().matches_at(bytes, 0) || bytes.len() != self.len() {
            return None;
        }
        match self {
            Form::Exact { patched, .. } => Some(patched.clone()),
            Form::TebCalls => {
                let first = rel_at(bytes, TEB_CALL_REL)?;
                // Every copy calls the same function, so each displacement
                // is the first less the distance between the calls.
                let one_target = (0..TEB_DEBUG_REGISTERS.len()).all(|i| {
                    rel_at(bytes, i * TEB_CALL_STRIDE + TEB_CALL_REL)
                        == Some(first.wrapping_sub(stride_rel(i)))
                });
                // The patched call sits at the block's start, four bytes
                // before the first call, so it reaches its target from
                // four bytes further back.
                one_target.then(|| teb_calls_patched(first.wrapping_add(4)))
            }
        }
    }

    /// How far from the site's start the function its code calls is, in
    /// `bytes`, the site in either form; `None` for a form that calls
    /// nothing. The patched call reaches the same function as the
    /// original's first.
    pub(crate) fn reach(&self, bytes: &[u8]) -> Option<i64> {
        match self {
            Form::Exact { .. } => None,
            Form::TebCalls if self.original().matches_at(bytes, 0) => {
                let after_call = TEB_CALL_REL + 4;
                rel_at(bytes, TEB_CALL_REL).map(|rel| after_call as i64 + i64::from(rel))
            }
            Form::TebCalls => rel_at(bytes, 1).map(|rel| CALL_LEN as i64 + i64::from(rel)),
        }
    }

    /// The original form of `bytes`, a patched one; `None` when they are
    /// not one.
    pub(crate) fn unpatch(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        if !self.patched().matches_at(bytes, 0) || bytes.len() != self.len() {
            return None;
        }
        match self {
            Form::Exact { original, .. } => Some(original.clone()),
            Form::TebCalls => rel_at(bytes, 1).map(|rel| teb_calls_original(rel.wrapping_sub(4))),
        }
    }
}

/// How much smaller the `i`th call's displacement is than the first's.
fn stride_rel(i: usize) -> i32 {
    i32::try_from(i * TEB_CALL_STRIDE).unwrap_or(i32::MAX)
}

fn rel_at(bytes: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// [`Form::TebCalls`]' original, with `first` the first call's
/// displacement.
fn teb_calls_original(first: i32) -> Vec<u8> {
    CONTEXT_DEBUG_REGISTERS
        .iter()
        .zip(TEB_DEBUG_REGISTERS)
        .enumerate()
        .flat_map(|(i, (&dr, slot))| {
            let mut copy = vec![0x4c, 0x8b, 0x73, dr, CALL];
            copy.extend(first.wrapping_sub(stride_rel(i)).to_le_bytes());
            copy.extend([0x4c, 0x89, 0xb0]);
            copy.extend(slot.to_le_bytes());
            copy
        })
        .collect()
}

/// [`Form::TebCalls`]' patched form, with `rel` its call's displacement.
fn teb_calls_patched(rel: i32) -> Vec<u8> {
    let mut block = vec![CALL];
    block.extend(rel.to_le_bytes());
    for (&dr, slot) in CONTEXT_DEBUG_REGISTERS.iter().zip(TEB_DEBUG_REGISTERS) {
        block.extend([0x4c, 0x8b, 0xb0]);
        block.extend(slot.to_le_bytes());
        block.extend([0x4c, 0x89, 0x73, dr]);
    }
    // The jump lands at the block's end, past the filler.
    let filler = usize::from(COPY_BLOCK_26) - block.len() - 2;
    block.extend([JMP_SHORT, u8::try_from(filler).unwrap_or(0)]);
    block.resize(usize::from(COPY_BLOCK_26), INT3);
    block
}

/// CrossOver 27's copy block: six times `movq DrN(%rbx),%rax; movq
/// %rax,slot(%r15)`, turned into `movq slot(%r15),%rax; movq
/// %rax,DrN(%rbx)`.
fn copies_27() -> Form {
    let mut original = Vec::new();
    let mut patched = Vec::new();
    for (&dr, slot) in CONTEXT_DEBUG_REGISTERS.iter().zip(TEB_DEBUG_REGISTERS) {
        original.extend([0x48, 0x8b, 0x43, dr, 0x49, 0x89, 0x87]);
        original.extend(slot.to_le_bytes());
        patched.extend([0x49, 0x8b, 0x87]);
        patched.extend(slot.to_le_bytes());
        patched.extend([0x48, 0x89, 0x43, dr]);
    }
    Form::Exact { original, patched }
}

/// One place to rewrite: the bytes before it that tell it apart, and how.
#[derive(Debug, Clone)]
pub(crate) struct Site {
    pub label: &'static str,
    pub anchor: Vec<u8>,
    pub form: Form,
}

/// Where a site is in a file and which form it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Found {
    /// File offset of the site, after its anchor.
    pub offset: usize,
    pub patched: bool,
}

impl Site {
    pub(crate) fn len(&self) -> usize {
        self.form.len()
    }

    /// The site in `text`, which starts at file offset `start`, found
    /// exactly once in either form.
    fn find(&self, text: &[u8], start: usize) -> Result<Found, String> {
        let anchored = Pattern::exact(&self.anchor);
        let len = self.len();
        let hits: Vec<Found> = (0..text.len())
            .filter(|&at| self.anchor.is_empty() || anchored.matches_at(text, at))
            .filter_map(|at| {
                let site = at + self.anchor.len();
                let bytes = text.get(site..site + len)?;
                let found = |patched| Found {
                    offset: start + site,
                    patched,
                };
                // Each form checks its own pattern.
                if self.form.patch(bytes).is_some() {
                    Some(found(false))
                } else if self.form.unpatch(bytes).is_some() {
                    Some(found(true))
                } else {
                    None
                }
            })
            .collect();
        match hits.as_slice() {
            [one] => Ok(*one),
            [] => Err(format!("{} was not found", self.label)),
            many => Err(format!("{} was found {} times", self.label, many.len())),
        }
    }
}

/// The sites of one shape of `NtGetContextThread`, named for the builds it
/// was read from.
#[derive(Debug, Clone)]
pub(crate) struct Layout {
    pub name: &'static str,
    pub sites: Vec<Site>,
}

impl Layout {
    /// Each site in `text`, which starts at file offset `start`.
    pub(crate) fn find(&self, text: &[u8], start: usize) -> Result<Vec<Found>, String> {
        self.sites.iter().map(|s| s.find(text, start)).collect()
    }
}

/// Every shape the engine knows, read from CrossOver Preview 27.0.0 and
/// CrossOver 26.3.0. A file is judged by the one shape whose sites it
/// holds.
pub(crate) fn layouts() -> Vec<Layout> {
    let jne = [TEST_DEBUG_R13.as_slice(), &[JNE_SHORT, SERVER_SKIP_27]].concat();
    let jne_nops = [TEST_DEBUG_R13.as_slice(), &[NOP, NOP]].concat();
    let self_check = [
        SELF_CHECK_26.as_slice(),
        &TEST_DEBUG_R15,
        &SETE_CL,
        &AND_AL_CL,
    ]
    .concat();
    let always_self = [SELF_CHECK_26.as_slice(), &MOV_CL_1, &NOP5, &AND_AL_CL].concat();
    vec![
        Layout {
            name: "CrossOver 27",
            sites: vec![
                Site {
                    label: "the thread's own registers",
                    anchor: Vec::new(),
                    form: Form::Exact {
                        original: jne,
                        patched: jne_nops,
                    },
                },
                Site {
                    label: "the debug register copies",
                    anchor: [TEST_DEBUG_R13.as_slice(), &[JE_SHORT, COPY_BLOCK_27]].concat(),
                    form: copies_27(),
                },
            ],
        },
        Layout {
            name: "CrossOver 26",
            sites: vec![
                Site {
                    label: "the thread's own registers",
                    anchor: Vec::new(),
                    form: Form::Exact {
                        original: self_check,
                        patched: always_self,
                    },
                },
                Site {
                    label: "the debug register copies",
                    anchor: [TEST_DEBUG_R15.as_slice(), &[JE_SHORT, COPY_BLOCK_26]].concat(),
                    form: Form::TebCalls,
                },
            ],
        },
    ]
}

/// Made-up `__text` holding each layout's sites as CrossOver ships them,
/// with nothing of CrossOver's around them.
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
    use super::{Form, Layout, teb_calls_original};

    /// Filler between the sites, matching none of them.
    const FILLER: [u8; 16] = [0xc3; 16];
    /// A displacement for CrossOver 26's calls; any value works.
    pub(crate) const MADE_UP_REL: i32 = 0x0002_1bd4;

    /// The site bytes `layout` holds as shipped, with its anchor.
    pub(crate) fn shipped(layout: &Layout) -> Vec<Vec<u8>> {
        layout
            .sites
            .iter()
            .map(|site| {
                let body = match &site.form {
                    Form::Exact { original, .. } => original.clone(),
                    Form::TebCalls => teb_calls_original(MADE_UP_REL),
                };
                [site.anchor.clone(), body].concat()
            })
            .collect()
    }

    /// `__text` with `parts` between filler.
    pub(crate) fn text_of(parts: &[Vec<u8>]) -> Vec<u8> {
        let mut text = FILLER.to_vec();
        for part in parts {
            text.extend(part);
            text.extend(FILLER);
        }
        text
    }

    /// `__text` holding `layout`'s sites as shipped.
    pub(crate) fn text(layout: &Layout) -> Vec<u8> {
        text_of(&shipped(layout))
    }
}

#[cfg(test)]
mod tests;

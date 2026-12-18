//! Patch sites of the binaries the engine knows, each derived from a
//! [`GpuIdentity`] and the list of earlier identities.
//!
//! Why each site exists: a graphics backend presents the GPU as NVIDIA only
//! through DXGI and NVAPI, while Wine tells Windows on its own (device
//! list, EnumDisplayDevices, WMI Win32_VideoController) that it is the
//! Apple GPU. Games that ask Wine hide NVIDIA features such as DLSS.
//!
//! Every site is found by its own bytes or by the code and data around it,
//! exactly once in the file, never at a fixed address: a build whose code
//! only moved is still patched, and any other is refused with the reason.

use std::ops::Range;

use crate::error::Result;
use crate::identity::{EarlierIdentity, Field, GpuIdentity};
use crate::patch::{Locator, Site};
use crate::pattern::Pattern;

/// `movabsq $imm64, %rax`
const MOVABS_RAX: [u8; 2] = [0x48, 0xB8];
/// `movq %rax, disp8(%rbx)`
const MOVQ_RAX_TO_RBX_DISP8: [u8; 3] = [0x48, 0x89, 0x43];
/// `movl $imm32, disp32(%rbx)`
const MOVL_IMM_TO_RBX_DISP32: [u8; 2] = [0xC7, 0x83];
const JMP_REL8: u8 = 0xEB;
const NOP: u8 = 0x90;

/// Offsets inside Wine's `struct macdrv_gpu`: id (8 bytes), `name[128]`,
/// vendor_id, device_id.
const MACDRV_GPU_NAME: u8 = 0x08;
const MACDRV_GPU_VENDOR_ID: u32 = 0x88;
const MACDRV_GPU_DEVICE_ID: u32 = 0x8C;

/// Code of `macdrv_get_gpu_info_from_mtldevice` right before the site, as
/// CrossOver Preview 27.0.0.41303 (Wine 11.21) builds it: the call to
/// macdrv_get_gpu_info_from_entry, the release call, `mov $-1, %eax`,
/// `test %r12d, %r12d` and the `jne` that skips the site on failure. The
/// two call displacements change with every build and are masked.
const WINEMAC_BEFORE: [u8; 34] = [
    0x41, 0x89, 0xC7, 0x48, 0x89, 0xDF, 0x89, 0xC6, 0xE8, 0x7D, 0x00, 0x00, 0x00, 0x41, 0x89, 0xC4,
    0x44, 0x89, 0xFF, 0xE8, 0x6E, 0xEB, 0x02, 0x00, 0xB8, 0xFF, 0xFF, 0xFF, 0xFF, 0x45, 0x85, 0xE4,
    0x75, 0x58,
];
const WINEMAC_BEFORE_MASK: [Range<usize>; 2] = [9..13, 20..24];

/// The site: on the success path, with %rbx = struct macdrv_gpu *, the code
/// derives a device id from the Metal GPU family when IOKit gave none. It
/// is replaced whole by code that stores the identity and jumps to the
/// "return 0" right after it. Three RIP-relative displacements are masked.
const WINEMAC_ORIGINAL: [u8; 86] = [
    0x83, 0xBB, 0x8C, 0x00, 0x00, 0x00, 0x00, 0x75, 0x4D, 0x4C, 0x8B, 0x3D, 0x80, 0x92, 0x04, 0x00,
    0xBA, 0xE9, 0x03, 0x00, 0x00, 0x4C, 0x89, 0xF7, 0x4C, 0x89, 0xFE, 0xFF, 0x15, 0x17, 0x1A, 0x04,
    0x00, 0x84, 0xC0, 0x74, 0x31, 0x41, 0xBC, 0xEA, 0x03, 0x00, 0x00, 0x4C, 0x8B, 0x2D, 0x06, 0x1A,
    0x04, 0x00, 0x66, 0x0F, 0x1F, 0x44, 0x00, 0x00, 0x4C, 0x89, 0xF7, 0x4C, 0x89, 0xFE, 0x4C, 0x89,
    0xE2, 0x41, 0xFF, 0xD5, 0x49, 0xFF, 0xC4, 0x84, 0xC0, 0x75, 0xED, 0x41, 0x83, 0xC4, 0xFE, 0x44,
    0x89, 0xA3, 0x8C, 0x00, 0x00, 0x00,
];
const WINEMAC_ORIGINAL_MASK: [Range<usize>; 3] = [12..16, 29..33, 46..50];

/// What follows the site: `xor %eax, %eax` ("return 0") and the epilogue.
const WINEMAC_AFTER: [u8; 17] = [
    0x31, 0xC0, 0x48, 0x83, 0xC4, 0x08, 0x5B, 0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F, 0x5D,
    0xC3,
];

/// Code that stores `identity` in the struct macdrv_gpu at %rbx.
fn store_identity(identity: &GpuIdentity) -> Result<Vec<u8>> {
    let name = identity.winemac_name()?;
    let mut code = Vec::new();
    for (field, value) in [
        (MACDRV_GPU_VENDOR_ID, identity.vendor_id),
        (MACDRV_GPU_DEVICE_ID, identity.device_id),
    ] {
        code.extend(MOVL_IMM_TO_RBX_DISP32);
        code.extend(field.to_le_bytes());
        code.extend(u32::from(value).to_le_bytes());
    }
    for (i, chunk) in (0u8..).step_by(8).zip(name.chunks(8)) {
        code.extend(MOVABS_RAX);
        code.extend(chunk);
        code.extend(MOVQ_RAX_TO_RBX_DISP8);
        code.push(MACDRV_GPU_NAME + i);
    }
    Ok(code)
}

/// Length of `jmp rel8`.
const JMP_REL8_LEN: isize = 2;

/// `code`, then a `jmp` to `target` (an offset from the start of the site,
/// possibly before it), padded with NOPs to `site_len`.
fn then_jump(mut code: Vec<u8>, target: isize, site_len: usize) -> Result<Vec<u8>> {
    let rel = target - (code.len() as isize + JMP_REL8_LEN);
    let rel = i8::try_from(rel).map_err(|_| crate::error::Error::Identity {
        why: "the replacement code does not reach its return with a short jump".into(),
    })?;
    if code.len() + JMP_REL8_LEN as usize > site_len {
        return Err(crate::error::Error::Identity {
            why: "the replacement code does not fit the site".into(),
        });
    }
    code.push(JMP_REL8);
    code.push(rel.to_le_bytes()[0]);
    code.resize(site_len, NOP);
    Ok(code)
}

/// CrossOver's layout: store, then jump to the "return 0" right after the site.
fn winemac_code(identity: &GpuIdentity) -> Result<Vec<u8>> {
    let len = WINEMAC_ORIGINAL.len();
    then_jump(store_identity(identity)?, len as isize, len)
}

/// Forms an earlier identity left at a site tagged `field`: `None` where it
/// did not touch the site.
fn earlier_forms(
    earlier: &[EarlierIdentity],
    field: Option<Field>,
    form: impl Fn(&GpuIdentity) -> Result<Vec<u8>>,
) -> Result<Vec<Option<Vec<u8>>>> {
    earlier
        .iter()
        .map(|e| e.touched(field).then(|| form(&e.identity)).transpose())
        .collect()
}

/// winemac.so of CrossOver: PCI ids and name Wine takes for the card.
///
/// The context and original bytes are code from CodeWeavers' build of Wine
/// (LGPL), the shortest run that pins the site down: the calls before it,
/// the whole block it replaces, and the epilogue after it, with only the
/// displacements that change per build masked.
pub(crate) fn winemac(identity: &GpuIdentity, earlier: &[EarlierIdentity]) -> Result<Vec<Site>> {
    Ok(vec![Site::new(
        "GPU identity",
        Locator::Context {
            segment: "__TEXT",
            section: "__text",
            before: Pattern::masked(&WINEMAC_BEFORE, &WINEMAC_BEFORE_MASK),
            after: Pattern::exact(&WINEMAC_AFTER),
        },
        Pattern::masked(&WINEMAC_ORIGINAL, &WINEMAC_ORIGINAL_MASK),
        winemac_code(identity)?,
        earlier_forms(earlier, None, winemac_code)?,
    )])
}

/// CrossOver 26.3 (Wine 11.0) builds the same function in the same place
/// with one more check: before the family loop it asks the device whether
/// it responds to the selector, as Yaagl's Wine 11.8 does. The code before
/// the site is Preview's but for the `jne` that skips the longer block.
const WINEMAC_26_BEFORE: [u8; 34] = [
    0x41, 0x89, 0xC7, 0x48, 0x89, 0xDF, 0x89, 0xC6, 0xE8, 0x8D, 0x00, 0x00, 0x00, 0x41, 0x89, 0xC4,
    0x44, 0x89, 0xFF, 0xE8, 0xBF, 0x04, 0x03, 0x00, 0xB8, 0xFF, 0xFF, 0xFF, 0xFF, 0x45, 0x85, 0xE4,
    0x75, 0x68,
];

/// The site in CrossOver 26.3: the device id check, the respondsToSelector
/// check, then Preview's family loop and store. Four displacements masked:
/// the selector, the respondsToSelector call, the supportsFamily call and
/// the selector again.
const WINEMAC_26_ORIGINAL: [u8; 102] = [
    0x83, 0xBB, 0x8C, 0x00, 0x00, 0x00, 0x00, 0x75, 0x5D, 0x4C, 0x8B, 0x3D, 0x90, 0xD9, 0x04, 0x00,
    0x4C, 0x89, 0xF7, 0x4C, 0x89, 0xFE, 0xE8, 0x7A, 0x09, 0x03, 0x00, 0x84, 0xC0, 0x74, 0x47, 0xBA,
    0xE9, 0x03, 0x00, 0x00, 0x4C, 0x89, 0xF7, 0x4C, 0x89, 0xFE, 0xFF, 0x15, 0xD0, 0x23, 0x04, 0x00,
    0x84, 0xC0, 0x74, 0x32, 0x41, 0xBC, 0xEA, 0x03, 0x00, 0x00, 0x4C, 0x8B, 0x2D, 0xBF, 0x23, 0x04,
    0x00, 0x0F, 0x1F, 0x80, 0x00, 0x00, 0x00, 0x00, 0x4C, 0x89, 0xF7, 0x4C, 0x89, 0xFE, 0x4C, 0x89,
    0xE2, 0x41, 0xFF, 0xD5, 0x49, 0xFF, 0xC4, 0x84, 0xC0, 0x75, 0xED, 0x41, 0x83, 0xC4, 0xFE, 0x44,
    0x89, 0xA3, 0x8C, 0x00, 0x00, 0x00,
];
const WINEMAC_26_ORIGINAL_MASK: [Range<usize>; 4] = [12..16, 23..27, 44..48, 61..65];

/// Every layout of CrossOver's winemac.so the engine knows: Preview
/// 27.0's, then 26.3's, then Preview 27.0's arm64 one. A file is judged by
/// the one it holds.
pub(crate) fn winemac_layouts(
    identity: &GpuIdentity,
    earlier: &[EarlierIdentity],
) -> Result<Vec<Vec<Site>>> {
    Ok(vec![
        winemac(identity, earlier)?,
        winemac_26(identity, earlier)?,
        winemac_arm64(identity, earlier)?,
    ])
}

/// CrossOver 26.3's layout: Preview's store, padded to its longer site.
fn winemac_26_code(identity: &GpuIdentity) -> Result<Vec<u8>> {
    let len = WINEMAC_26_ORIGINAL.len();
    then_jump(store_identity(identity)?, len as isize, len)
}

/// winemac.so of CrossOver 26.3, as [`winemac`] for Preview: code bytes
/// from CodeWeavers' build of Wine 11.0 (LGPL), the same run around the
/// same site.
pub(crate) fn winemac_26(identity: &GpuIdentity, earlier: &[EarlierIdentity]) -> Result<Vec<Site>> {
    Ok(vec![Site::new(
        "GPU identity",
        Locator::Context {
            segment: "__TEXT",
            section: "__text",
            before: Pattern::masked(&WINEMAC_26_BEFORE, &WINEMAC_BEFORE_MASK),
            after: Pattern::exact(&WINEMAC_AFTER),
        },
        Pattern::masked(&WINEMAC_26_ORIGINAL, &WINEMAC_26_ORIGINAL_MASK),
        winemac_26_code(identity)?,
        earlier_forms(earlier, None, winemac_26_code)?,
    )])
}

/// What an arm64 instruction keeps when its target may move: a `bl`'s
/// opcode; a `cbz`'s or `cbnz`'s opcode and register; a `tbz`'s or `tbnz`'s
/// opcode, bit and register.
const BL_KEEP: u32 = 0xFC00_0000;
const CB_KEEP: u32 = 0xFF00_001F;
const TB_KEEP: u32 = 0xFFF8_001F;
/// An instruction matched whole.
const WHOLE: u32 = u32::MAX;

/// CrossOver Preview 27.0's arm64 Wine builds the function inline, twice,
/// in `macdrv_get_gpus_from_metal`: once for the primary GPU, of which only
/// the id is read afterwards, and once for each entry of the GPU list games
/// are told, which is the site. Before it, with the entry at x26: the call
/// to macdrv_get_gpu_info_from_entry, the release call and the `cbnz` that
/// skips the site on failure. Call and branch offsets masked by bit.
const WINEMAC_ARM64_BEFORE: [(u32, u32); 7] = [
    (0xAA1A_03E0, WHOLE),   // mov x0, x26
    (0xAA1C_03E1, WHOLE),   // mov x1, x28
    (0x9400_043B, BL_KEEP), // bl macdrv_get_gpu_info_from_entry
    (0xAA00_03F3, WHOLE),   // mov x19, x0
    (0xAA1C_03E0, WHOLE),   // mov x0, x28
    (0x9400_A4B3, BL_KEEP), // bl IOObjectRelease
    (0x35FF_F093, CB_KEEP), // cbnz w19, <failure>
];

/// The site: when IOKit gave no device id, the device id derived from the
/// Metal GPU family, stored in the entry at x26. Replaced whole; the
/// branches inside it keep their offsets, the two calls do not.
const WINEMAC_ARM64_ORIGINAL: [(u32, u32); 14] = [
    (0xB940_8F48, WHOLE),   // ldr w8, [x26, #0x8c]
    (0x3500_01A8, WHOLE),   // cbnz w8, <after the site>
    (0xAA1B_03E0, WHOLE),   // mov x0, x27
    (0x5280_7D22, WHOLE),   // mov w2, #1001
    (0x9400_B8D5, BL_KEEP), // bl supportsFamily:
    (0x3400_0120, WHOLE),   // cbz w0, <after the site>
    (0x5280_7D5C, WHOLE),   // mov w28, #1002
    (0xAA1B_03E0, WHOLE),   // mov x0, x27
    (0xAA1C_03E2, WHOLE),   // mov x2, x28
    (0x9400_B8D0, BL_KEEP), // bl supportsFamily:
    (0x9100_079C, WHOLE),   // add x28, x28, #1
    (0x3707_FF80, WHOLE),   // tbnz w0, #0, <the second call>
    (0x5100_0B88, WHOLE),   // sub w8, w28, #2
    (0xB900_8F48, WHOLE),   // str w8, [x26, #0x8c]
];

/// What follows: the loop's next step.
const WINEMAC_ARM64_AFTER: [(u32, u32); 3] = [
    (0x3707_FAB8, TB_KEEP), // tbnz w24, #0, <next device>
    (0xAA17_03E0, WHOLE),   // mov x0, x23
    (0xAA19_03E2, WHOLE),   // mov x2, x25
];

/// The arm64 store, eight instructions and then the 24-byte name they
/// read, which fills the site exactly: the name loaded from the site's end
/// and stored, vendor and device id stored together, then a branch past
/// the name to the instruction after the site. It writes only q0, x10 and
/// x11, which the original's own calls clobber, so nothing after the site
/// can depend on them.
const WINEMAC_ARM64_COPY_NAME: [u32; 4] = [
    0x9C00_0100, // ldr q0, <name: 32 bytes on>
    0x3C80_8340, // stur q0, [x26, #0x8]
    0x5800_014A, // ldr x10, <name + 16: 40 bytes on>
    0xF900_0F4A, // str x10, [x26, #0x18]
];
/// `mov w10, #imm16` and `mov w11, #imm16`, the immediate at bit 5.
const MOVZ_W10: u32 = 0x5280_000A;
const MOVZ_W11: u32 = 0x5280_000B;
const MOVZ_IMM_SHIFT: u32 = 5;
/// `stp w10, w11, [x26, #0x88]`: vendor_id, then device_id.
const WINEMAC_ARM64_STORE_IDS: u32 = 0x2911_2F4A;
/// `b` 28 bytes on, from the eighth instruction past the name.
const WINEMAC_ARM64_PAST_NAME: u32 = 0x1400_0007;

/// The arm64 code storing `identity` in the entry at x26, then the name.
fn winemac_arm64_code(identity: &GpuIdentity) -> Result<Vec<u8>> {
    let name = identity.winemac_name()?;
    // The immediate's bits are clear in `base`, so adding sets them. Unlike
    // `|`, no other operator gives the same word, so mutants are caught.
    let movz = |base: u32, value: u16| base + (u32::from(value) << MOVZ_IMM_SHIFT);
    let words = WINEMAC_ARM64_COPY_NAME.into_iter().chain([
        movz(MOVZ_W10, identity.vendor_id),
        movz(MOVZ_W11, identity.device_id),
        WINEMAC_ARM64_STORE_IDS,
        WINEMAC_ARM64_PAST_NAME,
    ]);
    let mut code: Vec<u8> = words.flat_map(u32::to_le_bytes).collect();
    code.extend(name);
    if code.len() != WINEMAC_ARM64_ORIGINAL.len() * ARM64_INSTRUCTION {
        return Err(crate::error::Error::Identity {
            why: "the replacement code does not fill the arm64 site".into(),
        });
    }
    Ok(code)
}

/// The bytes of one arm64 instruction.
const ARM64_INSTRUCTION: usize = 4;

/// winemac.so of CrossOver Preview 27.0's arm64 Wine, which arm64 bottles
/// run: code bytes from CodeWeavers' build of Wine (LGPL), the shortest
/// run that pins the site down, with only call and branch offsets masked.
pub(crate) fn winemac_arm64(
    identity: &GpuIdentity,
    earlier: &[EarlierIdentity],
) -> Result<Vec<Site>> {
    Ok(vec![Site::new(
        "GPU identity",
        Locator::Context {
            segment: "__TEXT",
            section: "__text",
            before: Pattern::arm64(&WINEMAC_ARM64_BEFORE),
            after: Pattern::arm64(&WINEMAC_ARM64_AFTER),
        },
        Pattern::arm64(&WINEMAC_ARM64_ORIGINAL),
        winemac_arm64_code(identity)?,
        earlier_forms(earlier, None, winemac_arm64_code)?,
    )])
}

/// Yaagl's Wine 11.8 builds the same function in another layout: after
/// macdrv_get_gpu_info_from_entry succeeds, `cmpl $0, 0x8c(%rbx); je
/// <block>` jumps to the family block placed after the epilogue, and the
/// block jumps back to "return 0". The code before the `je`, two call
/// displacements masked.
const YAAGL_WINEMAC_BRANCH_BEFORE: [u8; 41] = [
    0x41, 0x89, 0xC7, 0x48, 0x89, 0xDF, 0x89, 0xC6, 0xE8, 0x8D, 0x00, 0x00, 0x00, 0x41, 0x89, 0xC4,
    0x44, 0x89, 0xFF, 0xE8, 0x60, 0xC9, 0x02, 0x00, 0xB8, 0xFF, 0xFF, 0xFF, 0xFF, 0x45, 0x85, 0xE4,
    0x75, 0x0B, 0x83, 0xBB, 0x8C, 0x00, 0x00, 0x00, 0x00,
];
const YAAGL_WINEMAC_BRANCH_BEFORE_MASK: [Range<usize>; 2] = [9..13, 20..24];
/// `je rel8` to the block, taken only when IOKit gave no device id.
const YAAGL_WINEMAC_BRANCH: [u8; 2] = [0x74, 0x11];
/// `jmp rel8` to the block, always taken: the identity is always stored.
const YAAGL_WINEMAC_BRANCH_PATCHED: [u8; 2] = [0xEB, 0x11];

/// The block, after the epilogue: a respondsToSelector check, then the
/// family loop, then `jmp` back to "return 0". Four displacements masked.
const YAAGL_WINEMAC_BLOCK: [u8; 94] = [
    0x4C, 0x8B, 0x3D, 0xCF, 0x5E, 0x04, 0x00, 0x4C, 0x89, 0xF7, 0x4C, 0x89, 0xFE, 0xE8, 0xDA, 0xCD,
    0x02, 0x00, 0x84, 0xC0, 0x74, 0xD9, 0xBA, 0xE9, 0x03, 0x00, 0x00, 0x4C, 0x89, 0xF7, 0x4C, 0x89,
    0xFE, 0xFF, 0x15, 0x47, 0xF9, 0x03, 0x00, 0x84, 0xC0, 0x74, 0xC4, 0x41, 0xBC, 0xEA, 0x03, 0x00,
    0x00, 0x4C, 0x8B, 0x2D, 0x36, 0xF9, 0x03, 0x00, 0x66, 0x0F, 0x1F, 0x44, 0x00, 0x00, 0x4C, 0x89,
    0xF7, 0x4C, 0x89, 0xFE, 0x4C, 0x89, 0xE2, 0x41, 0xFF, 0xD5, 0x49, 0xFF, 0xC4, 0x84, 0xC0, 0x75,
    0xED, 0x41, 0x83, 0xC4, 0xFE, 0x44, 0x89, 0xA3, 0x8C, 0x00, 0x00, 0x00, 0xEB, 0x91,
];
const YAAGL_WINEMAC_BLOCK_MASK: [Range<usize>; 4] = [3..7, 14..18, 35..39, 52..56];
/// The prologue of the next function, which follows the block.
const YAAGL_WINEMAC_BLOCK_AFTER: [u8; 13] = [
    0x55, 0x48, 0x89, 0xE5, 0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x53,
];

/// Yaagl's layout: store, then jump back to the "return 0" (`xor %eax,
/// %eax`) that starts the epilogue right before the block.
fn yaagl_winemac_code(identity: &GpuIdentity) -> Result<Vec<u8>> {
    let back = -(WINEMAC_AFTER.len() as isize);
    then_jump(store_identity(identity)?, back, YAAGL_WINEMAC_BLOCK.len())
}

/// winemac.so of Yaagl's Wine 11.8: the branch always taken, and the block
/// storing the identity. Code bytes from Yaagl's build of Wine (LGPL), the
/// shortest runs that pin both sites down. Every identity takes the branch
/// the same way, so an earlier one differs only in the block.
pub(crate) fn yaagl_winemac(
    identity: &GpuIdentity,
    earlier: &[EarlierIdentity],
) -> Result<Vec<Site>> {
    let text = |before: Pattern, after: Pattern| Locator::Context {
        segment: "__TEXT",
        section: "__text",
        before,
        after,
    };
    Ok(vec![
        Site::new(
            "GPU identity branch",
            text(
                Pattern::masked(
                    &YAAGL_WINEMAC_BRANCH_BEFORE,
                    &YAAGL_WINEMAC_BRANCH_BEFORE_MASK,
                ),
                Pattern::exact(&WINEMAC_AFTER),
            ),
            Pattern::exact(&YAAGL_WINEMAC_BRANCH),
            YAAGL_WINEMAC_BRANCH_PATCHED.to_vec(),
            earlier_forms(earlier, None, |_| Ok(YAAGL_WINEMAC_BRANCH_PATCHED.to_vec()))?,
        ),
        Site::new(
            "GPU identity",
            text(
                Pattern::exact(&WINEMAC_AFTER),
                Pattern::exact(&YAAGL_WINEMAC_BLOCK_AFTER),
            ),
            Pattern::masked(&YAAGL_WINEMAC_BLOCK, &YAAGL_WINEMAC_BLOCK_MASK),
            yaagl_winemac_code(identity)?,
            earlier_forms(earlier, None, yaagl_winemac_code)?,
        ),
    ])
}

/// Made-up binaries holding the sites as the known builds do.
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
    use crate::ray_tracing::d3dmetal::testing::D3DMETAL_ASKS;

    /// `__text` with Yaagl's layout: context, branch, epilogue, block, next
    /// prologue; `displacement` fills every masked byte.
    pub(crate) fn yaagl_winemac_text(displacement: u8) -> Vec<u8> {
        let fill = |bytes: &[u8], mask: &[Range<usize>]| -> Vec<u8> {
            bytes
                .iter()
                .enumerate()
                .map(|(i, &b)| {
                    if mask.iter().any(|m| m.contains(&i)) {
                        displacement
                    } else {
                        b
                    }
                })
                .collect()
        };
        let mut text = vec![0xCC; 16];
        text.extend(fill(
            &YAAGL_WINEMAC_BRANCH_BEFORE,
            &YAAGL_WINEMAC_BRANCH_BEFORE_MASK,
        ));
        text.extend(YAAGL_WINEMAC_BRANCH);
        text.extend(WINEMAC_AFTER);
        text.extend(fill(&YAAGL_WINEMAC_BLOCK, &YAAGL_WINEMAC_BLOCK_MASK));
        text.extend(YAAGL_WINEMAC_BLOCK_AFTER);
        text.extend([0xCC; 16]);
        text
    }

    /// Code around CrossOver 26.3's winemac site, as winemac_text, with
    /// `displacement` in every masked byte.
    pub(crate) fn winemac_26_text(displacement: u8) -> Vec<u8> {
        let fill = |bytes: &[u8], mask: &[Range<usize>]| -> Vec<u8> {
            bytes
                .iter()
                .enumerate()
                .map(|(i, &b)| {
                    if mask.iter().any(|m| m.contains(&i)) {
                        displacement
                    } else {
                        b
                    }
                })
                .collect()
        };
        let mut text = vec![NOP; 16];
        text.extend(fill(&WINEMAC_26_BEFORE, &WINEMAC_BEFORE_MASK));
        text.extend(fill(&WINEMAC_26_ORIGINAL, &WINEMAC_26_ORIGINAL_MASK));
        text.extend(WINEMAC_AFTER);
        text.extend([NOP; 16]);
        text
    }

    /// Code around CrossOver's winemac site: padding, the code before it,
    /// the original site and the code after it.
    pub(crate) fn winemac_text() -> Vec<u8> {
        let mut text = vec![NOP; 16];
        text.extend(WINEMAC_BEFORE);
        text.extend(WINEMAC_ORIGINAL);
        text.extend(WINEMAC_AFTER);
        text.extend([NOP; 16]);
        text
    }

    /// Code around CrossOver Preview's arm64 winemac site, every masked bit
    /// of each instruction set to `fill`'s.
    pub(crate) fn winemac_arm64_text(fill: u32) -> Vec<u8> {
        let words = |run: &[(u32, u32)]| -> Vec<u8> {
            run.iter()
                // The halves share no bit, so their sum holds both, and
                // unlike `|` no other operator gives the same word.
                .flat_map(|&(word, keep)| ((word & keep) + (fill & !keep)).to_le_bytes())
                .collect()
        };
        let mut text = vec![0; 16];
        text.extend(words(&WINEMAC_ARM64_BEFORE));
        text.extend(words(&WINEMAC_ARM64_ORIGINAL));
        text.extend(words(&WINEMAC_ARM64_AFTER));
        text.extend([0; 16]);
        text
    }

    /// An arm64 Mach-O holding `text`.
    pub(crate) fn arm64_image(text: &[u8]) -> Vec<u8> {
        crate::macho::testing::for_cpu(
            crate::macho::testing::image(text, b""),
            crate::macho::CPU_TYPE_ARM64,
        )
    }

    /// Data of win32u.so around its driver version string.
    pub(crate) fn win32u_data() -> Vec<u8> {
        let mut data = vec![0u8; 32];
        data.extend(b"35.0.10.1000\0");
        data.extend(WIN32U_ORIGINAL_DRIVER);
        data.extend([0u8; 16]);
        data
    }

    /// A D3DMetal build whose sites Cuvee knows.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum D3dmetalBuild {
        V4b3,
        V3,
        /// Universal: 4.0b3's x86_64 code and data with 4.0b4's driver
        /// number, and an arm64 slice.
        V4b4,
    }

    impl D3dmetalBuild {
        /// Whether its data is laid out as 4.0's: a vendor table, and
        /// 0x40-byte named entries.
        fn has_vendor_table(self) -> bool {
            self != D3dmetalBuild::V3
        }

        /// Its NVAPI driver number.
        pub(crate) fn driver(self) -> u32 {
            match self {
                D3dmetalBuild::V4b3 => d3dmetal_original::DRIVER,
                D3dmetalBuild::V3 => d3dmetal_3_original::DRIVER,
                D3dmetalBuild::V4b4 => d3dmetal_4b4_original::DRIVER,
            }
        }
    }

    /// Fills code between functions.
    const INT3: u8 = 0xCC;

    /// D3DMetal's NVAPI functions as `build` lays them out, after `pad`
    /// bytes, with `fill` in every byte a context masks.
    pub(crate) fn d3dmetal_text(build: D3dmetalBuild, pad: usize, fill: u8) -> Vec<u8> {
        use d3dmetal_shape as s;
        let driver = build.driver();
        let (branch, name) = if build.has_vendor_table() {
            (d3dmetal_original::BRANCH, d3dmetal_original::NVAPI_NAME)
        } else {
            (
                d3dmetal_3_original::BRANCH_HEAD,
                d3dmetal_3_original::NVAPI_NAME,
            )
        };
        let tail = |t: &mut Vec<u8>, displacement: u8| {
            if build == D3dmetalBuild::V3 {
                t.extend(MOVL_IMM_TO_RDX_DISP8);
                t.push(displacement);
                t.extend(d3dmetal_3_original::BRANCH_TAIL);
            }
        };
        let mut t = vec![INT3; pad];
        // The end of the function before.
        t.extend(s::RETURN_OK);
        // NvAPI_GetDisplayDriverVersion
        t.extend(s::MOVL_MINUS_ONE_EAX);
        t.extend(s::CMPL_DISPLAY_VERSION);
        t.extend([s::JNE_REL8, fill]);
        t.extend(MOVQ_IMM_TO_RDX_4);
        t.extend(driver.to_le_bytes());
        t.extend(MOVABS_RAX);
        t.extend(branch);
        t.extend(s::MOVQ_RAX_TO_RDX_C);
        tail(&mut t, BRANCH_TAIL_DISPLAY);
        t.extend(MOVABS_RAX);
        t.extend(s::ADAPTER);
        t.extend(s::MOVQ_RAX_TO_RDX_4C);
        t.extend(s::RETURN_OK);
        // NvAPI_SYS_GetDriverAndBranchVersion
        t.extend(MOVL_IMM_TO_RCX);
        t.extend(driver.to_le_bytes());
        t.extend(MOVABS_RAX);
        t.extend(branch);
        t.extend(s::MOVQ_RAX_TO_RDX);
        tail(&mut t, BRANCH_TAIL_SYS);
        t.extend(s::RETURN_OK);
        // NvAPI_GPU_GetArchInfo
        t.extend(s::MOVL_RDX_TO_ECX);
        t.extend(s::CMPL_ECX);
        t.extend(s::ARCH_INFO_V2);
        t.extend([s::JE_REL8, fill]);
        t.extend(s::MOVL_MINUS_ONE_EAX);
        t.extend(s::CMPL_ECX);
        t.extend(s::ARCH_INFO_V1);
        t.extend([s::JNE_REL8, fill]);
        t.extend(MOVABS_RAX);
        t.extend(d3dmetal_original::ARCHITECTURE.to_le_bytes());
        t.extend(d3dmetal_original::IMPLEMENTATION.to_le_bytes());
        t.extend(s::MOVQ_RAX_TO_RDX_4);
        t.extend(s::MOVL_REVISION);
        t.extend(s::RETURN_OK);
        // NvAPI_GPU_GetFullName
        t.extend(MOVABS_RAX);
        t.extend(name);
        t.extend(s::MOVQ_RAX_TO_RDX);
        t.extend(s::MOVB_NUL_TO_RDX_8);
        t.extend(s::RETURN_OK);
        t.extend([INT3; 16]);
        t
    }

    /// D3DMetal's strings around its driver string, as `build` has them,
    /// then the other strings its tables point to.
    fn d3dmetal_cstrings(build: D3dmetalBuild) -> Vec<u8> {
        use d3dmetal_shape as s;
        let mut strings = match build {
            D3dmetalBuild::V4b3 | D3dmetalBuild::V4b4 => [
                AMD_PROVIDER,
                AMD_DRIVER,
                COMPATIBILITY_MODE,
                s::NVIDIA_PROVIDER,
                d3dmetal_original::DRIVER_STRING,
                s::AFTER_NVIDIA_DRIVER,
                APPLE_DRIVER,
            ]
            .concat(),
            D3dmetalBuild::V3 => [
                &b"DriverDesc\0"[..],
                s::DRIVER_VERSION_VALUE,
                d3dmetal_3_original::DRIVER_STRING,
                s::PROVIDER_NAME_VALUE,
                AMD_PROVIDER,
                UNKNOWN_APP,
                COMPATIBILITY_MODE,
            ]
            .concat(),
        };
        let asked = (build == D3dmetalBuild::V4b4).then_some(D3DMETAL_ASKS.0);
        for string in NAMED_EXES.into_iter().chain(asked) {
            strings.extend(string.as_bytes());
            strings.push(0);
        }
        strings
    }

    /// Strings D3DMetal's tables point to.
    const AMD_PROVIDER: &[u8] = b"Advanced Micro Devices\0";
    const AMD_DRIVER: &[u8] = b"31.0.14051.5006\0";
    const COMPATIBILITY_MODE: &[u8] = b"AMD Compatibility Mode\0";
    const APPLE_DRIVER: &[u8] = b"1.1.1.1\0";
    const APPLE_PROVIDER: &[u8] = b"Apple\0";
    const NVIDIA_BRANCH: &[u8] = b"r616_41\0";
    const UNKNOWN_APP: &[u8] = b"_UnknownApp\0";

    /// The games a synthetic D3DMetal names: the first under NVIDIA's
    /// vendor, the second of the kind D3DMetal gives Apple's vendor.
    pub(crate) const NAMED_EXES: [&str; 2] = ["Named.exe", "AppleKind.exe"];
    /// The device 3.0 gives the first named game: the RTX 4090's.
    pub(crate) const NAMED_NVIDIA_DEVICE: u16 = 0x2684;
    /// The device stored for the second, which D3DMetal replaces with 0.
    const NAMED_APPLE_KIND_DEVICE: u64 = 0x66AF;
    /// The kind D3DMetal gives Apple's vendor at run time, and where an
    /// entry keeps its kind.
    const APPLE_KIND: u32 = 12;
    const NAMED_KIND_AT: usize = 0x14;
    /// Where an entry keeps its name's length, after the name's pointer.
    const NAME_LEN_AT: usize = 8;
    /// 4.0b3's named entries: 0x40 bytes, the vendor at 0x38.
    const NAMED_LEN_V4B3: usize = 0x40;
    const NAMED_VENDOR_V4B3: usize = 0x38;
    /// 4.0b4's: 0x38 bytes, the vendor at 0x30.
    const NAMED_LEN_V4B4: usize = 0x38;
    const NAMED_VENDOR_V4B4: usize = 0x30;
    /// 3.0's named entries are laid out as its _UnknownApp record: the
    /// vendor at 0x30, the device at 0x38, the description pointer at 0x40.
    const NAMED_LEN_V3: usize = 0x48;
    const NAMED_VENDOR_V3: usize = 0x30;
    const NAMED_DEVICE_V3: usize = 0x38;
    const NAMED_DESCRIPTION_V3: usize = 0x40;
    /// The size of 4.0b3's vendor table, three entries of 0x38 bytes.
    const VENDOR_TABLE_LEN: usize = 3 * 0x38;
    /// The size of 3.0's _UnknownApp record and the word after it.
    const UNKNOWN_APP_LEN: usize = 0x50;
    /// A chained-fixup pointer keeps loader data in its top byte, where
    /// `fill` goes so masked pointers change with it.
    const FIXUP_META_SHIFT: u32 = 56;

    /// D3DMDetectApplication's loop over the named games:
    /// `xorl %rNd, %rNd; leaq list(%rip), %r12`, a body, then
    /// `addq $stride, %rN; cmpq $size, %rN; jne` back to the body, its
    /// counter %r13 in 3.0 and 4.0b3 and %r14 in 4.0b4.
    const LEAQ_RIP_R12: [u8; 3] = [0x4C, 0x8D, 0x25];
    /// `movq %r12, %rdi; nop`
    const LOOP_BODY: [u8; 4] = [0x4C, 0x89, 0xE7, 0x90];
    /// The counters' low three bits: %r13's and %r14's.
    pub(crate) const R13: u8 = 5;
    pub(crate) const R14: u8 = 6;
    /// `cmpl $12, 0x14(%rbx); jne +8`, then `movq $0x106b, vendor(%rbx)`
    /// with the vendor's offset after its first three bytes: how D3DMetal
    /// gives a named game of Apple's kind Apple's vendor.
    const APPLE_KIND_CHECK: [u8; 6] = [0x83, 0x7B, 0x14, 0x0C, 0x75, 0x08];
    const APPLE_VENDOR_STORE: [u8; 3] = [0x48, 0xC7, 0x43];
    const APPLE_VENDOR_ID: [u8; 4] = [0x6B, 0x10, 0, 0];

    /// Where each part of a [`named_loop`] starts: the `xorl`, the `leaq`'s
    /// REX prefix and its end, the `addq`, the `cmpq`, the list's size and
    /// the `jne`.
    pub(crate) const NAMED_LOOP_XORL: usize = 0;
    pub(crate) const NAMED_LOOP_LEAQ: usize = 3;
    pub(crate) const NAMED_LOOP_LEAQ_END: usize = 10;
    pub(crate) const NAMED_LOOP_ADDQ: usize = 14;
    pub(crate) const NAMED_LOOP_CMPQ: usize = 18;
    pub(crate) const NAMED_LOOP_SIZE: usize = 21;
    pub(crate) const NAMED_LOOP_JNE: usize = 25;

    /// The loop over `count` named entries of `stride` bytes, counting in
    /// %r13, whose list sits `displacement` bytes past the end of its
    /// `leaq`.
    pub(crate) fn named_loop(stride: usize, count: usize, displacement: i32) -> Vec<u8> {
        named_loop_in(R13, stride, count, displacement)
    }

    /// [`named_loop`] counting in the register whose low three bits are
    /// `counter`, of %r8 to %r15.
    pub(crate) fn named_loop_in(
        counter: u8,
        stride: usize,
        count: usize,
        displacement: i32,
    ) -> Vec<u8> {
        use d3dmetal_shape as s;
        let xorl = [0x45, 0x31, 0xC0 | counter << 3 | counter];
        let addq = [0x49, 0x83, 0xC0 | counter];
        let cmpq = [0x49, 0x81, 0xF8 | counter];
        let back = LOOP_BODY.len() + addq.len() + 1 + cmpq.len() + 4 + 2;
        [
            &xorl[..],
            &LEAQ_RIP_R12,
            &displacement.to_le_bytes(),
            &LOOP_BODY,
            &addq,
            &[u8::try_from(stride).expect("a stride fits a byte")],
            &cmpq,
            &u32::try_from(stride * count)
                .expect("a list fits 32 bits")
                .to_le_bytes(),
            &[s::JNE_REL8, (back as i8).wrapping_neg() as u8],
        ]
        .concat()
    }

    /// A pointer to file offset `target`, as image_of maps addresses.
    fn fixup(target: usize, fill: u8) -> [u8; 8] {
        (target as u64 | u64::from(fill) << FIXUP_META_SHIFT).to_le_bytes()
    }

    /// Where `needle` first occurs in `haystack`.
    fn position(haystack: &[u8], needle: &[u8]) -> usize {
        haystack
            .windows(needle.len())
            .position(|w| w == needle)
            .expect("the fixture holds the string")
    }

    /// 4.0's vendor table with NVAPI driver number `driver`, its pointers
    /// made by `ptr`.
    fn d3dmetal_vendor_table(driver: u32, ptr: &dyn Fn(&[u8]) -> [u8; 8]) -> Vec<u8> {
        use d3dmetal_shape as s;
        let none = [0; s::POINTER];
        let entry = |vendor: [u8; 8],
                     provider: &[u8],
                     driver: &[u8],
                     version: u64,
                     branch: [u8; 8],
                     device: u64,
                     description: &[u8]| {
            [
                &vendor[..],
                &ptr(provider),
                &ptr(driver),
                &version.to_le_bytes(),
                &branch,
                &device.to_le_bytes(),
                &ptr(description),
            ]
            .concat()
        };
        // Only NVIDIA's entry has a driver number and a branch.
        [
            entry(
                s::AMD_VENDOR,
                AMD_PROVIDER,
                AMD_DRIVER,
                0,
                none,
                0x66AF,
                COMPATIBILITY_MODE,
            ),
            entry(
                s::NVIDIA_VENDOR,
                s::NVIDIA_PROVIDER,
                d3dmetal_original::DRIVER_STRING,
                u64::from(driver),
                ptr(NVIDIA_BRANCH),
                d3dmetal_original::TABLE_DEVICE_ID,
                COMPATIBILITY_MODE,
            ),
            entry(
                s::APPLE_VENDOR,
                APPLE_PROVIDER,
                APPLE_DRIVER,
                0,
                none,
                0,
                APPLE_PROVIDER,
            ),
        ]
        .concat()
    }

    /// 3.0's _UnknownApp record, its pointers made by `ptr`.
    fn d3dmetal_unknown_app(ptr: &dyn Fn(&[u8]) -> [u8; 8]) -> Vec<u8> {
        use d3dmetal_shape as s;
        [
            &ptr(UNKNOWN_APP)[..],
            &s::UNKNOWN_APP_PROFILE,
            &s::AMD_VENDOR,
            &d3dmetal_3_original::DEFAULT_DEVICE_ID.to_le_bytes(),
            &ptr(COMPATIBILITY_MODE),
            &[0; 8],
        ]
        .concat()
    }

    /// The games `build` names, its pointers made by `ptr`.
    fn d3dmetal_named(build: D3dmetalBuild, ptr: &dyn Fn(&[u8]) -> [u8; 8]) -> Vec<u8> {
        use d3dmetal_shape as s;
        let mut list = Vec::new();
        for (i, exe) in NAMED_EXES.iter().enumerate() {
            let apple_kind = i == 1;
            let name = [exe.as_bytes(), b"\0"].concat();
            let (len, vendor_at, _) = named_layout(build);
            let mut entry = vec![0; len];
            entry[..s::POINTER].copy_from_slice(&ptr(&name));
            entry[NAME_LEN_AT..NAME_LEN_AT + 8].copy_from_slice(&(exe.len() as u64).to_le_bytes());
            if apple_kind {
                entry[NAMED_KIND_AT..NAMED_KIND_AT + 4].copy_from_slice(&APPLE_KIND.to_le_bytes());
            }
            let (vendor, device) = if apple_kind {
                (s::AMD_VENDOR, NAMED_APPLE_KIND_DEVICE)
            } else {
                (s::NVIDIA_VENDOR, u64::from(NAMED_NVIDIA_DEVICE))
            };
            match build {
                D3dmetalBuild::V4b3 | D3dmetalBuild::V4b4 => {
                    entry[vendor_at..].copy_from_slice(&vendor);
                }
                D3dmetalBuild::V3 => {
                    entry[NAMED_VENDOR_V3..NAMED_DEVICE_V3].copy_from_slice(&vendor);
                    entry[NAMED_DEVICE_V3..NAMED_DESCRIPTION_V3]
                        .copy_from_slice(&device.to_le_bytes());
                    entry[NAMED_DESCRIPTION_V3..].copy_from_slice(&ptr(COMPATIBILITY_MODE));
                }
            }
            list.extend(entry);
        }
        list
    }

    /// A D3DMetal image of `build`, as Apple ships it, its code after `pad`
    /// bytes and `fill` in every byte a context masks.
    pub(crate) fn d3dmetal_image(build: D3dmetalBuild, pad: usize, fill: u8) -> Vec<u8> {
        let thin = d3dmetal_x86_64_image(build, pad, fill);
        match build {
            // Its arm64 code moves by as much, in whole instructions.
            D3dmetalBuild::V4b4 => crate::macho::testing::universal(&[
                thin,
                d3dmetal_arm64_image(&d3dmetal_arm64_text(pad / ARM64_WORD, fill), fill),
            ]),
            D3dmetalBuild::V4b3 | D3dmetalBuild::V3 => thin,
        }
    }

    /// The x86_64 binary of `build`, alone; for 4.0b4, its x86_64 slice.
    pub(crate) fn d3dmetal_x86_64_image(build: D3dmetalBuild, pad: usize, fill: u8) -> Vec<u8> {
        d3dmetal_thin_image(build, &d3dmetal_text(build, pad, fill), fill)
    }

    /// The size of an arm64 instruction.
    const ARM64_WORD: usize = 4;

    /// A D3DMetal image of `build` whose x86_64 code is `text`, followed by
    /// the loop over the games it names and a loop of the same shape over
    /// its vendor table or record, whose entries name no game. 4.0b4's is
    /// a universal file of that and [`d3dmetal_arm64_image`].
    pub(crate) fn d3dmetal_image_with(build: D3dmetalBuild, text: &[u8], fill: u8) -> Vec<u8> {
        let thin = d3dmetal_thin_image(build, text, fill);
        match build {
            D3dmetalBuild::V4b4 => crate::macho::testing::universal(&[
                thin,
                d3dmetal_arm64_image(&d3dmetal_arm64_text(0, fill), fill),
            ]),
            D3dmetalBuild::V4b3 | D3dmetalBuild::V3 => thin,
        }
    }

    /// The layout of `build`'s named games: the entries' size, where they
    /// keep their vendor, and the loop's counter.
    pub(crate) fn named_layout(build: D3dmetalBuild) -> (usize, usize, u8) {
        match build {
            D3dmetalBuild::V3 => (NAMED_LEN_V3, NAMED_VENDOR_V3, R13),
            D3dmetalBuild::V4b3 => (NAMED_LEN_V4B3, NAMED_VENDOR_V4B3, R13),
            D3dmetalBuild::V4b4 => (NAMED_LEN_V4B4, NAMED_VENDOR_V4B4, R14),
        }
    }

    /// D3DMetal's check of a named game's kind and its store of Apple's
    /// vendor at `vendor` in it.
    pub(crate) fn apple_vendor_store(vendor: usize) -> Vec<u8> {
        [
            &APPLE_KIND_CHECK[..],
            &APPLE_VENDOR_STORE,
            &[u8::try_from(vendor).expect("an offset fits a byte")],
            &APPLE_VENDOR_ID,
        ]
        .concat()
    }

    /// [`d3dmetal_image_with`]'s x86_64 binary alone; 4.0b4's slice.
    pub(crate) fn d3dmetal_thin_image(build: D3dmetalBuild, text: &[u8], fill: u8) -> Vec<u8> {
        let (stride, vendor, counter) = named_layout(build);
        let (record_len, place) = if build.has_vendor_table() {
            (VENDOR_TABLE_LEN, DATA_CONST)
        } else {
            (UNKNOWN_APP_LEN, DATA)
        };
        let mut code = text.to_vec();
        let leaq_end = code.len() + NAMED_LOOP_LEAQ_END;
        code.extend(named_loop_in(counter, stride, NAMED_EXES.len(), 0));
        let other_leaq_end = code.len() + NAMED_LOOP_LEAQ_END;
        code.extend(named_loop(record_len, 1, 0));
        code.extend(apple_vendor_store(vendor));
        code.extend([INT3; 16]);
        let strings = d3dmetal_cstrings(build);
        let data_len = record_len + stride * NAMED_EXES.len();
        let at = crate::macho::testing::section_offsets(&[code.len(), strings.len(), data_len]);
        let (code_at, strings_at, data_at) = (at[0], at[1], at[2]);
        for (end, list) in [(leaq_end, data_at + record_len), (other_leaq_end, data_at)] {
            let displacement = list as i64 - (code_at + end) as i64;
            code[end - 4..end].copy_from_slice(
                &i32::try_from(displacement)
                    .expect("the list is near the code")
                    .to_le_bytes(),
            );
        }
        let ptr = |s: &[u8]| fixup(strings_at + position(&strings, s), fill);
        let mut data = if build.has_vendor_table() {
            d3dmetal_vendor_table(build.driver(), &ptr)
        } else {
            d3dmetal_unknown_app(&ptr)
        };
        assert_eq!(data.len(), record_len, "the record has its size");
        data.extend(d3dmetal_named(build, &ptr));
        let sections = [
            (TEXT.0, TEXT.1, &code[..]),
            (CSTRING.0, CSTRING.1, &strings),
            (place.0, place.1, &data),
        ];
        match build {
            D3dmetalBuild::V4b4 => asking_d3dmetal(&sections),
            D3dmetalBuild::V4b3 | D3dmetalBuild::V3 => crate::macho::testing::image_of(&sections),
        }
    }

    /// An image of `sections` that asks for its variable through one
    /// pointer, as GPTK 4.0 beta 4's D3DMetal does.
    fn asking_d3dmetal(sections: &[(&str, &str, &[u8])]) -> Vec<u8> {
        use crate::macho::testing::{POINTERS, empty_pointers, image_of, with_pointers};
        let pointers = empty_pointers(1);
        let with_place = [sections, &[(POINTERS.0, POINTERS.1, &pointers)]].concat();
        with_pointers(&image_of(&with_place), &[D3DMETAL_ASKS.1])
    }

    /// `nop`, which fills arm64 code between functions.
    const ARM64_NOP: u32 = 0xD503_201F;
    /// Where the free bits of a conditional branch's offset, an `adrp`'s
    /// page and an `ldr`'s offset start: `fill` goes there.
    const B_COND_OFFSET_SHIFT: u32 = 5;
    const ADRP_PAGE_SHIFT: u32 = 5;
    const LDR_OFFSET_SHIFT: u32 = 10;

    /// 4.0b4's arm64 NVAPI functions, after `pad` words of `nop`, with
    /// `fill` in the free bits of every word a context or site masks.
    pub(crate) fn d3dmetal_arm64_text(pad: usize, fill: u8) -> Vec<u8> {
        use a64::*;
        let fill = u32::from(fill);
        let b_ne = B_NE | fill << B_COND_OFFSET_SHIFT;
        let load = [
            ADRP_X8 | fill << ADRP_PAGE_SHIFT,
            LDR_D0_X8 | fill << LDR_OFFSET_SHIFT,
            STUR_D0_X1_4,
        ];
        let words = [
            &vec![ARM64_NOP; pad][..],
            // The end of the function before.
            &[RET],
            // NvAPI_GetDisplayDriverVersion
            &[
                LDR_W8_X1,
                SUB_W8_0X10000,
                CMP_W8_0X8C,
                b_ne,
                STR_X18_PRE,
                MOV_W0_0,
            ],
            &load,
            &arm64_original_branch(),
            &[STUR_X8_X1_C],
            &ADAPTER,
            &[STUR_X8_X1_4C, LDR_X18_POST, RET, MOV_W0_MINUS_1, RET],
            // NvAPI_SYS_GetDriverAndBranchVersion
            &arm64_original_sys(),
            &[RET],
            // NvAPI_GPU_GetArchInfo
            &ARCH_INFO_CHECK,
            &[b_ne, STR_X18_PRE, MOV_W0_0],
            &load,
            &REVISION,
            &[LDR_X18_POST, RET, MOV_W0_MINUS_1, RET],
            &[ARM64_NOP; 4],
        ]
        .concat();
        bytes(&words)
    }

    /// 4.0b4's arm64 slice with code `text`: its strings, with the name
    /// NvAPI_GPU_GetFullName copies, and its vendor table.
    pub(crate) fn d3dmetal_arm64_image(text: &[u8], fill: u8) -> Vec<u8> {
        let strings = [
            &d3dmetal_cstrings(D3dmetalBuild::V4b4)[..],
            d3dmetal_shape::BEFORE_ARM64_NAME,
            d3dmetal_original::NVAPI_NAME,
            b"\0",
        ]
        .concat();
        let at =
            crate::macho::testing::section_offsets(&[text.len(), strings.len(), VENDOR_TABLE_LEN]);
        let ptr = |s: &[u8]| fixup(at[1] + position(&strings, s), fill);
        let table = d3dmetal_vendor_table(d3dmetal_4b4_original::DRIVER, &ptr);
        crate::macho::testing::for_cpu(
            asking_d3dmetal(&[
                (TEXT.0, TEXT.1, text),
                (CSTRING.0, CSTRING.1, &strings),
                (DATA_CONST.0, DATA_CONST.1, &table),
            ]),
            crate::macho::CPU_TYPE_ARM64,
        )
    }
}

/// The 4.0b3 site holding NVIDIA's device id in D3DMetal's vendor table.
/// Games see reads the other entries around it.
pub(crate) const D3DMETAL_TABLE_DEVICE: &str = "vendor table device id";
/// The 3.0 site holding the device id of the record games get unless
/// Apple names them. Games see reads the rest of the record around it.
pub(crate) const D3DMETAL_DEFAULT_DEVICE: &str = "default device id";
/// The 3.0 site holding the one driver string DXGI writes for every vendor.
pub(crate) const D3DMETAL_DXGI_DRIVER: &str = "DXGI driver string";

/// Driver version win32u.so writes for NVIDIA cards (NVIDIA 560.94).
pub(crate) const WIN32U_ORIGINAL_DRIVER: &[u8] = b"35.0.15.6094\0";

/// win32u.so: DriverVersion of the adapter. The string occurs once in the
/// file, so it is found by search and holds for every build that has it.
pub(crate) fn win32u(identity: &GpuIdentity, earlier: &[EarlierIdentity]) -> Result<Vec<Site>> {
    Ok(vec![Site::new(
        "driver version",
        Locator::Unique,
        Pattern::exact(WIN32U_ORIGINAL_DRIVER),
        identity.driver_string_bytes()?,
        earlier_forms(earlier, None, GpuIdentity::driver_string_bytes)?,
    )])
}

/// What D3DMetal 4.0b3 ships with.
pub(crate) mod d3dmetal_original {
    pub(crate) const DRIVER: u32 = 57_602;
    pub(crate) const NVAPI_NAME: &[u8; 8] = b"RTX 4090";
    pub(crate) const BRANCH: &[u8; 8] = b"r616_41\0";
    pub(crate) const DRIVER_STRING: &[u8] = b"32.0.16.1656\0";
    /// The RTX 4090's PCI device id.
    pub(crate) const TABLE_DEVICE_ID: u64 = 0x2684;
    pub(crate) const ARCHITECTURE: u32 = crate::identity::arch::AD100;
    pub(crate) const IMPLEMENTATION: u32 = crate::identity::arch::AD104;
}

/// `movq $imm32, 0x4(%rdx)`
const MOVQ_IMM_TO_RDX_4: [u8; 4] = [0x48, 0xC7, 0x42, 0x04];
/// `movl $imm32, (%rcx)`
const MOVL_IMM_TO_RCX: [u8; 2] = [0xC7, 0x01];
/// `movl $imm32, disp8(%rdx)`
const MOVL_IMM_TO_RDX_DISP8: [u8; 2] = [0xC7, 0x42];

/// The code and data around D3DMetal's sites, read from the disassembly of
/// 4.0b3 and 3.0. Each run is the shortest found exactly once in both
/// builds, with jump offsets and pointers masked, and with any other
/// site's bytes masked too, since a patch changes them. A run named for one
/// build is code or data the other does not have.
mod d3dmetal_shape {
    /// `movl $-1, %eax`: NVAPI's error, set before a check.
    pub(super) const MOVL_MINUS_ONE_EAX: [u8; 5] = [0xB8, 0xFF, 0xFF, 0xFF, 0xFF];
    /// `cmpl $0x1008c, (%rdx)`: NV_DISPLAY_DRIVER_VERSION's version.
    pub(super) const CMPL_DISPLAY_VERSION: [u8; 6] = [0x81, 0x3A, 0x8C, 0x00, 0x01, 0x00];
    pub(super) const JE_REL8: u8 = 0x74;
    pub(super) const JNE_REL8: u8 = 0x75;
    pub(super) const RET: u8 = 0xC3;
    /// `xorl %eax, %eax; retq`: NVAPI_OK.
    pub(super) const RETURN_OK: [u8; 3] = [0x31, 0xC0, 0xC3];
    /// `movq %rax, (%rdx)`
    pub(super) const MOVQ_RAX_TO_RDX: [u8; 3] = [0x48, 0x89, 0x02];
    /// `movq %rax, 0x4(%rdx)`
    pub(super) const MOVQ_RAX_TO_RDX_4: [u8; 4] = [0x48, 0x89, 0x42, 0x04];
    /// `movq %rax, 0xc(%rdx)`: the branch of NV_DISPLAY_DRIVER_VERSION.
    pub(super) const MOVQ_RAX_TO_RDX_C: [u8; 4] = [0x48, 0x89, 0x42, 0x0C];
    /// `movq %rax, 0x4c(%rdx)`: its adapter string.
    pub(super) const MOVQ_RAX_TO_RDX_4C: [u8; 4] = [0x48, 0x89, 0x42, 0x4C];
    /// The adapter string NvAPI_GetDisplayDriverVersion writes.
    pub(super) const ADAPTER: &[u8; 8] = b"Adapter\0";
    /// `movb $0, 0x8(%rdx)`: the NUL after the NVAPI name.
    pub(super) const MOVB_NUL_TO_RDX_8: [u8; 4] = [0xC6, 0x42, 0x08, 0x00];
    /// `movl (%rdx), %ecx`: the version of NV_GPU_ARCH_INFO.
    pub(super) const MOVL_RDX_TO_ECX: [u8; 2] = [0x8B, 0x0A];
    /// `cmpl $imm32, %ecx`
    pub(super) const CMPL_ECX: [u8; 2] = [0x81, 0xF9];
    /// NV_GPU_ARCH_INFO's versions 2 and 1.
    pub(super) const ARCH_INFO_V2: [u8; 4] = [0x10, 0x00, 0x02, 0x00];
    pub(super) const ARCH_INFO_V1: [u8; 4] = [0x10, 0x00, 0x01, 0x00];
    /// `movl $0xa1, 0xc(%rdx)`: the chip revision, which no site changes.
    pub(super) const MOVL_REVISION: [u8; 7] = [0xC7, 0x42, 0x0C, 0xA1, 0x00, 0x00, 0x00];

    /// 4.0b3's vendor table: a 64-bit vendor id, pointers to the provider
    /// name and driver string, the NVAPI driver number, a pointer to the
    /// branch, the device id and a pointer to the description; AMD's
    /// entry, then NVIDIA's, then Apple's.
    pub(super) const AMD_VENDOR: [u8; 8] = 0x1002u64.to_le_bytes();
    pub(super) const NVIDIA_VENDOR: [u8; 8] = 0x10DEu64.to_le_bytes();
    pub(super) const APPLE_VENDOR: [u8; 8] = 0x106Bu64.to_le_bytes();
    /// AMD's entry has no driver number or branch.
    pub(super) const AMD_NO_NVAPI: [u8; 16] = [0; 16];
    pub(super) const AMD_DEVICE: [u8; 8] = 0x66AFu64.to_le_bytes();
    pub(super) const POINTER: usize = 8;

    /// 4.0b3's strings around NVIDIA's driver string: its provider name
    /// before, the branch's third copy (which no site changes) and Apple's
    /// provider name after.
    pub(super) const NVIDIA_PROVIDER: &[u8] = b"NVIDIA\0";
    pub(super) const AFTER_NVIDIA_DRIVER: &[u8] = b"r616_41\0Apple\0";

    /// 4.0b4's arm64 strings before the "RTX 4090" NvAPI_GPU_GetFullName
    /// copies: the last NVAPI entry point's name.
    pub(super) const BEFORE_ARM64_NAME: &[u8] = b"NvAPI_Dummy\0";

    /// 3.0's strings around its one driver string: the registry value
    /// names it is written under, and the next.
    pub(super) const DRIVER_VERSION_VALUE: &[u8] = b"DriverVersion\0";
    pub(super) const PROVIDER_NAME_VALUE: &[u8] = b"ProviderName\0";

    /// 3.0's _UnknownApp record up to its device id: a pointer to the
    /// name, then the profile Apple sets for games it does not name, then
    /// AMD's vendor id.
    pub(super) const UNKNOWN_APP_PROFILE: [u8; 40] = [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0,
        1, 1, 0, 0, 0, 0, 0, 0, 0, 0,
    ];
}

/// Where D3DMetal keeps each kind of site.
const TEXT: (&str, &str) = ("__TEXT", "__text");
const CSTRING: (&str, &str) = ("__TEXT", "__cstring");
const DATA_CONST: (&str, &str) = ("__DATA", "__const");
const DATA: (&str, &str) = ("__DATA", "__data");

/// One run of a context: bytes that must be there, or any `n` bytes.
enum Run<'a> {
    Is(&'a [u8]),
    Any(usize),
}

/// The pattern of `runs`, in order.
fn shape(runs: &[Run]) -> Pattern {
    let mut bytes = Vec::new();
    let mut any = Vec::new();
    for run in runs {
        match run {
            Run::Is(b) => bytes.extend_from_slice(b),
            Run::Any(n) => {
                any.push(bytes.len()..bytes.len() + n);
                bytes.resize(bytes.len() + n, 0);
            }
        }
    }
    Pattern::masked(&bytes, &any)
}

/// A site in `place`, between `before` and `after`.
fn between(place: (&'static str, &'static str), before: &[Run], after: &[Run]) -> Locator {
    Locator::Context {
        segment: place.0,
        section: place.1,
        before: shape(before),
        after: shape(after),
    }
}

/// A site's form for an identity.
type Form = fn(&GpuIdentity) -> Result<Vec<u8>>;
/// Label, field an earlier tool may have left alone, where it is, original
/// bytes, and form.
type Spec = (&'static str, Option<Field>, Locator, Vec<u8>, Form);

/// A [`Spec`] whose original bytes may have bits free.
type MaskedSpec = (&'static str, Option<Field>, Locator, Pattern, Form);

fn masked_spec((label, field, locator, original, form): Spec) -> MaskedSpec {
    (label, field, locator, Pattern::exact(&original), form)
}

/// `specs`, each found in the slice of a universal file built for `cpu`.
fn in_slice(cpu: u32, specs: impl IntoIterator<Item = MaskedSpec>) -> Vec<MaskedSpec> {
    specs
        .into_iter()
        .map(|(label, field, locator, original, form)| {
            let within = Box::new(locator);
            (
                label,
                field,
                Locator::InSlice { cpu, within },
                original,
                form,
            )
        })
        .collect()
}

fn sites_of(
    identity: &GpuIdentity,
    earlier: &[EarlierIdentity],
    specs: Vec<Spec>,
) -> Result<Vec<Site>> {
    masked_sites_of(
        identity,
        earlier,
        specs.into_iter().map(masked_spec).collect(),
    )
}

fn masked_sites_of(
    identity: &GpuIdentity,
    earlier: &[EarlierIdentity],
    specs: Vec<MaskedSpec>,
) -> Result<Vec<Site>> {
    specs
        .into_iter()
        .map(|(label, field, locator, original, form)| {
            Ok(Site::new(
                label,
                locator,
                original,
                form(identity)?,
                earlier_forms(earlier, field, form)?,
            ))
        })
        .collect()
}

/// What D3DMetal 4.0b3 and 3.0 share: NVAPI's display driver number and
/// branch head, chip family and name, found by the same code in both.
/// `driver`, `branch`, `arch` (architecture, implementation) and `name`
/// are the build's original values.
fn d3dmetal_nvapi(driver: u32, branch: &[u8; 8], arch: (u32, u32), name: &[u8; 8]) -> Vec<Spec> {
    use Run::{Any, Is};
    use d3dmetal_shape as s;

    let branch_field = Some(Field::D3DMetalBranch);
    vec![
        (
            "NVAPI display driver version",
            None,
            between(
                TEXT,
                &[
                    Is(&s::MOVL_MINUS_ONE_EAX),
                    Is(&s::CMPL_DISPLAY_VERSION),
                    Is(&[s::JNE_REL8]),
                    Any(1),
                ],
                &[Is(&MOVABS_RAX), Any(8), Is(&s::MOVQ_RAX_TO_RDX_C)],
            ),
            [&MOVQ_IMM_TO_RDX_4[..], &driver.to_le_bytes()].concat(),
            |id| Ok([&MOVQ_IMM_TO_RDX_4[..], &id.driver.nvapi().to_le_bytes()].concat()),
        ),
        (
            "NVAPI display driver branch",
            branch_field,
            between(
                TEXT,
                &[
                    Is(&s::CMPL_DISPLAY_VERSION),
                    Is(&[s::JNE_REL8]),
                    Any(1),
                    Is(&MOVQ_IMM_TO_RDX_4),
                    Any(4),
                ],
                &[Is(&s::MOVQ_RAX_TO_RDX_C)],
            ),
            [&MOVABS_RAX[..], branch].concat(),
            |id| Ok([&MOVABS_RAX[..], &id.branch_bytes()?].concat()),
        ),
        (
            "NVAPI chip family",
            None,
            between(
                TEXT,
                &[
                    Is(&s::MOVL_RDX_TO_ECX),
                    Is(&s::CMPL_ECX),
                    Is(&s::ARCH_INFO_V2),
                    Is(&[s::JE_REL8]),
                    Any(1),
                    Is(&s::MOVL_MINUS_ONE_EAX),
                    Is(&s::CMPL_ECX),
                    Is(&s::ARCH_INFO_V1),
                    Is(&[s::JNE_REL8]),
                    Any(1),
                ],
                &[
                    Is(&s::MOVQ_RAX_TO_RDX_4),
                    Is(&s::MOVL_REVISION),
                    Is(&s::RETURN_OK),
                ],
            ),
            [
                &MOVABS_RAX[..],
                &arch.0.to_le_bytes(),
                &arch.1.to_le_bytes(),
            ]
            .concat(),
            |id| {
                Ok([
                    &MOVABS_RAX[..],
                    &id.architecture.to_le_bytes(),
                    &id.implementation.to_le_bytes(),
                ]
                .concat())
            },
        ),
        (
            "NVAPI name",
            None,
            // NvAPI_GPU_GetFullName follows another function's `retq`.
            between(
                TEXT,
                &[Is(&[s::RET])],
                &[
                    Is(&s::MOVQ_RAX_TO_RDX),
                    Is(&s::MOVB_NUL_TO_RDX_8),
                    Is(&s::RETURN_OK),
                ],
            ),
            [&MOVABS_RAX[..], name].concat(),
            |id| Ok([&MOVABS_RAX[..], &id.nvapi_name_bytes()?].concat()),
        ),
    ]
}

/// NvAPI_SYS_GetDriverAndBranchVersion's driver number and branch head:
/// `movl $driver, (%rcx); movabsq $branch, %rax; movq %rax, (%rdx)`, right
/// after another function's `retq`, then `end`, the build's code after
/// the store.
fn d3dmetal_sys(driver: u32, branch: &[u8; 8], end: &[u8]) -> Vec<Spec> {
    use Run::{Any, Is};
    use d3dmetal_shape as s;

    // Spec's forms are plain functions, so `end` is matched by building the
    // locators here.
    let version = between(
        TEXT,
        &[Is(&[s::RET])],
        &[Is(&MOVABS_RAX), Any(8), Is(&s::MOVQ_RAX_TO_RDX), Is(end)],
    );
    let head = between(
        TEXT,
        &[Is(&[s::RET]), Is(&MOVL_IMM_TO_RCX), Any(4)],
        &[Is(&s::MOVQ_RAX_TO_RDX), Is(end)],
    );
    vec![
        (
            "NVAPI driver version",
            None,
            version,
            [&MOVL_IMM_TO_RCX[..], &driver.to_le_bytes()].concat(),
            |id| Ok([&MOVL_IMM_TO_RCX[..], &id.driver.nvapi().to_le_bytes()].concat()),
        ),
        (
            "NVAPI driver branch",
            Some(Field::D3DMetalBranch),
            head,
            [&MOVABS_RAX[..], branch].concat(),
            |id| Ok([&MOVABS_RAX[..], &id.branch_bytes()?].concat()),
        ),
    ]
}

/// D3DMetal 4.0b3: NVAPI name, chip family, driver number and branch, and
/// the vendor table's driver number, driver string and device id.
///
/// The NVIDIA entry of the vendor table also points at a third copy of the
/// branch string. It is left alone: no table-indexed read of that field was
/// found in the code that reads the table (DXGIFactory reads the provider
/// name and driver string, DXGIAdapter the device id and the field after it).
pub(crate) fn d3dmetal(identity: &GpuIdentity, earlier: &[EarlierIdentity]) -> Result<Vec<Site>> {
    use d3dmetal_original as og;
    use d3dmetal_shape as s;

    let mut specs = d3dmetal_nvapi(
        og::DRIVER,
        og::BRANCH,
        (og::ARCHITECTURE, og::IMPLEMENTATION),
        og::NVAPI_NAME,
    );
    specs.extend(d3dmetal_sys(og::DRIVER, og::BRANCH, &s::RETURN_OK));
    specs.extend(d3dmetal_4_table(og::DRIVER));
    sites_of(identity, earlier, specs)
}

/// 4.0's vendor table, for a build whose NVAPI driver number is `driver`:
/// NVIDIA's driver number, driver string and device id. The rest of 4.0b3
/// and 4.0b4's original values are the same.
fn d3dmetal_4_table(driver: u32) -> [Spec; 3] {
    use Run::{Any, Is};
    use d3dmetal_original as og;
    use d3dmetal_shape as s;

    // The table entries before NVIDIA's NVAPI driver number: all of AMD's,
    // then NVIDIA's vendor id and its two string pointers.
    let to_nvidia_version = [
        Is(&s::AMD_VENDOR),
        Any(2 * s::POINTER),
        Is(&s::AMD_NO_NVAPI),
        Is(&s::AMD_DEVICE),
        Any(s::POINTER),
        Is(&s::NVIDIA_VENDOR),
        Any(2 * s::POINTER),
    ];
    [
        (
            "vendor table driver version",
            None,
            between(DATA_CONST, &to_nvidia_version, &[]),
            u64::from(driver).to_le_bytes().to_vec(),
            |id| Ok(u64::from(id.driver.nvapi()).to_le_bytes().to_vec()),
        ),
        (
            "vendor table driver string",
            None,
            between(
                CSTRING,
                &[Is(s::NVIDIA_PROVIDER)],
                &[Is(s::AFTER_NVIDIA_DRIVER)],
            ),
            og::DRIVER_STRING.to_vec(),
            |id| id.driver_string_bytes(),
        ),
        (
            D3DMETAL_TABLE_DEVICE,
            Some(Field::D3DMetalTableDeviceId),
            // NVIDIA's entry up to its device id, its driver number masked
            // as a site; then its description and Apple's vendor id.
            between(
                DATA_CONST,
                &[Is(&s::NVIDIA_VENDOR), Any(4 * s::POINTER)],
                &[Any(s::POINTER), Is(&s::APPLE_VENDOR)],
            ),
            og::TABLE_DEVICE_ID.to_le_bytes().to_vec(),
            |id| Ok(u64::from(id.device_id).to_le_bytes().to_vec()),
        ),
    ]
}

/// What D3DMetal 4.0b4 ships with where it differs from 4.0b3: the NVAPI
/// driver number, which both of its slices hold. Its name, branch, chip
/// family, driver string and device id are 4.0b3's.
pub(crate) mod d3dmetal_4b4_original {
    pub(crate) const DRIVER: u32 = 61_656;
}

/// The arm64 instructions D3DMetal 4.0b4's arm64 sites are read and
/// written with, as `as -arch arm64` encodes them.
mod a64 {
    /// The register the sites build their values in.
    pub(super) const X8: u32 = 8;

    const MOVZ_X: u32 = 0xD280_0000;
    const MOVK_X: u32 = 0xF280_0000;
    const MOVZ_W: u32 = 0x5280_0000;
    const MOVK_W: u32 = 0x7280_0000;
    /// Where a move-wide instruction keeps its shift (in 16-bit steps) and
    /// its 16-bit immediate.
    const HW_SHIFT: u32 = 21;
    const IMM16_SHIFT: u32 = 5;
    /// A move-wide instruction's opcode, shift and register: everything
    /// but its immediate.
    pub(super) const MOVE_WIDE_KEEP: u32 = 0xFFE0_001F;

    /// The 16-bit piece `hw` of `value`.
    fn piece(value: u64, hw: u32) -> u32 {
        ((value >> (16 * hw)) & 0xFFFF) as u32
    }

    fn move_wide(op: u32, rd: u32, value: u64, hw: u32) -> u32 {
        op | (hw << HW_SHIFT) | (piece(value, hw) << IMM16_SHIFT) | rd
    }

    /// `movz xd, #piece0; movk xd, #piece1, lsl #16; …` for the pieces
    /// `hws` of `value`, the first a movz.
    pub(super) fn mov_x(rd: u32, value: u64, hws: &[u32]) -> Vec<u32> {
        hws.iter()
            .enumerate()
            .map(|(i, &hw)| move_wide(if i == 0 { MOVZ_X } else { MOVK_X }, rd, value, hw))
            .collect()
    }

    /// `movz wd, #value`, for a value below 0x10000.
    pub(super) fn movz_w(rd: u32, value: u16) -> u32 {
        move_wide(MOVZ_W, rd, u64::from(value), 0)
    }

    /// `movz wd, #lo; movk wd, #hi, lsl #16`: any 32-bit value.
    pub(super) fn mov_w32(rd: u32, value: u32) -> [u32; 2] {
        [
            move_wide(MOVZ_W, rd, u64::from(value), 0),
            move_wide(MOVK_W, rd, u64::from(value), 1),
        ]
    }

    /// `ldr w8, [x1]`: a structure's version.
    pub(super) const LDR_W8_X1: u32 = 0xB940_0028;
    /// `sub w8, w8, #0x10, lsl #12; cmp w8, #0x8c`: is it 0x1008c,
    /// NV_DISPLAY_DRIVER_VERSION's?
    pub(super) const SUB_W8_0X10000: u32 = 0x5140_4108;
    pub(super) const CMP_W8_0X8C: u32 = 0x7102_311F;
    /// `b.ne`, with its offset free.
    pub(super) const B_NE: u32 = 0x5400_0001;
    pub(super) const B_COND_KEEP: u32 = 0xFF00_001F;
    /// `str x18, [sp, #-0x10]!` and `ldr x18, [sp], #0x10`: D3DMetal's
    /// NVAPI functions keep the platform register over their body.
    pub(super) const STR_X18_PRE: u32 = 0xF81F_0FF2;
    pub(super) const LDR_X18_POST: u32 = 0xF841_07F2;
    /// `stp x18, xzr, [sp, #-0x10]!` and `ldp x18, x0, [sp], #0x10`: the
    /// same, with the frame's unused second word holding zero and read
    /// back into x0 as the return value.
    pub(super) const STP_X18_XZR_PRE: u32 = 0xA9BF_7FF2;
    pub(super) const LDP_X18_X0_POST: u32 = 0xA8C1_03F2;
    /// `mov w0, #0`: NVAPI_OK, and `mov w0, #-1`: an error.
    pub(super) const MOV_W0_0: u32 = 0x5280_0000;
    pub(super) const MOV_W0_MINUS_1: u32 = 0x1280_0000;
    pub(super) const RET: u32 = 0xD65F_03C0;
    /// `adrp x8, page`, with the page free.
    pub(super) const ADRP_X8: u32 = 0x9000_0008;
    pub(super) const ADRP_KEEP: u32 = 0x9F00_001F;
    /// `ldr d0, [x8, #off]`, with the offset free.
    pub(super) const LDR_D0_X8: u32 = 0xFD40_0100;
    pub(super) const LDR_OFFSET_KEEP: u32 = 0xFFC0_03FF;
    /// `stur d0, [x1, #0x4]` and `stur x8, [x1, #0x4]`.
    pub(super) const STUR_D0_X1_4: u32 = 0xFC00_4020;
    pub(super) const STUR_X8_X1_4: u32 = 0xF800_4028;
    /// `stur x8, [x1, #0xc]`: the branch of NV_DISPLAY_DRIVER_VERSION, and
    /// `stur x8, [x1, #0x4c]`: its adapter string.
    pub(super) const STUR_X8_X1_C: u32 = 0xF800_C028;
    pub(super) const STUR_X8_X1_4C: u32 = 0xF804_C028;
    /// `str w8, [x0]` and `str x8, [x1]`: NvAPI_SYS_GetDriverAndBranchVersion's
    /// stores of the driver number and the branch.
    pub(super) const STR_W8_X0: u32 = 0xB900_0008;
    pub(super) const STR_X8_X1: u32 = 0xF900_0028;
    /// NvAPI_GPU_GetArchInfo's check of NV_GPU_ARCH_INFO's versions 2 and
    /// 1: `mov w8, #0x10; movk w8, #2, lsl #16; ldr w9, [x1]; cmp w9, w8;
    /// mov w8, #0x10; movk w8, #1, lsl #16; ccmp w9, w8, #4, ne`.
    pub(super) const ARCH_INFO_CHECK: [u32; 7] = [
        0x5280_0208,
        0x72A0_0048,
        0xB940_0029,
        0x6B08_013F,
        0x5280_0208,
        0x72A0_0028,
        0x7A48_1124,
    ];
    /// `mov w8, #0xa1; str w8, [x1, #0xc]`: the chip revision, which no
    /// site changes.
    pub(super) const REVISION: [u32; 2] = [0x5280_1428, 0xB900_0C28];
    /// The adapter string NvAPI_GetDisplayDriverVersion writes, "Adapter",
    /// built in x8.
    pub(super) const ADAPTER: [u32; 4] = [0xD28C_8828, 0xF2AE_0C28, 0xF2CC_AE88, 0xF2E0_0E48];

    /// Each of `words` exactly.
    pub(super) fn exact(words: &[u32]) -> Vec<(u32, u32)> {
        words.iter().map(|&w| (w, u32::MAX)).collect()
    }

    pub(super) fn bytes(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }
}

/// The 16-bit pieces of a 64-bit value: all four.
const ALL_PIECES: [u32; 4] = [0, 1, 2, 3];
/// The pieces of an 8-byte value made of two 32-bit halves, each below
/// 0x10000: the low piece of each half.
const LOW_PIECE_OF_EACH_HALF: [u32; 2] = [0, 2];

/// `id`'s branch built in x8, as four instructions.
fn arm64_branch(id: &GpuIdentity) -> Result<Vec<u32>> {
    Ok(a64::mov_x(
        a64::X8,
        u64::from_le_bytes(id.branch_bytes()?),
        &ALL_PIECES,
    ))
}

/// 4.0b4's branch built in x8, as NvAPI_GetDisplayDriverVersion and
/// NvAPI_SYS_GetDriverAndBranchVersion build it in its arm64 slice.
fn arm64_original_branch() -> Vec<u32> {
    a64::mov_x(
        a64::X8,
        u64::from_le_bytes(*d3dmetal_original::BRANCH),
        &ALL_PIECES,
    )
}

/// The body of 4.0b4's arm64 NvAPI_SYS_GetDriverAndBranchVersion, from
/// keeping x18 to taking it back: its driver number fits one
/// `mov w8, #imm16`.
fn arm64_original_sys() -> Vec<u32> {
    use a64::*;
    const B4_SYS_DRIVER: u16 = d3dmetal_4b4_original::DRIVER as u16;
    [
        &[STR_X18_PRE, movz_w(X8, B4_SYS_DRIVER), STR_W8_X0][..],
        &arm64_original_branch(),
        &[STR_X8_X1, MOV_W0_0, LDR_X18_POST],
    ]
    .concat()
}

/// D3DMetal 4.0b4: a universal file whose x86_64 slice has 4.0b3's code
/// and data with 4.0b4's driver number, and whose arm64 slice has the same
/// data and NVAPI functions of its own. Each slice's sites are found in
/// that slice; a file missing either slice is no 4.0b4.
///
/// In the arm64 slice, NvAPI_GetDisplayDriverVersion and
/// NvAPI_GPU_GetArchInfo load their 8-byte answers from a constant each
/// (`adrp; ldr d0; stur d0`); the site replaces the load with the value
/// built in x8 (`movz; movk; stur x8`), so no constant another function
/// may read changes. NvAPI_SYS_GetDriverAndBranchVersion builds the driver
/// in one `mov w8, #imm16`, which holds no five-digit driver above 655.35:
/// the site is its whole body, which keeps x18 over the body as before but
/// stores and reloads the frame's unused second word as the zero it
/// returns, so the `mov w0, #0` makes room for a two-instruction driver.
/// The name is the "RTX 4090" string NvAPI_GPU_GetFullName copies, which
/// no other code reads.
pub(crate) fn d3dmetal_4b4(
    identity: &GpuIdentity,
    earlier: &[EarlierIdentity],
) -> Result<Vec<Site>> {
    use crate::macho::{CPU_TYPE_ARM64, CPU_TYPE_X86_64};
    use d3dmetal_4b4_original as b4;
    use d3dmetal_original as og;
    use d3dmetal_shape as s;

    let mut x86 = d3dmetal_nvapi(
        b4::DRIVER,
        og::BRANCH,
        (og::ARCHITECTURE, og::IMPLEMENTATION),
        og::NVAPI_NAME,
    );
    x86.extend(d3dmetal_sys(b4::DRIVER, og::BRANCH, &s::RETURN_OK));
    x86.extend(d3dmetal_4_table(b4::DRIVER));
    let mut arm = d3dmetal_arm64_nvapi();
    arm.extend(d3dmetal_4_table(b4::DRIVER).map(masked_spec));
    let mut specs = in_slice(CPU_TYPE_X86_64, x86.into_iter().map(masked_spec));
    specs.extend(in_slice(CPU_TYPE_ARM64, arm));
    masked_sites_of(identity, earlier, specs)
}

/// D3DMetal 4.0b4's arm64 NVAPI sites.
fn d3dmetal_arm64_nvapi() -> Vec<MaskedSpec> {
    use a64::*;
    use d3dmetal_original as og;

    let any_word = (0, 0);
    let move_wide = |word: u32| (word, MOVE_WIDE_KEEP);
    let display_check = [
        (LDR_W8_X1, u32::MAX),
        (SUB_W8_0X10000, u32::MAX),
        (CMP_W8_0X8C, u32::MAX),
        (B_NE, B_COND_KEEP),
        (STR_X18_PRE, u32::MAX),
        (MOV_W0_0, u32::MAX),
    ];
    let constant_load = [
        (ADRP_X8, ADRP_KEEP),
        (LDR_D0_X8, LDR_OFFSET_KEEP),
        (STUR_D0_X1_4, u32::MAX),
    ];
    let og_branch = arm64_original_branch();
    let og_sys = arm64_original_sys();
    let code = |before: Vec<(u32, u32)>, after: Vec<(u32, u32)>| Locator::Context {
        segment: TEXT.0,
        section: TEXT.1,
        before: Pattern::arm64(&before),
        after: Pattern::arm64(&after),
    };
    vec![
        (
            "NVAPI display driver version",
            None,
            code(
                display_check.to_vec(),
                [
                    og_branch.iter().map(|&w| move_wide(w)).collect(),
                    exact(&[STUR_X8_X1_C]),
                ]
                .concat(),
            ),
            Pattern::arm64(&constant_load),
            // The 8 bytes stored are drvVersion and bldChangeListNum; Apple's
            // constant holds 0 in the second, as x86_64's sign-extended
            // `movq $driver` does, so a movz/movk of the low half keeps it.
            |id| {
                let driver = mov_x(X8, u64::from(id.driver.nvapi()), &[0, 1]);
                Ok(bytes(&[&driver[..], &[STUR_X8_X1_4]].concat()))
            },
        ),
        (
            "NVAPI display driver branch",
            Some(Field::D3DMetalBranch),
            code(
                [&display_check[..], &[any_word; 3]].concat(),
                exact(&[&[STUR_X8_X1_C][..], &ADAPTER, &[STUR_X8_X1_4C]].concat()),
            ),
            Pattern::exact(&bytes(&og_branch)),
            |id| Ok(bytes(&arm64_branch(id)?)),
        ),
        (
            "NVAPI driver version and branch",
            None,
            // It follows NvAPI_GetDisplayDriverVersion's error return.
            code(exact(&[MOV_W0_MINUS_1, RET]), exact(&[RET])),
            Pattern::exact(&bytes(&og_sys)),
            |id| {
                Ok(bytes(
                    &[
                        &[STP_X18_XZR_PRE][..],
                        &mov_w32(X8, id.driver.nvapi()),
                        &[STR_W8_X0],
                        &arm64_branch(id)?,
                        &[STR_X8_X1, LDP_X18_X0_POST],
                    ]
                    .concat(),
                ))
            },
        ),
        (
            "NVAPI chip family",
            None,
            code(
                [
                    exact(&ARCH_INFO_CHECK),
                    vec![(B_NE, B_COND_KEEP)],
                    exact(&[STR_X18_PRE, MOV_W0_0]),
                ]
                .concat(),
                exact(&[&REVISION[..], &[LDR_X18_POST, RET]].concat()),
            ),
            Pattern::arm64(&constant_load),
            |id| {
                let fits = |v: u32| u16::try_from(v).is_ok();
                if !fits(id.architecture) || !fits(id.implementation) {
                    return Err(crate::error::Error::Identity {
                        why: format!(
                            "chip family {:#x}/{:#x} does not fit D3DMetal's arm64 code",
                            id.architecture, id.implementation
                        ),
                    });
                }
                let family = u64::from(id.architecture) | (u64::from(id.implementation) << 32);
                let built = mov_x(X8, family, &LOW_PIECE_OF_EACH_HALF);
                Ok(bytes(&[&built[..], &[STUR_X8_X1_4]].concat()))
            },
        ),
        (
            "NVAPI name",
            None,
            between(
                CSTRING,
                &[Run::Is(d3dmetal_shape::BEFORE_ARM64_NAME)],
                &[Run::Is(&[0])],
            ),
            Pattern::exact(og::NVAPI_NAME),
            |id| Ok(id.nvapi_name_bytes()?.to_vec()),
        ),
    ]
}

/// What D3DMetal 3.0 ships with, as CrossOver 26.3 and CrossOver Preview
/// 27's `apple_gptk3` carry it.
pub(crate) mod d3dmetal_3_original {
    pub(crate) const DRIVER: u32 = 56_109;
    pub(crate) const NVAPI_NAME: &[u8; 8] = b"RTX 4090";
    /// The branch, "r560_88-11", is stored as eight bytes, then four more
    /// from its eighth on.
    pub(crate) const BRANCH_HEAD: &[u8; 8] = b"r560_88-";
    pub(crate) const BRANCH_TAIL: &[u8; 4] = b"-11\0";
    /// The one driver string DXGIFactory writes for every vendor.
    pub(crate) const DRIVER_STRING: &[u8] = b"30.0.15.1233\0";
    /// The device id of the application record games get unless Apple
    /// names them: AMD's 0x66AF.
    pub(crate) const DEFAULT_DEVICE_ID: u64 = 0x66AF;
    pub(crate) const ARCHITECTURE: u32 = crate::identity::arch::AD100;
    pub(crate) const IMPLEMENTATION: u32 = crate::identity::arch::AD104;
}

/// Where the second store of the branch begins in each NVAPI structure.
const BRANCH_TAIL_DISPLAY: u8 = 0x13;
const BRANCH_TAIL_SYS: u8 = 0x07;

/// The second store of a branch: the bytes of `branch` from its eighth on,
/// which for a seven-character branch is its terminator, then padding.
fn branch_tail(displacement: u8, id: &GpuIdentity) -> Result<Vec<u8>> {
    let branch = id.branch_bytes()?;
    let mut tail = [0u8; 4];
    tail[0] = branch[crate::identity::BRANCH_LEN];
    Ok([&MOVL_IMM_TO_RDX_DISP8[..], &[displacement], &tail].concat())
}

/// D3DMetal 3.0: NVAPI name, chip family, driver number and branch, the
/// driver string DXGI writes, and the default application record's device
/// id.
///
/// 3.0 has no vendor table. Its vendor comes from the application record
/// (AMD unless nvngx.dll is found) and is left as Apple ships it; the
/// records Apple keeps for named games are left alone too.
pub(crate) fn d3dmetal_3(identity: &GpuIdentity, earlier: &[EarlierIdentity]) -> Result<Vec<Site>> {
    use Run::{Any, Is};
    use d3dmetal_3_original as og;
    use d3dmetal_shape as s;

    let branch = Some(Field::D3DMetalBranch);
    let tail =
        |displacement: u8| [&MOVL_IMM_TO_RDX_DISP8[..], &[displacement], og::BRANCH_TAIL].concat();
    let sys_tail = [&MOVL_IMM_TO_RDX_DISP8[..], &[BRANCH_TAIL_SYS]].concat();
    let mut specs = d3dmetal_nvapi(
        og::DRIVER,
        og::BRANCH_HEAD,
        (og::ARCHITECTURE, og::IMPLEMENTATION),
        og::NVAPI_NAME,
    );
    specs.extend(d3dmetal_sys(og::DRIVER, og::BRANCH_HEAD, &sys_tail));
    specs.extend::<[Spec; 4]>([
        (
            "NVAPI display driver branch end",
            branch,
            between(
                TEXT,
                &[Is(&MOVABS_RAX), Any(8), Is(&s::MOVQ_RAX_TO_RDX_C)],
                &[Is(&MOVABS_RAX), Is(s::ADAPTER), Is(&s::MOVQ_RAX_TO_RDX_4C)],
            ),
            tail(BRANCH_TAIL_DISPLAY),
            |id| branch_tail(BRANCH_TAIL_DISPLAY, id),
        ),
        (
            "NVAPI driver branch end",
            branch,
            between(
                TEXT,
                &[
                    Is(&MOVL_IMM_TO_RCX),
                    Any(4),
                    Is(&MOVABS_RAX),
                    Any(8),
                    Is(&s::MOVQ_RAX_TO_RDX),
                ],
                &[Is(&s::RETURN_OK)],
            ),
            tail(BRANCH_TAIL_SYS),
            |id| branch_tail(BRANCH_TAIL_SYS, id),
        ),
        (
            D3DMETAL_DXGI_DRIVER,
            None,
            between(
                CSTRING,
                &[Is(s::DRIVER_VERSION_VALUE)],
                &[Is(s::PROVIDER_NAME_VALUE)],
            ),
            og::DRIVER_STRING.to_vec(),
            |id| id.driver_string_bytes(),
        ),
        (
            D3DMETAL_DEFAULT_DEVICE,
            Some(Field::D3DMetalTableDeviceId),
            between(
                DATA,
                &[
                    Any(s::POINTER),
                    Is(&s::UNKNOWN_APP_PROFILE),
                    Is(&s::AMD_VENDOR),
                ],
                &[],
            ),
            og::DEFAULT_DEVICE_ID.to_le_bytes().to_vec(),
            |id| Ok(u64::from(id.device_id).to_le_bytes().to_vec()),
        ),
    ]);
    sites_of(identity, earlier, specs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::{CROSSOVER_EARLIER, EarlierIdentity};
    use crate::runner::RunnerKind;

    const ID: GpuIdentity = GpuIdentity::CROSSOVER;

    use crate::patch::Inspection;
    use crate::report::FileState;
    use testing::{D3dmetalBuild, d3dmetal_image, d3dmetal_image_with, d3dmetal_text};

    /// Each D3DMetal build with its sites.
    fn d3dmetal_builds() -> [(D3dmetalBuild, Vec<Site>); 3] {
        [
            (D3dmetalBuild::V4b3, d3dmetal(&ID, &[]).unwrap()),
            (D3dmetalBuild::V3, d3dmetal_3(&ID, &[]).unwrap()),
            (D3dmetalBuild::V4b4, d3dmetal_4b4(&ID, &[]).unwrap()),
        ]
    }

    #[test]
    fn each_d3dmetal_site_is_found_once_whatever_the_masked_bytes_hold() {
        for (build, sites) in d3dmetal_builds() {
            for fill in [0x00, 0xAB] {
                let inspection = Inspection::of(d3dmetal_image(build, 0, fill), &sites);
                assert_eq!(inspection.state, FileState::Original, "{build:?} {fill:#x}");
                assert_eq!(inspection.site_ranges().len(), sites.len());
            }
        }
    }

    #[test]
    fn d3dmetal_s_sites_are_found_again_once_patched() {
        for (build, sites) in d3dmetal_builds() {
            let mut data = d3dmetal_image(build, 0, 0xAB);
            for (site, range) in sites
                .iter()
                .zip(Inspection::of(data.clone(), &sites).site_ranges())
            {
                data[range].copy_from_slice(&site.current);
            }
            assert_eq!(
                Inspection::of(data, &sites).state,
                FileState::Patched,
                "{build:?}"
            );
        }
    }

    #[test]
    fn d3dmetal_code_that_only_moved_is_found_where_it_moved() {
        /// Moves the code, and the sections after it, by a whole section
        /// alignment.
        const MOVED: usize = 0x40;
        for (build, sites) in d3dmetal_builds() {
            let here = Inspection::of(d3dmetal_image(build, 0, 0), &sites).site_ranges();
            let moved = Inspection::of(d3dmetal_image(build, MOVED, 0), &sites);
            assert_eq!(moved.state, FileState::Original, "{build:?}");
            let shifted: Vec<_> = here
                .iter()
                .map(|r| r.start + MOVED..r.end + MOVED)
                .collect();
            assert_eq!(moved.site_ranges(), shifted, "{build:?}");
        }
    }

    #[test]
    fn d3dmetal_code_found_twice_is_refused() {
        for (build, sites) in d3dmetal_builds() {
            let text = d3dmetal_text(build, 0, 0);
            let twice = d3dmetal_image_with(build, &[text.clone(), text].concat(), 0);
            let FileState::Unrecognised { reason, .. } = Inspection::of(twice, &sites).state else {
                panic!("{build:?}: code found twice was accepted");
            };
            assert!(reason.contains("found 2 times"), "{build:?}: {reason}");
        }
    }

    #[test]
    fn each_d3dmetal_build_is_told_by_its_own_layout() {
        let layouts: Vec<Vec<Site>> = d3dmetal_builds().into_iter().map(|(_, s)| s).collect();
        for (index, (build, sites)) in d3dmetal_builds().into_iter().enumerate() {
            let image = d3dmetal_image(build, 0, 0);
            for (other, other_sites) in layouts.iter().enumerate().filter(|(i, _)| *i != index) {
                assert!(
                    matches!(
                        Inspection::of(image.clone(), other_sites).state,
                        FileState::Unrecognised { .. }
                    ),
                    "{build:?} fits layout {other}'s sites"
                );
            }
            let inspection = Inspection::of_layouts(image, &layouts);
            assert_eq!(inspection.layout, index, "{build:?}");
            assert_eq!(inspection.site_ranges().len(), sites.len());
        }
    }

    /// The arm64 forms of [`GpuIdentity::CROSSOVER`] (RTX 5090, 999.99,
    /// r999_99, GB200/GB202), as `as -arch arm64` assembles them.
    const ARM64_DISPLAY_DRIVER: [u32; 3] = [
        0xD290_D3E8, // movz x8, #0x869f
        0xF2A0_0028, // movk x8, #0x1, lsl #16
        0xF800_4028, // stur x8, [x1, #0x4]
    ];
    const ARM64_BRANCH: [u32; 4] = [
        0xD287_2E48, // movz x8, #0x3972 ("r9")
        0xF2A7_2728, // movk x8, #0x3939, lsl #16 ("99")
        0xF2C7_2BE8, // movk x8, #0x395f, lsl #32 ("_9")
        0xF2E0_0728, // movk x8, #0x39, lsl #48 ("9\0")
    ];
    const ARM64_SYS: [u32; 10] = [
        0xA9BF_7FF2, // stp x18, xzr, [sp, #-0x10]!
        0x5290_D3E8, // movz w8, #0x869f
        0x72A0_0028, // movk w8, #0x1, lsl #16
        0xB900_0008, // str w8, [x0]
        0xD287_2E48, // movz x8, #0x3972
        0xF2A7_2728, // movk x8, #0x3939, lsl #16
        0xF2C7_2BE8, // movk x8, #0x395f, lsl #32
        0xF2E0_0728, // movk x8, #0x39, lsl #48
        0xF900_0028, // str x8, [x1]
        0xA8C1_03F2, // ldp x18, x0, [sp], #0x10
    ];
    const ARM64_CHIP_FAMILY: [u32; 3] = [
        0xD280_3608, // movz x8, #0x1b0
        0xF2C0_0048, // movk x8, #0x2, lsl #32
        0xF800_4028, // stur x8, [x1, #0x4]
    ];

    /// The sites of 4.0b4's slice for `cpu`.
    fn slice_sites(sites: &[Site], cpu: u32) -> Vec<&Site> {
        sites
            .iter()
            .filter(|s| matches!(s.locator, Locator::InSlice { cpu: c, .. } if c == cpu))
            .collect()
    }

    #[test]
    fn d3dmetal_4b4_writes_arm64_code_as_the_assembler_does() {
        let sites = d3dmetal_4b4(&ID, &[]).unwrap();
        let arm = slice_sites(&sites, crate::macho::CPU_TYPE_ARM64);
        let form = |label: &str| {
            arm.iter()
                .find(|s| s.label == label)
                .unwrap()
                .current
                .clone()
        };
        assert_eq!(
            form("NVAPI display driver version"),
            a64::bytes(&ARM64_DISPLAY_DRIVER)
        );
        assert_eq!(
            form("NVAPI display driver branch"),
            a64::bytes(&ARM64_BRANCH)
        );
        assert_eq!(
            form("NVAPI driver version and branch"),
            a64::bytes(&ARM64_SYS)
        );
        assert_eq!(form("NVAPI chip family"), a64::bytes(&ARM64_CHIP_FAMILY));
        assert_eq!(form("NVAPI name"), b"RTX 5090");
        // The arm64 slice holds the same data as the x86_64 one.
        assert_eq!(
            form("vendor table driver version"),
            99_999u64.to_le_bytes().to_vec()
        );
        assert_eq!(form("vendor table driver string"), b"32.0.19.9999\0");
        assert_eq!(
            form(D3DMETAL_TABLE_DEVICE),
            0x2B85u64.to_le_bytes().to_vec()
        );
        let x86 = slice_sites(&sites, crate::macho::CPU_TYPE_X86_64);
        assert_eq!((x86.len(), arm.len()), (9, 8));
    }

    #[test]
    fn d3dmetal_4b4_s_original_arm64_code_is_what_its_slice_holds() {
        // The SYS body as 4.0b4 ships it: the driver in one mov.
        assert_eq!(
            arm64_original_sys(),
            [
                0xF81F_0FF2, // str x18, [sp, #-0x10]!
                0x529E_1B08, // mov w8, #0xf0d8
                0xB900_0008, // str w8, [x0]
                0xD286_CE48, // mov x8, #0x3672 ("r6")
                0xF2A6_C628, // movk x8, #0x3631, lsl #16 ("16")
                0xF2C6_8BE8, // movk x8, #0x345f, lsl #32 ("_4")
                0xF2E0_0628, // movk x8, #0x31, lsl #48 ("1\0")
                0xF900_0028, // str x8, [x1]
                0x5280_0000, // mov w0, #0
                0xF841_07F2, // ldr x18, [sp], #0x10
            ]
        );
    }

    #[test]
    fn d3dmetal_4b4_needs_both_slices() {
        use crate::macho::testing::universal;
        let sites = d3dmetal_4b4(&ID, &[]).unwrap();
        let x86 = testing::d3dmetal_image(D3dmetalBuild::V4b3, 0, 0);
        let b4_x86 = testing::d3dmetal_x86_64_image(D3dmetalBuild::V4b4, 0, 0);
        let arm = testing::d3dmetal_arm64_image(&testing::d3dmetal_arm64_text(0, 0), 0);
        for (what, data, why) in [
            ("x86_64 alone", b4_x86.clone(), "has no arm64 binary"),
            ("arm64 alone", arm.clone(), "has no x86_64 binary"),
            (
                "universal x86_64",
                universal(&[b4_x86]),
                "has no arm64 binary",
            ),
            (
                "4.0b3 beside arm64",
                universal(&[x86, arm]),
                "neither the original",
            ),
        ] {
            let FileState::Unrecognised { reason, .. } = Inspection::of(data, &sites).state else {
                panic!("{what} was taken for 4.0b4");
            };
            assert!(reason.contains(why), "{what}: {reason}");
        }
    }

    #[test]
    fn the_made_up_arm64_code_fills_every_field_its_sites_leave_free() {
        let words = |fill| {
            testing::d3dmetal_arm64_text(0, fill)
                .chunks(4)
                .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
                .collect::<Vec<_>>()
        };
        let (plain, filled) = (words(0), words(0xFF));
        let changed: Vec<u32> = plain
            .iter()
            .zip(&filled)
            .filter(|(a, b)| a != b)
            .map(|(a, _)| *a)
            .collect();
        // In each of the two functions that load a value: its check's
        // branch, then the adrp and ldr of the load.
        let one = [a64::B_NE, a64::ADRP_X8, a64::LDR_D0_X8];
        assert_eq!(changed, [one, one].concat());
    }

    #[test]
    fn d3dmetal_4b4_s_arm64_code_found_twice_is_refused() {
        let sites = d3dmetal_4b4(&ID, &[]).unwrap();
        let text = testing::d3dmetal_arm64_text(0, 0);
        let data = crate::macho::testing::universal(&[
            testing::d3dmetal_x86_64_image(D3dmetalBuild::V4b4, 0, 0),
            testing::d3dmetal_arm64_image(&[text.clone(), text].concat(), 0),
        ]);
        let FileState::Unrecognised { reason, .. } = Inspection::of(data, &sites).state else {
            panic!("arm64 code found twice was accepted");
        };
        assert!(reason.contains("in its arm64 slice"), "{reason}");
        assert!(reason.contains("found 2 times"), "{reason}");
    }

    #[test]
    fn d3dmetal_4b4_refuses_a_chip_family_its_arm64_code_cannot_hold() {
        for (architecture, implementation) in [(0x1_0000, 0x2), (0x190, 0x1_0000)] {
            let id = GpuIdentity {
                architecture,
                implementation,
                ..ID
            };
            assert!(
                d3dmetal_4b4(&id, &[]).is_err(),
                "{architecture:#x}/{implementation:#x}"
            );
        }
        let fits = GpuIdentity {
            architecture: 0xFFFF,
            implementation: 0xFFFF,
            ..ID
        };
        assert!(d3dmetal_4b4(&fits, &[]).is_ok());
    }

    #[test]
    fn winemac_code_stores_vendor_device_and_name_then_jumps_to_return() {
        let code = winemac_code(&ID).unwrap();
        assert_eq!(code.len(), WINEMAC_ORIGINAL.len());
        // The bytes the reference tests expect at the site.
        assert_eq!(&code[..10], &[0xC7, 0x83, 0x88, 0, 0, 0, 0xDE, 0x10, 0, 0]);
        assert_eq!(
            &code[10..20],
            &[0xC7, 0x83, 0x8C, 0, 0, 0, 0x85, 0x2B, 0, 0]
        );
        assert_eq!(&code[22..30], b"NVIDIA G");
        assert_eq!(&code[30..34], &[0x48, 0x89, 0x43, 0x08]);
        assert_eq!(&code[44..48], &[0x48, 0x89, 0x43, 0x10]);
        assert_eq!(&code[58..62], &[0x48, 0x89, 0x43, 0x18]);
        assert_eq!(&code[62..64], &[JMP_REL8, 22]);
        // jmp rel8 lands exactly at the end of the site
        let jmp = code.iter().position(|&b| b == JMP_REL8).unwrap();
        assert_eq!(jmp + 2 + code[jmp + 1] as usize, WINEMAC_ORIGINAL.len());
        assert!(code[jmp + 2..].iter().all(|&b| b == NOP));
    }

    #[test]
    fn winemac_original_does_not_match_its_replacement() {
        let code = winemac_code(&ID).unwrap();
        let original = Pattern::masked(&WINEMAC_ORIGINAL, &WINEMAC_ORIGINAL_MASK);
        assert!(original.matches_at(&WINEMAC_ORIGINAL, 0));
        assert!(!original.matches_at(&code, 0));
    }

    #[test]
    fn yaagl_block_code_jumps_back_to_return_zero() {
        let code = yaagl_winemac_code(&GpuIdentity::YAAGL).unwrap();
        assert_eq!(code.len(), YAAGL_WINEMAC_BLOCK.len());
        assert_eq!(&code[6..10], &[0x0DE, 0x10, 0, 0]);
        assert_eq!(&code[16..20], &[0x84, 0x26, 0, 0]);
        assert_eq!(&code[22..30], b"NVIDIA G");
        // jmp from the end of the stores to 17 bytes before the block
        assert_eq!(&code[62..64], &[JMP_REL8, 0xAF]);
        assert_eq!(64 - 81, -(WINEMAC_AFTER.len() as isize));
        assert!(code[64..].iter().all(|&b| b == NOP));
    }

    #[test]
    fn crossover_26_winemac_is_its_own_layout_whatever_the_displacements() {
        use crate::macho::testing::image;
        use crate::patch::Inspection;
        let layouts = winemac_layouts(&ID, CROSSOVER_EARLIER).unwrap();
        for displacement in [0x00, 0x7F] {
            let data = image(&testing::winemac_26_text(displacement), b"");
            let seen = Inspection::of_layouts(data, &layouts);
            assert_eq!(seen.state, crate::FileState::Original, "{displacement:#x}");
            assert_eq!(seen.layout, 1);
        }
        // Preview's file is still judged by Preview's layout.
        let seen = Inspection::of_layouts(image(&testing::winemac_text(), b""), &layouts);
        assert_eq!(seen.state, crate::FileState::Original);
        assert_eq!(seen.layout, 0);
    }

    #[test]
    fn crossover_26_winemac_code_stores_and_returns_within_its_site() {
        let layouts = winemac_layouts(&ID, CROSSOVER_EARLIER).unwrap();
        let site = &layouts.get(1).expect("a layout for CrossOver 26.3")[0];
        let code = &site.current;
        assert_eq!(code.len(), WINEMAC_26_ORIGINAL.len());
        // The stores of Preview's code, then a jmp to the "return 0" right
        // after the site.
        let preview = winemac_code(&ID).unwrap();
        let stores = preview.iter().position(|&b| b == JMP_REL8).unwrap();
        assert_eq!(code[..stores], preview[..stores]);
        let rel = (WINEMAC_26_ORIGINAL.len() - (stores + 2)) as u8;
        assert_eq!(&code[stores..stores + 2], &[JMP_REL8, rel]);
        assert!(code[stores + 2..].iter().all(|&b| b == NOP));
        assert_eq!(site.earlier.len(), CROSSOVER_EARLIER.len());
    }

    /// The word at instruction `index` of `code`.
    fn word(code: &[u8], index: usize) -> u32 {
        let at = index * ARM64_INSTRUCTION;
        u32::from_le_bytes(code[at..at + 4].try_into().unwrap())
    }

    /// Where the PC-relative instruction at `index` of `code` reaches, as
    /// an offset from the start of the site: a literal load's or a `b`'s.
    fn reaches(code: &[u8], index: usize) -> usize {
        let word = word(code, index);
        let units = if word >> 26 == 0b000101 {
            word & 0x03FF_FFFF
        } else {
            (word >> 5) & 0x7_FFFF
        };
        index * ARM64_INSTRUCTION + units as usize * ARM64_INSTRUCTION
    }

    #[test]
    fn arm64_winemac_code_copies_the_name_and_ids_then_branches_past_the_site() {
        for card in [&ID, &GpuIdentity::YAAGL] {
            let code = winemac_arm64_code(card).unwrap();
            let site = WINEMAC_ARM64_ORIGINAL.len() * ARM64_INSTRUCTION;
            assert_eq!(code.len(), site);
            let name = site - (crate::identity::MAX_NAME_LEN + 1);
            assert_eq!(&code[name..], &card.winemac_name().unwrap());
            // Both loads read the name: 16 bytes, then the 8 after them.
            assert_eq!(reaches(&code, 0), name);
            assert_eq!(reaches(&code, 2), name + 16);
            // The ids, each the immediate of its `mov`.
            let imm = |index| ((word(&code, index) >> 5) & 0xFFFF) as u16;
            assert_eq!((imm(4), imm(5)), (card.vendor_id, card.device_id));
            // The branch lands on the first instruction after the site.
            assert_eq!(word(&code, 7) >> 26, 0b000101, "a `b`, not a `bl`");
            assert_eq!(reaches(&code, 7), site);
        }
    }

    /// Every card the engine offers fits the 24 bytes the code copies;
    /// a longer name is refused, never cut short, as on x86_64.
    #[test]
    fn an_arm64_winemac_name_longer_than_the_copy_is_refused() {
        for card in crate::identity::Card::ALL {
            let identity = crate::RunnerKind::CrossOver.identity(card);
            assert!(winemac_arm64_code(identity).is_ok(), "{card:?}");
        }
        // 23 characters, the most that fits: the NUL is the last byte.
        let longest = GpuIdentity {
            name: "NVIDIA GeForce RTX 409X",
            ..ID
        };
        let code = winemac_arm64_code(&longest).unwrap();
        assert_eq!(&code[code.len() - 2..], b"X\0");
        for name in ["NVIDIA GeForce RTX 4080 SUPER", "NVIDIA GeForce RTX 50900"] {
            let error = winemac_arm64_code(&GpuIdentity { name, ..ID }).unwrap_err();
            assert!(
                error.to_string().contains("shorter than 24 bytes"),
                "{name}: {error}"
            );
        }
    }

    #[test]
    fn crossover_arm64_winemac_is_its_own_layout_whatever_the_offsets() {
        use crate::patch::Inspection;
        let layouts = winemac_layouts(&ID, CROSSOVER_EARLIER).unwrap();
        for fill in [0, u32::MAX] {
            let data = testing::arm64_image(&testing::winemac_arm64_text(fill));
            let seen = Inspection::of_layouts(data, &layouts);
            assert_eq!(seen.state, crate::FileState::Original, "{fill:#x}");
            assert_eq!(seen.layout, 2);
        }
    }

    #[test]
    fn an_arm64_winemac_site_on_another_register_is_refused() {
        use crate::patch::Inspection;
        let sites = winemac_arm64(&ID, &[]).unwrap();
        let mut text = testing::winemac_arm64_text(0);
        // `ldr w8, [x25, #0x8c]` where Preview has x26: the stores would
        // land in another struct.
        let site = 16 + WINEMAC_ARM64_BEFORE.len() * ARM64_INSTRUCTION;
        text[site..site + 4].copy_from_slice(&0xB940_8F28u32.to_le_bytes());
        let state = Inspection::of(testing::arm64_image(&text), &sites).state;
        assert!(
            matches!(state, crate::FileState::Unrecognised { .. }),
            "{state:?}"
        );
    }

    #[test]
    fn yaagl_sites_are_found_once_whatever_the_displacements() {
        use crate::macho::testing::image;
        use crate::patch::Inspection;
        let sites = yaagl_winemac(&GpuIdentity::YAAGL, &[]).unwrap();
        for displacement in [0x00, 0x7F] {
            let data = image(&testing::yaagl_winemac_text(displacement), b"");
            assert_eq!(
                Inspection::of(data, &sites).state,
                crate::FileState::Original
            );
        }
    }

    #[test]
    fn win32u_forms_have_the_original_s_length() {
        let sites = win32u(&ID, CROSSOVER_EARLIER).unwrap();
        assert_eq!(sites[0].current, b"32.0.19.9999\0");
        assert_eq!(sites[0].earlier, vec![Some(b"32.0.16.2124\0".to_vec())]);
    }

    #[test]
    fn d3dmetal_earlier_identity_left_branch_and_device_id_original() {
        let sites = d3dmetal(&ID, CROSSOVER_EARLIER).unwrap();
        let site = |label: &str| sites.iter().find(|s| s.label == label).unwrap();
        let branch = site("NVAPI driver branch");
        assert_eq!(&branch.current[2..], b"r999_99\0");
        assert_eq!(branch.earlier, vec![None]);
        let device = site("vendor table device id");
        assert_eq!(device.current, 0x2B85u64.to_le_bytes());
        assert_eq!(device.earlier, vec![None]);
        let number = site("NVAPI driver version");
        assert_eq!(number.current, [0xC7, 0x01, 0x9F, 0x86, 0x01, 0x00]);
        assert_eq!(
            number.earlier,
            vec![Some(vec![0xC7, 0x01, 0xAC, 0xF2, 0x00, 0x00])]
        );
    }

    #[test]
    fn d3dmetal_3_writes_the_branch_whole_and_pads_its_end_with_nul() {
        let sites = d3dmetal_3(&ID, &[]).unwrap();
        let site = |label: &str| sites.iter().find(|s| s.label == label).unwrap();
        for (head, end, displacement) in [
            (
                "NVAPI display driver branch",
                "NVAPI display driver branch end",
                0x13,
            ),
            ("NVAPI driver branch", "NVAPI driver branch end", 0x07),
        ] {
            assert_eq!(&site(head).current[2..], b"r999_99\0");
            // The end store overlaps the head's last byte: the original
            // "r560_88-" then "-11\0" from the eighth byte on.
            assert_eq!(
                site(end).original,
                Pattern::exact(&[0xC7, 0x42, displacement, b'-', b'1', b'1', 0])
            );
            assert_eq!(site(end).current, [0xC7, 0x42, displacement, 0, 0, 0, 0]);
        }
    }

    #[test]
    fn d3dmetal_3_writes_the_dxgi_driver_string_and_the_default_device_id() {
        let sites = d3dmetal_3(&ID, &[]).unwrap();
        let site = |label: &str| sites.iter().find(|s| s.label == label).unwrap();
        let string = site("DXGI driver string");
        assert_eq!(string.original, Pattern::exact(b"30.0.15.1233\0"));
        assert_eq!(string.current, b"32.0.19.9999\0");
        let device = site("default device id");
        assert_eq!(device.original, Pattern::exact(&0x66AFu64.to_le_bytes()));
        assert_eq!(device.current, 0x2B85u64.to_le_bytes());
    }

    #[test]
    fn every_d3dmetal_3_site_is_found_by_context_and_changed_for_another_card() {
        // The RTX 5090 shares no field with the RTX 4090 Apple ships.
        for site in d3dmetal_3(&ID, &[]).unwrap() {
            assert!(
                matches!(site.locator, Locator::Context { .. }),
                "{}",
                site.label
            );
            assert!(
                !site.original.matches_at(&site.current, 0),
                "{}",
                site.label
            );
        }
    }

    #[test]
    fn d3dmetal_3_takes_every_field_of_its_earlier_forms() {
        let other = RunnerKind::CrossOver.identity(crate::identity::Card::Rtx4090);
        let earlier = [EarlierIdentity {
            identity: other.clone(),
            untouched: &[],
        }];
        for site in d3dmetal_3(&ID, &earlier).unwrap() {
            assert!(
                matches!(site.earlier.as_slice(), [Some(_)]),
                "{}",
                site.label
            );
        }
        let device = d3dmetal_3(&ID, &earlier)
            .unwrap()
            .into_iter()
            .find(|s| s.label == "default device id")
            .unwrap();
        assert_eq!(device.earlier, vec![Some(0x2684u64.to_le_bytes().to_vec())]);
    }

    /// Code that leaves exactly room for the jump fits its site; one byte
    /// more does not.
    #[test]
    fn a_jump_back_fits_a_site_exactly_or_is_refused() {
        let exact = then_jump(vec![NOP; 3], 0, 5).unwrap();
        assert_eq!(exact, [NOP, NOP, NOP, JMP_REL8, (-5i8).to_le_bytes()[0]]);
        assert!(then_jump(vec![NOP; 4], 0, 5).is_err());
    }
}

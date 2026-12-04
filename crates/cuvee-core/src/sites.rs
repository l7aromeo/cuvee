//! Patch sites of the binaries the engine knows, each derived from a
//! [`GpuIdentity`] and the list of earlier identities.
//!
//! Why each site exists: a graphics backend presents the GPU as NVIDIA only
//! through DXGI and NVAPI, while Wine tells Windows on its own (device
//! list, EnumDisplayDevices, WMI Win32_VideoController) that it is the
//! Apple GPU. Games that ask Wine hide NVIDIA features such as DLSS.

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
#[cfg(test)]
pub(crate) mod testing {
    use super::*;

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

    /// Data of win32u.so around its driver version string.
    pub(crate) fn win32u_data() -> Vec<u8> {
        let mut data = vec![0u8; 32];
        data.extend(b"35.0.10.1000\0");
        data.extend(WIN32U_ORIGINAL_DRIVER);
        data.extend([0u8; 16]);
        data
    }
}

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
    pub const DRIVER: u32 = 57_602;
    pub const NVAPI_NAME: &[u8; 8] = b"RTX 4090";
    pub const BRANCH: &[u8; 8] = b"r616_41\0";
    pub const DRIVER_STRING: &[u8] = b"32.0.16.1656\0";
    /// The RTX 4090's PCI device id.
    pub const TABLE_DEVICE_ID: u64 = 0x2684;
    pub const ARCHITECTURE: u32 = crate::identity::arch::AD100;
    pub const IMPLEMENTATION: u32 = crate::identity::arch::AD104;
}

/// Addresses in D3DMetal 4.0b3 (x86_64), read from its disassembly.
mod d3dmetal_address {
    /// NvAPI_GetDisplayDriverVersion: `movq $version, 0x4(%rdx)`.
    pub const DISPLAY_DRIVER_VERSION: u64 = 0x17_C585;
    /// NvAPI_GetDisplayDriverVersion: `movabsq $branch, %rax`, stored in
    /// szBuildBranchString (offset 0xc of NV_DISPLAY_DRIVER_VERSION).
    pub const DISPLAY_DRIVER_BRANCH: u64 = 0x17_C58D;
    /// NvAPI_SYS_GetDriverAndBranchVersion: `movl $version, (%rcx)`.
    pub const DRIVER_AND_BRANCH_VERSION: u64 = 0x17_C5AC;
    /// NvAPI_SYS_GetDriverAndBranchVersion: `movabsq $branch, %rax`, stored
    /// in szBuildBranchString.
    pub const DRIVER_AND_BRANCH_BRANCH: u64 = 0x17_C5B2;
    /// NvAPI_GPU_GetArchInfo: `movabsq $(implementation << 32 | architecture), %rax`.
    pub const ARCH_INFO: u64 = 0x17_C5D9;
    /// NvAPI_GPU_GetFullName: `movabsq $name, %rax`.
    pub const FULL_NAME: u64 = 0x17_CC50;
    /// VendorDrivers table: 0x38-byte entries, NVIDIA is entry 1, its NVAPI
    /// version the 64-bit field at 0x18.
    pub const VENDOR_TABLE_NVIDIA_VERSION: u64 = 0x4E_F4E0 + 0x38 + 0x18;
    /// Device id of the NVIDIA table entry (64-bit field at 0x28), which
    /// DXGIAdapter reports when D3DM_DEVICE_ID is not set.
    pub const VENDOR_TABLE_NVIDIA_DEVICE_ID: u64 = 0x4E_F4E0 + 0x38 + 0x28;
    /// Driver string the NVIDIA table entry points at; DXGIFactory writes
    /// it to the registry as DriverVersion.
    pub const DRIVER_STRING: u64 = 0x48_4F8E;
}

/// `movq $imm32, 0x4(%rdx)`
const MOVQ_IMM_TO_RDX_4: [u8; 4] = [0x48, 0xC7, 0x42, 0x04];
/// `movl $imm32, (%rcx)`
const MOVL_IMM_TO_RCX: [u8; 2] = [0xC7, 0x01];
/// `movl $imm32, disp8(%rdx)`
const MOVL_IMM_TO_RDX_DISP8: [u8; 2] = [0xC7, 0x42];

/// A site's form for an identity.
type Form = fn(&GpuIdentity) -> Result<Vec<u8>>;
/// Label, field an earlier tool may have left alone, address, original
/// bytes, and form.
type Spec = (&'static str, Option<Field>, u64, Vec<u8>, Form);

/// The sites `specs` describe, each found at its address.
fn addressed(
    identity: &GpuIdentity,
    earlier: &[EarlierIdentity],
    specs: Vec<Spec>,
) -> Result<Vec<Site>> {
    specs
        .into_iter()
        .map(|(label, field, address, original, form)| {
            Ok(Site::new(
                label,
                Locator::Address(address),
                Pattern::exact(&original),
                form(identity)?,
                earlier_forms(earlier, field, form)?,
            ))
        })
        .collect()
}

/// D3DMetal: NVAPI name, chip family, driver number and branch, and the
/// vendor table's driver number, driver string and device id.
///
/// The NVIDIA entry of the vendor table also points at a third copy of the
/// branch string. It is left alone: no table-indexed read of that field was
/// found in the code that reads the table (DXGIFactory reads the provider
/// name and driver string, DXGIAdapter the device id and the field after it).
pub(crate) fn d3dmetal(identity: &GpuIdentity, earlier: &[EarlierIdentity]) -> Result<Vec<Site>> {
    use d3dmetal_address as at;
    use d3dmetal_original as og;

    let branch = Some(Field::D3DMetalBranch);
    let forms: Vec<Spec> = vec![
        (
            "NVAPI display driver version",
            None,
            at::DISPLAY_DRIVER_VERSION,
            [&MOVQ_IMM_TO_RDX_4[..], &og::DRIVER.to_le_bytes()].concat(),
            |id| Ok([&MOVQ_IMM_TO_RDX_4[..], &id.driver.nvapi().to_le_bytes()].concat()),
        ),
        (
            "NVAPI display driver branch",
            branch,
            at::DISPLAY_DRIVER_BRANCH,
            [&MOVABS_RAX[..], og::BRANCH].concat(),
            |id| Ok([&MOVABS_RAX[..], &id.branch_bytes()?].concat()),
        ),
        (
            "NVAPI driver version",
            None,
            at::DRIVER_AND_BRANCH_VERSION,
            [&MOVL_IMM_TO_RCX[..], &og::DRIVER.to_le_bytes()].concat(),
            |id| Ok([&MOVL_IMM_TO_RCX[..], &id.driver.nvapi().to_le_bytes()].concat()),
        ),
        (
            "NVAPI driver branch",
            branch,
            at::DRIVER_AND_BRANCH_BRANCH,
            [&MOVABS_RAX[..], og::BRANCH].concat(),
            |id| Ok([&MOVABS_RAX[..], &id.branch_bytes()?].concat()),
        ),
        (
            "NVAPI chip family",
            None,
            at::ARCH_INFO,
            [
                &MOVABS_RAX[..],
                &og::ARCHITECTURE.to_le_bytes(),
                &og::IMPLEMENTATION.to_le_bytes(),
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
            at::FULL_NAME,
            [&MOVABS_RAX[..], og::NVAPI_NAME].concat(),
            |id| Ok([&MOVABS_RAX[..], &id.nvapi_name_bytes()?].concat()),
        ),
        (
            "vendor table driver version",
            None,
            at::VENDOR_TABLE_NVIDIA_VERSION,
            u64::from(og::DRIVER).to_le_bytes().to_vec(),
            |id| Ok(u64::from(id.driver.nvapi()).to_le_bytes().to_vec()),
        ),
        (
            "vendor table driver string",
            None,
            at::DRIVER_STRING,
            og::DRIVER_STRING.to_vec(),
            |id| id.driver_string_bytes(),
        ),
        (
            "vendor table device id",
            Some(Field::D3DMetalTableDeviceId),
            at::VENDOR_TABLE_NVIDIA_DEVICE_ID,
            og::TABLE_DEVICE_ID.to_le_bytes().to_vec(),
            |id| Ok(u64::from(id.device_id).to_le_bytes().to_vec()),
        ),
    ];
    addressed(identity, earlier, forms)
}

/// What D3DMetal 3.0 ships with, as CrossOver 26.3 and CrossOver Preview
/// 27's `apple_gptk3` carry it.
pub(crate) mod d3dmetal_3_original {
    pub const DRIVER: u32 = 56_109;
    pub const NVAPI_NAME: &[u8; 8] = b"RTX 4090";
    /// The branch, "r560_88-11", is stored as eight bytes, then four more
    /// from its eighth on.
    pub const BRANCH_HEAD: &[u8; 8] = b"r560_88-";
    pub const BRANCH_TAIL: &[u8; 4] = b"-11\0";
    /// The one driver string DXGIFactory writes for every vendor.
    pub const DRIVER_STRING: &[u8] = b"30.0.15.1233\0";
    /// The device id of the application record games get unless Apple
    /// names them: AMD's 0x66AF.
    pub const DEFAULT_DEVICE_ID: u64 = 0x66AF;
    pub const ARCHITECTURE: u32 = crate::identity::arch::AD100;
    pub const IMPLEMENTATION: u32 = crate::identity::arch::AD104;
}

/// Addresses in D3DMetal 3.0 (x86_64), read from its disassembly.
mod d3dmetal_3_address {
    /// NvAPI_GetDisplayDriverVersion: `movq $version, 0x4(%rdx)`.
    pub const DISPLAY_DRIVER_VERSION: u64 = 0x12_CA2F;
    /// NvAPI_GetDisplayDriverVersion: `movabsq $branch, %rax`, stored in
    /// szBuildBranchString (offset 0xc of NV_DISPLAY_DRIVER_VERSION).
    pub const DISPLAY_DRIVER_BRANCH: u64 = 0x12_CA37;
    /// NvAPI_GetDisplayDriverVersion: `movl $tail, 0x13(%rdx)`, the
    /// branch's bytes from its eighth on.
    pub const DISPLAY_DRIVER_BRANCH_TAIL: u64 = 0x12_CA45;
    /// NvAPI_SYS_GetDriverAndBranchVersion: `movl $version, (%rcx)`.
    pub const DRIVER_AND_BRANCH_VERSION: u64 = 0x12_CAE8;
    /// NvAPI_SYS_GetDriverAndBranchVersion: `movabsq $branch, %rax`.
    pub const DRIVER_AND_BRANCH_BRANCH: u64 = 0x12_CAEE;
    /// NvAPI_SYS_GetDriverAndBranchVersion: `movl $tail, 0x7(%rdx)`.
    pub const DRIVER_AND_BRANCH_BRANCH_TAIL: u64 = 0x12_CAFB;
    /// NvAPI_GPU_GetArchInfo: `movabsq $(implementation << 32 | architecture), %rax`.
    pub const ARCH_INFO: u64 = 0x12_CC5B;
    /// NvAPI_GPU_GetFullName: `movabsq $name, %rax`.
    pub const FULL_NAME: u64 = 0x12_DE83;
    /// The driver string DXGIFactory writes to the registry as
    /// DriverVersion, whatever the vendor.
    pub const DRIVER_STRING: u64 = 0x32_5F7C;
    /// _UnknownApp, the application record of games Apple does not name:
    /// its device id, the 64-bit field at 0x38, which DXGIAdapter reports
    /// when D3DM_DEVICE_ID is not set.
    pub const DEFAULT_DEVICE_ID: u64 = 0x38_B920 + 0x38;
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
    use d3dmetal_3_address as at;
    use d3dmetal_3_original as og;

    let branch = Some(Field::D3DMetalBranch);
    let tail =
        |displacement: u8| [&MOVL_IMM_TO_RDX_DISP8[..], &[displacement], og::BRANCH_TAIL].concat();
    let forms: Vec<Spec> = vec![
        (
            "NVAPI display driver version",
            None,
            at::DISPLAY_DRIVER_VERSION,
            [&MOVQ_IMM_TO_RDX_4[..], &og::DRIVER.to_le_bytes()].concat(),
            |id| Ok([&MOVQ_IMM_TO_RDX_4[..], &id.driver.nvapi().to_le_bytes()].concat()),
        ),
        (
            "NVAPI display driver branch",
            branch,
            at::DISPLAY_DRIVER_BRANCH,
            [&MOVABS_RAX[..], og::BRANCH_HEAD].concat(),
            |id| Ok([&MOVABS_RAX[..], &id.branch_bytes()?].concat()),
        ),
        (
            "NVAPI display driver branch end",
            branch,
            at::DISPLAY_DRIVER_BRANCH_TAIL,
            tail(BRANCH_TAIL_DISPLAY),
            |id| branch_tail(BRANCH_TAIL_DISPLAY, id),
        ),
        (
            "NVAPI driver version",
            None,
            at::DRIVER_AND_BRANCH_VERSION,
            [&MOVL_IMM_TO_RCX[..], &og::DRIVER.to_le_bytes()].concat(),
            |id| Ok([&MOVL_IMM_TO_RCX[..], &id.driver.nvapi().to_le_bytes()].concat()),
        ),
        (
            "NVAPI driver branch",
            branch,
            at::DRIVER_AND_BRANCH_BRANCH,
            [&MOVABS_RAX[..], og::BRANCH_HEAD].concat(),
            |id| Ok([&MOVABS_RAX[..], &id.branch_bytes()?].concat()),
        ),
        (
            "NVAPI driver branch end",
            branch,
            at::DRIVER_AND_BRANCH_BRANCH_TAIL,
            tail(BRANCH_TAIL_SYS),
            |id| branch_tail(BRANCH_TAIL_SYS, id),
        ),
        (
            "NVAPI chip family",
            None,
            at::ARCH_INFO,
            [
                &MOVABS_RAX[..],
                &og::ARCHITECTURE.to_le_bytes(),
                &og::IMPLEMENTATION.to_le_bytes(),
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
            at::FULL_NAME,
            [&MOVABS_RAX[..], og::NVAPI_NAME].concat(),
            |id| Ok([&MOVABS_RAX[..], &id.nvapi_name_bytes()?].concat()),
        ),
        (
            "DXGI driver string",
            None,
            at::DRIVER_STRING,
            og::DRIVER_STRING.to_vec(),
            |id| id.driver_string_bytes(),
        ),
        (
            "default device id",
            Some(Field::D3DMetalTableDeviceId),
            at::DEFAULT_DEVICE_ID,
            og::DEFAULT_DEVICE_ID.to_le_bytes().to_vec(),
            |id| Ok(u64::from(id.device_id).to_le_bytes().to_vec()),
        ),
    ];
    addressed(identity, earlier, forms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::{CROSSOVER_EARLIER, EarlierIdentity};
    use crate::runner::RunnerKind;

    const ID: GpuIdentity = GpuIdentity::CROSSOVER;

    #[test]
    fn the_nvidia_entry_of_d3dmetal_s_vendor_table_is_where_the_build_has_it() {
        // Table at 0x4EF4E0, 0x38-byte entries, NVIDIA second: its NVAPI
        // version at 0x18 and its device id at 0x28 into the entry.
        assert_eq!(d3dmetal_address::VENDOR_TABLE_NVIDIA_VERSION, 0x4E_F530);
        assert_eq!(d3dmetal_address::VENDOR_TABLE_NVIDIA_DEVICE_ID, 0x4E_F540);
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
    fn d3dmetal_3_s_default_device_id_is_the_unknown_app_record_s() {
        // _UnknownApp at 0x38B920; its device id is the field at 0x38.
        assert_eq!(d3dmetal_3_address::DEFAULT_DEVICE_ID, 0x38_B958);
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
    fn every_d3dmetal_3_site_is_addressed_and_changed_for_another_card() {
        // The RTX 5090 shares no field with the RTX 4090 Apple ships.
        for site in d3dmetal_3(&ID, &[]).unwrap() {
            assert!(
                matches!(site.locator, Locator::Address(_)),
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

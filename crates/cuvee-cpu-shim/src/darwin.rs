//! The Mach calls the shim makes, and the Mach-O load commands it reads,
//! which neither `libc` nor `mach2` declares.

use cuvee_cpu::memory::Protection;
use mach2::kern_return::KERN_SUCCESS;
use mach2::vm::{mach_vm_protect, mach_vm_read_overwrite, mach_vm_region};
use mach2::vm_prot::VM_PROT_COPY;
use mach2::vm_region::{VM_REGION_BASIC_INFO_64, vm_region_basic_info_64};

/// The machine context a SA_SIGINFO handler gets: exception state, thread
/// state, float state.
pub(crate) type MachineContext = libc::__darwin_mcontext64;

/// The process's own task port.
fn task() -> mach2::port::mach_port_t {
    // SAFETY: libSystem sets the cached port before any library's
    // constructor runs, and never writes it again.
    unsafe { mach2::traps::mach_task_self() }
}

/// A mapped region: where it starts, how long it is and its protection.
#[derive(Clone, Copy)]
pub(crate) struct Region {
    pub(crate) start: u64,
    pub(crate) size: u64,
    pub(crate) protection: Protection,
}

/// The first region at or above `address`.
pub(crate) fn region_from(address: u64) -> Option<Region> {
    let mut start = address;
    let mut size = 0;
    let mut info = vm_region_basic_info_64::default();
    let mut count = vm_region_basic_info_64::count();
    let mut object = 0;
    // SAFETY: every out-pointer is to a live local of the type the call
    // writes, and `count` gives the info structure's size in words.
    let status = unsafe {
        mach_vm_region(
            task(),
            &mut start,
            &mut size,
            VM_REGION_BASIC_INFO_64,
            (&raw mut info).cast(),
            &mut count,
            &mut object,
        )
    };
    let protection = Protection(info.protection as u32 & Protection::ALL.0);
    (status == KERN_SUCCESS).then_some(Region {
        start,
        size,
        protection,
    })
}

/// The protection the kernel has for the page at `page` now; none when it
/// is not mapped.
pub(crate) fn protection_of(page: u64) -> Protection {
    match region_from(page) {
        Some(region) if region.start <= page => region.protection,
        _ => Protection::NONE,
    }
}

/// Sets the protection of `[start, start + len)`; `copy` first makes the
/// pages a private copy, so a shared library's text can be written for this
/// process alone. Whether it succeeded.
///
/// # Safety
///
/// Taking access away from memory something still uses makes it fault: the
/// caller owns the range's protection, or puts it back before anything else
/// runs there.
pub(crate) unsafe fn protect(start: u64, len: u64, protection: Protection, copy: bool) -> bool {
    if copy {
        let wanted = protection.0 as i32 | VM_PROT_COPY;
        // SAFETY: changes only the protection of the range; the caller's
        // contract covers what that does to its users.
        return unsafe { mach_vm_protect(task(), start, len, 0, wanted) == KERN_SUCCESS };
    }
    // mprotect's PROT_ bits are the same as Protection's.
    // SAFETY: as above.
    unsafe {
        libc::mprotect(
            start as *mut libc::c_void,
            len as usize,
            protection.0 as i32,
        ) == 0
    }
}

/// Copies from `address` into `out` without faulting. The count copied: 0
/// when any of it cannot be read.
pub(crate) fn read(address: u64, out: &mut [u8]) -> usize {
    let mut got = 0;
    // SAFETY: the kernel copies into the slice's own bytes, and reports
    // failure instead of faulting on an unreadable source.
    let status = unsafe {
        mach_vm_read_overwrite(
            task(),
            address,
            out.len() as u64,
            out.as_mut_ptr() as u64,
            &mut got,
        )
    };
    if status == KERN_SUCCESS {
        got as usize
    } else {
        0
    }
}

/// `struct load_command` (`<mach-o/loader.h>`).
#[repr(C)]
pub(crate) struct LoadCommand {
    pub(crate) cmd: u32,
    pub(crate) cmdsize: u32,
}

/// `struct segment_command_64`.
#[repr(C)]
pub(crate) struct SegmentCommand {
    pub(crate) cmd: u32,
    pub(crate) cmdsize: u32,
    pub(crate) segname: [u8; 16],
    pub(crate) vmaddr: u64,
    pub(crate) vmsize: u64,
    pub(crate) fileoff: u64,
    pub(crate) filesize: u64,
    pub(crate) maxprot: i32,
    pub(crate) initprot: i32,
    pub(crate) nsects: u32,
    pub(crate) flags: u32,
}

/// `struct section_64`.
#[repr(C)]
pub(crate) struct Section {
    pub(crate) sectname: [u8; 16],
    pub(crate) segname: [u8; 16],
    pub(crate) addr: u64,
    pub(crate) size: u64,
    pub(crate) offset: u32,
    pub(crate) align: u32,
    pub(crate) reloff: u32,
    pub(crate) nreloc: u32,
    pub(crate) flags: u32,
    pub(crate) reserved1: u32,
    pub(crate) reserved2: u32,
    pub(crate) reserved3: u32,
}

/// `struct symtab_command`.
#[repr(C)]
pub(crate) struct SymtabCommand {
    pub(crate) cmd: u32,
    pub(crate) cmdsize: u32,
    pub(crate) symoff: u32,
    pub(crate) nsyms: u32,
    pub(crate) stroff: u32,
    pub(crate) strsize: u32,
}

/// `struct dysymtab_command`.
#[repr(C)]
pub(crate) struct DysymtabCommand {
    pub(crate) cmd: u32,
    pub(crate) cmdsize: u32,
    pub(crate) ilocalsym: u32,
    pub(crate) nlocalsym: u32,
    pub(crate) iextdefsym: u32,
    pub(crate) nextdefsym: u32,
    pub(crate) iundefsym: u32,
    pub(crate) nundefsym: u32,
    pub(crate) tocoff: u32,
    pub(crate) ntoc: u32,
    pub(crate) modtaboff: u32,
    pub(crate) nmodtab: u32,
    pub(crate) extrefsymoff: u32,
    pub(crate) nextrefsyms: u32,
    pub(crate) indirectsymoff: u32,
    pub(crate) nindirectsyms: u32,
    pub(crate) extreloff: u32,
    pub(crate) nextrel: u32,
    pub(crate) locreloff: u32,
    pub(crate) nlocrel: u32,
}

/// `struct nlist_64`.
#[repr(C)]
pub(crate) struct Nlist {
    pub(crate) n_strx: u32,
    pub(crate) n_type: u8,
    pub(crate) n_sect: u8,
    pub(crate) n_desc: u16,
    pub(crate) n_value: u64,
}

/// Load command types (`<mach-o/loader.h>`).
pub(crate) const LC_SYMTAB: u32 = 0x2;
pub(crate) const LC_DYSYMTAB: u32 = 0xb;
pub(crate) const LC_SEGMENT_64: u32 = 0x19;
/// A section's type is its flags' low byte.
pub(crate) const SECTION_TYPE: u32 = 0xff;
pub(crate) const S_NON_LAZY_SYMBOL_POINTERS: u32 = 0x6;
pub(crate) const S_LAZY_SYMBOL_POINTERS: u32 = 0x7;
/// Indirect-table entries for local or absolute symbols carry these bits
/// instead of a symbol number.
pub(crate) const INDIRECT_SYMBOL_LOCAL: u32 = 0x8000_0000;
pub(crate) const INDIRECT_SYMBOL_ABS: u32 = 0x4000_0000;

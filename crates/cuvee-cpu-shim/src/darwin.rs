//! The Mach calls the shim makes on its own process's memory.

use cuvee_cpu::memory::Protection;
use mach2::kern_return::KERN_SUCCESS;
use mach2::vm::{mach_vm_protect, mach_vm_read_overwrite, mach_vm_region};
use mach2::vm_prot::VM_PROT_COPY;
use mach2::vm_region::{VM_REGION_BASIC_INFO_64, vm_region_basic_info_64};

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

impl Region {
    /// Whether `address` lies in the region.
    fn holds(&self, address: u64) -> bool {
        (self.start..self.start.saturating_add(self.size)).contains(&address)
    }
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
        Some(region) if region.holds(page) => region.protection,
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

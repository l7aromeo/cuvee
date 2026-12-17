//! The pointers an image calls other libraries through, which dyld sets as it
//! loads the image: one of them changed, in this process alone.

use std::sync::atomic::{AtomicUsize, Ordering};

use cuvee_cpu::memory::Protection;

use crate::darwin;

/// One such pointer.
#[derive(Clone, Copy)]
pub(crate) struct Pointer {
    /// Where it lies.
    address: u64,
    /// The function it leads to.
    pub(crate) function: usize,
}

impl Pointer {
    /// # Safety
    ///
    /// `address` is that of a pointer of an image dyld has loaded, aligned as
    /// one, and nothing but this changes it from now on.
    pub(crate) unsafe fn new(address: u64, function: usize) -> Self {
        Self { address, function }
    }

    /// Makes the pointer lead to `function`, in this process alone; whether
    /// it does.
    ///
    /// Other threads may be running through pointers in the same page, so
    /// the page stays readable throughout, and the pointer changes in one
    /// write, and only where it still holds what was found.
    ///
    /// # Safety
    ///
    /// `function` takes what the one found takes and does what its callers
    /// expect, for as long as the process runs.
    pub(crate) unsafe fn lead_to(self, function: usize) -> bool {
        // SAFETY: sysconf only reads a constant of the system.
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64;
        let first = self.address & !(page - 1);
        let original = darwin::protection_of(first);
        let writable = original.with(Protection::READ).with(Protection::WRITE);
        // SAFETY: the page only gains access, as a copy of this process's
        // own. Only dyld changes these pages otherwise, while it loads an
        // image, one load at a time; the library runs this within a load.
        if !unsafe { darwin::protect(first, page, writable, true) } {
            return false;
        }
        // SAFETY: the pointer is aligned and written by nothing but this
        // (`new`'s contract), and lies in the page made writable just above;
        // the image's code reads it with one load.
        let pointer = unsafe { AtomicUsize::from_ptr(self.address as *mut usize) };
        let changed = pointer.compare_exchange(
            self.function,
            function,
            Ordering::Release,
            Ordering::Relaxed,
        );
        // SAFETY: puts the page back to the protection it had.
        unsafe { darwin::protect(first, page, original, false) };
        changed.is_ok()
    }
}

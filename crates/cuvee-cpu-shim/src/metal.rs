//! Metal in this process: the one pointer it opens its shader cache
//! through, found and changed. The library and the check program share it,
//! so the check finds exactly what the library would.

use std::sync::atomic::{AtomicUsize, Ordering};

use cuvee_cpu::memory::Protection;
use cuvee_cpu::shader_cache::{self, Code, METAL, OPEN, Unsupported};

use crate::darwin;
use crate::image::Image;

/// The processor this is built for, whose code Metal runs here.
const CODE: Code = if cfg!(target_arch = "aarch64") {
    Code::Arm64
} else {
    Code::X86_64
};

/// The pointer Metal opens its shader cache through.
#[derive(Clone, Copy)]
pub(crate) struct Opening {
    /// Where the pointer lies.
    pointer: u64,
    /// The function it leads to.
    pub(crate) function: usize,
}

/// Whether `image` is Metal.
pub(crate) fn is_metal(image: Image) -> bool {
    image.install_name() == Some(METAL)
}

/// Finds the pointer in `metal`, Metal's image.
pub(crate) fn find(metal: Image) -> Result<Opening, Unsupported> {
    // SAFETY: dlsym with a NUL-terminated name.
    let function = unsafe { libc::dlsym(libc::RTLD_DEFAULT, OPEN.as_ptr()) } as usize;
    if function == 0 {
        return Err(Unsupported::NoFunction);
    }
    let (address, text) = metal.text().ok_or(Unsupported::NoCode)?;
    let read = |from: u64, into: &mut [u8]| darwin::read(from, into) == into.len();
    let pointer = shader_cache::find_pointer(CODE, text, address, function as u64, read)?;
    Ok(Opening { pointer, function })
}

impl Opening {
    /// Makes the pointer lead to `function`, in this process alone.
    ///
    /// Other threads may be running through pointers in the same page, so
    /// the page stays readable throughout, and the pointer changes in one
    /// write, and only where it still holds what was found.
    ///
    /// # Safety
    ///
    /// `function` takes what the one found takes and does what its callers
    /// expect, for as long as the process runs.
    pub(crate) unsafe fn lead_to(self, function: usize) -> Result<(), Unsupported> {
        // SAFETY: sysconf only reads a constant of the system.
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64;
        let first = self.pointer & !(page - 1);
        let original = darwin::protection_of(first);
        let writable = original.with(Protection::READ).with(Protection::WRITE);
        // SAFETY: the page only gains access, as a copy of this process's
        // own. Only dyld changes these pages otherwise, while it loads an
        // image, one load at a time; the library runs this within a load.
        if !unsafe { darwin::protect(first, page, writable, true) } {
            return Err(Unsupported::Fixed);
        }
        // SAFETY: the pointer is aligned (`find_pointer`), lies in the page
        // made writable just above and is written by nothing but this;
        // Metal's code reads it with one load.
        let pointer = unsafe { AtomicUsize::from_ptr(self.pointer as *mut usize) };
        let changed = pointer.compare_exchange(
            self.function,
            function,
            Ordering::Release,
            Ordering::Relaxed,
        );
        // SAFETY: puts the page back to the protection it had.
        unsafe { darwin::protect(first, page, original, false) };
        changed.map(drop).map_err(|_| Unsupported::Fixed)
    }
}

//! Metal in this process: the one pointer it opens its shader cache
//! through, found and changed. The library and the check program share it,
//! so the check finds exactly what the library would.

use cuvee_cpu::shader_cache::{self, Code, METAL, OPEN, Unsupported};

use crate::darwin;
use crate::image::Image;
use crate::pointer::Pointer;

/// The processor this is built for, whose code Metal runs here.
const CODE: Code = if cfg!(target_arch = "aarch64") {
    Code::Arm64
} else {
    Code::X86_64
};

/// Whether `image` is Metal.
pub(crate) fn is_metal(image: Image) -> bool {
    image.install_name() == Some(METAL)
}

/// Finds the pointer Metal opens its shader cache through in `metal`,
/// Metal's image.
pub(crate) fn find(metal: Image) -> Result<Pointer, Unsupported> {
    // SAFETY: dlsym with a NUL-terminated name.
    let function = unsafe { libc::dlsym(libc::RTLD_DEFAULT, OPEN.as_ptr()) } as usize;
    if function == 0 {
        return Err(Unsupported::NoFunction);
    }
    let (start, text) = metal.text().ok_or(Unsupported::NoCode)?;
    let read = |from: u64, into: &mut [u8]| darwin::read(from, into) == into.len();
    let address = shader_cache::find_pointer(CODE, text, start, function as u64, read)?;
    // SAFETY: `find_pointer` gives an aligned pointer in Metal's image, which
    // Metal's own code never writes.
    Ok(unsafe { Pointer::new(address, function) })
}

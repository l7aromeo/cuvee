//! Says whether the shader cache's limit can be raised on this Mac, for the
//! processor this is run as: exit 0 when it can, and exit 1, with the reason
//! as one clause on standard output, when it cannot.
//!
//! It finds Metal's pointer with the library's own code and writes it, to
//! what it already is, so that a Mac where the pointer is found but cannot
//! be changed counts as one where it cannot. Nothing outside this process
//! changes.

#[cfg(target_os = "macos")]
#[path = "../darwin.rs"]
mod darwin;
#[cfg(target_os = "macos")]
#[path = "../image.rs"]
mod image;
#[cfg(target_os = "macos")]
#[path = "../metal.rs"]
mod metal;
#[cfg(target_os = "macos")]
#[path = "../pointer.rs"]
mod pointer;

use std::process::ExitCode;

#[cfg(target_os = "macos")]
fn main() -> ExitCode {
    match check() {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            println!("{reason}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn main() -> ExitCode {
    println!("there is no Metal here");
    ExitCode::FAILURE
}

#[cfg(target_os = "macos")]
fn check() -> Result<(), cuvee_cpu::shader_cache::Unsupported> {
    use cuvee_cpu::shader_cache::{METAL, Unsupported};

    // SAFETY: opens a system framework by its NUL-terminated path.
    if unsafe { libc::dlopen(METAL.as_ptr(), libc::RTLD_NOW) }.is_null() {
        return Err(Unsupported::NoMetal);
    }
    // SAFETY: dyld's image list; each index below the count has a header and
    // a slide, and this program unloads nothing.
    let metal = unsafe {
        (0..mach2::dyld::_dyld_image_count())
            .map(|i| {
                image::Image::new(
                    mach2::dyld::_dyld_get_image_header(i).cast(),
                    mach2::dyld::_dyld_get_image_vmaddr_slide(i),
                )
            })
            .find(|image| metal::is_metal(*image))
    };
    let pointer = metal::find(metal.ok_or(Unsupported::NoMetal)?)?;
    // SAFETY: the function is the one the pointer leads to already.
    unsafe { pointer.lead_to(pointer.function) }
        .then_some(())
        .ok_or(Unsupported::Fixed)
}

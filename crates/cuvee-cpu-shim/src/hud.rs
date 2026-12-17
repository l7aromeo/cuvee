//! Metal's HUD in a CrossOver launcher app: once Wine's Mac driver loads,
//! loads the HUD's library where Metal no longer will. What to load and when
//! is `cuvee-cpu`'s to say.

use std::ffi::{CStr, CString, OsStr};
use std::mem::MaybeUninit;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use cuvee_cpu::hud::{self, HUD_VARIABLE};
use mach2::loader::mach_header_64;

use crate::image::Image;
use crate::{metal, start};

/// The sections of Metal's image its constant strings lie in: `__cstring`
/// in arm64 Metal, `__const` in x86_64 Metal.
const SECTIONS: [&[u8]; 2] = [b"__cstring\0", b"__const\0"];
const TEXT_SEGMENT: &[u8] = b"__TEXT\0";

/// Whether Wine's Mac driver has been seen, which loads once.
static SEEN: AtomicBool = AtomicBool::new(false);

unsafe extern "C" {
    /// `<mach-o/dyld.h>`.
    fn _dyld_image_count() -> u32;
    /// `<mach-o/dyld.h>`.
    fn _dyld_get_image_name(index: u32) -> *const std::ffi::c_char;
    /// `<mach-o/dyld.h>`.
    fn _dyld_get_image_header(index: u32) -> *const mach_header_64;
    /// `<mach-o/dyld.h>`.
    fn _dyld_get_image_vmaddr_slide(index: u32) -> isize;
}

/// Loads the HUD where it is needed once Wine's Mac driver loads.
pub(crate) fn watch() {
    start::watch_images(added);
}

/// Runs on whichever thread loads an image, under dyld's lock.
extern "C" fn added(header: *const mach_header_64, _slide: isize) {
    if !hud::is_mac_driver(&file_name(header)) || SEEN.swap(true, Ordering::Relaxed) {
        return;
    }
    let images = images();
    let listed = images.iter().any(|path| hud::is_gpu_driver(path));
    let loaded = images.iter().any(|path| hud::is_hud(path));
    let variable = variable();
    if !hud::loads(listed, variable.as_deref(), loaded) {
        return;
    }
    let Some(path) = metal().and_then(|metal| hud::library(&sections(metal))) else {
        if start::tracing() {
            eprintln!("cuvee: Metal's HUD not loaded: Metal names no single HUD library");
        }
        return;
    };
    let Ok(path) = CString::new(path) else {
        return;
    };
    if start::tracing() {
        eprintln!("cuvee: loading Metal's HUD from {}", path.to_string_lossy());
    }
    // dlopen waits for dyld's lock, which this callback holds, so it runs on
    // a thread of its own once the callback returns, still before the game
    // makes its first window.
    let started = std::thread::Builder::new()
        .name("cuvee-hud".into())
        .spawn(move || open(&path));
    if started.is_err() && start::tracing() {
        eprintln!("cuvee: Metal's HUD not loaded: no thread to load it on");
    }
}

/// Loads the HUD's library, which stays.
fn open(path: &CStr) {
    // SAFETY: dlopen with a NUL-terminated path; the handle is never closed,
    // so the library stays loaded.
    let handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW) };
    if !start::tracing() {
        return;
    }
    if handle.is_null() {
        // SAFETY: dlerror answers a NUL-terminated string or null, read at
        // once on the thread whose dlopen failed.
        let error = unsafe {
            let error = libc::dlerror();
            if error.is_null() {
                "no reason given".into()
            } else {
                CStr::from_ptr(error).to_string_lossy()
            }
        };
        eprintln!("cuvee: Metal's HUD not loaded: {error}");
    } else {
        eprintln!("cuvee: Metal's HUD loaded");
    }
}

/// The paths of the images loaded now.
fn images() -> Vec<Vec<u8>> {
    // SAFETY: dyld's count of images.
    let count = unsafe { _dyld_image_count() };
    (0..count)
        .filter_map(|index| {
            // SAFETY: an index below the count, which answers null when the
            // list changed since; a path is a NUL-terminated string that
            // stays with its image and is copied at once.
            unsafe {
                let path = _dyld_get_image_name(index);
                (!path.is_null()).then(|| CStr::from_ptr(path).to_bytes().to_vec())
            }
        })
        .collect()
}

/// The HUD variable's value, when it is set.
fn variable() -> Option<Vec<u8>> {
    // SAFETY: getenv with a NUL-terminated name; its answer, when not null,
    // is a NUL-terminated string, copied at once.
    unsafe {
        let value = libc::getenv(HUD_VARIABLE.as_ptr());
        (!value.is_null()).then(|| CStr::from_ptr(value).to_bytes().to_vec())
    }
}

/// Metal's image, when it is loaded.
fn metal() -> Option<Image> {
    // SAFETY: dyld's count of images.
    let count = unsafe { _dyld_image_count() };
    (0..count).find_map(|index| {
        // SAFETY: an index below the count; the header is null when the list
        // changed since, and otherwise that of a loaded image, with its
        // slide. Only Metal's is kept, which is part of the system's shared
        // cache and stays.
        let image = unsafe {
            let header = _dyld_get_image_header(index);
            if header.is_null() {
                return None;
            }
            Image::new(header, _dyld_get_image_vmaddr_slide(index))
        };
        metal::is_metal(image).then_some(image)
    })
}

/// Metal's constant data.
fn sections(metal: Image) -> Vec<&'static [u8]> {
    metal
        .sections()
        .filter(|section| {
            section.segname.starts_with(TEXT_SEGMENT)
                && SECTIONS
                    .iter()
                    .any(|name| section.sectname.starts_with(name))
        })
        .map(|section| {
            // SAFETY: the section is mapped readable where the image says,
            // for good, as Metal is part of the shared cache, and constant
            // data is never written.
            unsafe {
                std::slice::from_raw_parts(
                    metal.at(section.addr) as *const u8,
                    section.size as usize,
                )
            }
        })
        .collect()
}

/// The name of the file `header` was loaded from; empty when unknown.
fn file_name(header: *const mach_header_64) -> Vec<u8> {
    let mut info = MaybeUninit::<libc::Dl_info>::uninit();
    // SAFETY: dladdr writes `info` when it answers other than 0, for an
    // address in a loaded image, here its header; the name is a
    // NUL-terminated string that stays with the image.
    let path = unsafe {
        if libc::dladdr(header.cast(), info.as_mut_ptr()) == 0 {
            return Vec::new();
        }
        let name = info.assume_init().dli_fname;
        if name.is_null() {
            return Vec::new();
        }
        CStr::from_ptr(name)
    };
    Path::new(OsStr::from_bytes(path.to_bytes()))
        .file_name()
        .map_or_else(Vec::new, |name| name.as_bytes().to_vec())
}

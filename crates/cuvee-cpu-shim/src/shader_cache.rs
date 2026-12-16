//! The shader part: waits for Metal and puts a function of its own in front
//! of the one Metal opens its shader cache with, which asks for a larger
//! cache. What to ask for is `cuvee-cpu`'s to say.

use std::ffi::{c_char, c_int, c_void};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering, fence};

use cuvee_cpu::shader_cache::{Limit, MIB};
use mach2::loader::mach_header_64;

use crate::image::Image;
use crate::{metal, start};

/// The limit `cuvee.conf` asks for, set before Metal is waited for.
static LIMIT: OnceLock<Limit> = OnceLock::new();

/// The system's function, set before Metal's pointer leads here.
static REAL: AtomicUsize = AtomicUsize::new(0);

/// Whether Metal has been seen, which loads once.
static SEEN: AtomicBool = AtomicBool::new(false);

/// `fscache_open_with_key` (libCoreFSCache): the cache's path, its limit in
/// bytes, where the opened cache goes, and its key.
type Open = unsafe extern "C" fn(*const c_char, *mut u64, *mut c_void, *const c_void) -> c_int;

unsafe extern "C" {
    /// `<mach-o/dyld.h>`: calls `added` for every image loaded now and
    /// later, before any code of it runs.
    fn _dyld_register_func_for_add_image(
        added: extern "C" fn(header: *const mach_header_64, slide: isize),
    );
}

/// Has Metal, loaded now or later, ask for `limit`.
pub(crate) fn raise_to(limit: Limit) {
    if LIMIT.set(limit).is_ok() {
        // SAFETY: registers a plain function, which stays: Wine never
        // unloads this library, a dependency of its `ntdll.so`.
        unsafe { _dyld_register_func_for_add_image(added) };
    }
}

/// Runs on whichever thread loads an image, under dyld's lock.
extern "C" fn added(header: *const mach_header_64, slide: isize) {
    // SAFETY: dyld gives the header and slide of an image it has mapped, and
    // it is used only here, while dyld keeps the image, or is Metal, which
    // is part of the system's shared cache and stays.
    let image = unsafe { Image::new(header, slide) };
    if !metal::is_metal(image) || SEEN.swap(true, Ordering::Relaxed) {
        return;
    }
    let raised = metal::find(image).and_then(|opening| {
        REAL.store(opening.function, Ordering::Release);
        // SAFETY: `open` takes what the system's function takes, calls it
        // with the same arguments but for the limit, and returns its answer.
        unsafe { opening.lead_to(open as *const () as usize) }
    });
    if start::tracing() {
        match raised {
            Ok(()) => eprintln!("cuvee: shader cache limit in place"),
            Err(reason) => eprintln!("cuvee: shader cache limit unchanged: {reason}"),
        }
    }
}

/// What Metal calls in place of `fscache_open_with_key`.
///
/// # Safety
///
/// As for the system's function, whose arguments it takes.
unsafe extern "C" fn open(
    path: *const c_char,
    size: *mut u64,
    out: *mut c_void,
    key: *const c_void,
) -> c_int {
    // Metal's load of the pointer that led here comes first, then this
    // fence, then REAL: with the pointer's write after REAL's, REAL is seen.
    fence(Ordering::Acquire);
    let real = REAL.load(Ordering::Relaxed);
    // SAFETY: REAL holds the address of the system's function, of this type,
    // before anything leads here.
    let real: Open = unsafe { std::mem::transmute::<usize, Open>(real) };
    // SAFETY: Metal passes a pointer to its limit, or none.
    let asked = unsafe { size.as_ref() }.copied();
    let raised = asked.and_then(|asked| LIMIT.get()?.instead_of(asked));
    let (Some(asked), Some(raised)) = (asked, raised) else {
        // SAFETY: Metal's own call, passed on.
        return unsafe { real(path, size, out, key) };
    };
    // SAFETY: the limit is Metal's own variable, which this call may write,
    // as the system's function may. Metal's value goes back after the call:
    // it tries the next file with the same one when another process holds
    // this file.
    let result = unsafe {
        size.write(raised);
        let result = real(path, size, out, key);
        size.write(asked);
        result
    };
    if start::tracing() {
        eprintln!(
            "cuvee: shader cache asked for {} MiB, opened with {} MiB: {result}",
            asked / MIB,
            raised / MIB
        );
    }
    result
}

//! What runs when Wine's `ntdll.so` loads the library: it reads `cuvee.conf`
//! beside the library and starts the parts the file turns on, and no other,
//! and puts back Metal's cache folder `bin/wine` set aside for it.

use std::ffi::{CStr, OsStr, c_void};
use std::mem::MaybeUninit;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use cuvee_cpu::ray_tracing::FILE;
use cuvee_cpu::settings::{self, Settings};
use mach2::loader::mach_header_64;

use crate::{held_cache, ray_tracing, shader_cache};

/// `CUVEE_TRACE` set: each part says what it did.
static TRACE: AtomicBool = AtomicBool::new(false);

/// Whether the parts say what they did.
pub(crate) fn tracing() -> bool {
    TRACE.load(Ordering::Relaxed)
}

/// The constructor dyld runs once `ntdll.so` and this library are bound,
/// before `ntdll.so`'s own initialisers.
#[used]
// SAFETY: __mod_init_func holds pointers to `extern "C" fn()` that dyld calls
// once at load; this is one.
#[unsafe(link_section = "__DATA,__mod_init_func")]
static CONSTRUCTOR: extern "C" fn() = constructor;

extern "C" fn constructor() {
    let settings = settings();
    let held = held_cache::held();
    if settings == Settings::default() && held.is_none() {
        return;
    }
    // A panic must not print from inside Wine; with panic = "abort" the
    // process then ends.
    std::panic::set_hook(Box::new(|_| {}));
    TRACE.store(std::env::var_os("CUVEE_TRACE").is_some(), Ordering::Relaxed);
    #[cfg(target_arch = "x86_64")]
    if settings.cpu_features {
        crate::install::install();
    }
    if let Some(limit) = settings.shader_cache {
        shader_cache::raise_to(limit);
    }
    // After the limit is in place, so the open Metal makes next, on any
    // thread, asks for it. A folder set aside goes back even with the
    // shader part off, or Metal would keep no cache for the app.
    if let Some(place) = held {
        held_cache::put_back(&place);
    }
    if let (Some(digest), Some(library)) = (settings.ray_tracing, library()) {
        ray_tracing::open_first(&library.with_file_name(FILE), digest);
    }
}

/// What dyld calls for an image: its header, and how far it lies from the
/// addresses its load commands give.
type Added = extern "C" fn(header: *const mach_header_64, slide: isize);

unsafe extern "C" {
    /// `<mach-o/dyld.h>`.
    fn _dyld_register_func_for_add_image(added: Added);
}

/// Has `added` called for every image loaded now and later, before any code
/// of it runs.
pub(crate) fn watch_images(added: Added) {
    // SAFETY: registers a plain function, which stays: Wine never unloads
    // this library, a dependency of its `ntdll.so`.
    unsafe { _dyld_register_func_for_add_image(added) };
}

/// What the file beside the library says; nothing is on without one that can
/// be read.
fn settings() -> Settings {
    library()
        .and_then(|library| std::fs::read(library.with_file_name(settings::FILE)).ok())
        .map(|file| Settings::parse(&file))
        .unwrap_or_default()
}

/// The file this library was loaded from.
fn library() -> Option<PathBuf> {
    let mut info = MaybeUninit::<libc::Dl_info>::uninit();
    let inside = constructor as *const c_void;
    // SAFETY: dladdr writes `info` when it answers other than 0, for an
    // address in a loaded image; the name is a NUL-terminated string that
    // stays with the image, which is this library itself.
    let path = unsafe {
        if libc::dladdr(inside, info.as_mut_ptr()) == 0 {
            return None;
        }
        let name = info.assume_init().dli_fname;
        if name.is_null() {
            return None;
        }
        CStr::from_ptr(name)
    };
    Some(Path::new(OsStr::from_bytes(path.to_bytes())).to_path_buf())
}

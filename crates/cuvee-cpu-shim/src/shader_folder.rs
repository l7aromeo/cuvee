//! The folder of Metal's shader cache: set to D3DMetal's folder for the
//! program as Wine's Mac driver loads, in a process whose backend is
//! D3DMetal. The driver's listing of the GPUs makes the process's first
//! Metal device, which fixes the folder for good; in a launcher app it
//! comes before D3DMetal sets the folder itself, so the cache would stay in
//! the app's own. What to set and when is `cuvee-cpu`'s to say.

use std::ffi::{CStr, OsStr, c_char, c_void};
use std::mem::MaybeUninit;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use cuvee_cpu::shader_cache::{BACKEND, Folder, is_mac_driver, sets_folder};
use mach2::loader::mach_header_64;

use crate::start;

/// The folder `cuvee.conf` gives, set before images are watched.
static FOLDER: OnceLock<Folder> = OnceLock::new();

/// Whether the folder was set, which happens once.
static SET: AtomicBool = AtomicBool::new(false);

/// Metal's function that sets the folder (`MTLSetShaderCachePath`), and
/// CoreFoundation's that make and release the string it takes.
const SET_PATH: &CStr = c"MTLSetShaderCachePath";
const CREATE_STRING: &CStr = c"CFStringCreateWithBytes";
const RELEASE: &CStr = c"CFRelease";

/// `kCFStringEncodingUTF8`, in `<CoreFoundation/CFString.h>`.
const UTF8: u32 = 0x0800_0100;

/// The longest cache folder `confstr` is asked for: `PATH_MAX`.
const PATH_MAX: usize = 1024;

type SetPath = unsafe extern "C" fn(*const c_void);
type CreateString = unsafe extern "C" fn(*const c_void, *const u8, isize, u32, u8) -> *const c_void;
type Release = unsafe extern "C" fn(*const c_void);

/// Has the folder set to `folder` once Wine's Mac driver loads.
pub(crate) fn keep(folder: Folder) {
    // The only call is the constructor's, once.
    let _ = FOLDER.set(folder);
}

/// Runs for every image dyld adds, before any code of it runs.
pub(crate) fn added(header: *const mach_header_64) {
    let Some(folder) = FOLDER.get() else {
        return;
    };
    if SET.load(Ordering::Relaxed) {
        return;
    }
    let image = file_name(header);
    if !is_mac_driver(&image) {
        return;
    }
    let backend = backend();
    if start::tracing() {
        let value = backend
            .as_deref()
            .map_or("unset".into(), String::from_utf8_lossy);
        eprintln!(
            "cuvee: Wine's Mac driver loads with {}={value}",
            BACKEND.to_string_lossy()
        );
    }
    if !sets_folder(&image, backend.as_deref()) {
        return;
    }
    SET.store(true, Ordering::Relaxed);
    let result = set(folder);
    if start::tracing() {
        match result {
            Ok(path) => eprintln!("cuvee: shader cache folder set to {}", path.display()),
            Err(reason) => eprintln!("cuvee: shader cache folder unchanged: {reason}"),
        }
    }
}

/// Sets Metal's folder to `folder`'s for this program, making it first as
/// D3DMetal does.
fn set(folder: &Folder) -> Result<Box<Path>, &'static str> {
    let path = folder
        .path(&cache().ok_or("the cache folder is unknown")?, &program())
        .ok_or("the program or the cache folder has no folder of its own")?;
    let path: Box<Path> = Path::new(OsStr::from_bytes(&path)).into();
    // Metal opens nothing in a folder that is not there.
    std::fs::create_dir_all(&path).map_err(|_| "the folder could not be made")?;
    let [set_path, create, release] = [SET_PATH, CREATE_STRING, RELEASE].map(|name| {
        // SAFETY: dlsym with a NUL-terminated name.
        unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) }
    });
    if set_path.is_null() || create.is_null() || release.is_null() {
        return Err("Metal or CoreFoundation is not loaded");
    }
    let bytes = path.as_os_str().as_bytes();
    let length = isize::try_from(bytes.len()).map_err(|_| "the folder's name is too long")?;
    // SAFETY: each address is that of the system function of the name it was
    // looked up by, whose type it is given here.
    let (set_path, create, release) = unsafe {
        (
            std::mem::transmute::<*mut c_void, SetPath>(set_path),
            std::mem::transmute::<*mut c_void, CreateString>(create),
            std::mem::transmute::<*mut c_void, Release>(release),
        )
    };
    // SAFETY: the bytes are valid for their length and UTF-8 is their
    // encoding when they are not, in which case the string is null; the
    // default allocator is null.
    let string = unsafe { create(std::ptr::null(), bytes.as_ptr(), length, UTF8, 0) };
    if string.is_null() {
        return Err("the folder's name is not UTF-8");
    }
    // SAFETY: Metal takes an NSString, to which a CFString is toll-free
    // bridged, and copies it; the string is released after, once.
    unsafe {
        set_path(string);
        release(string);
    }
    Ok(path)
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
    let path = path.to_bytes();
    let start = path.iter().rposition(|&b| b == b'/').map_or(0, |at| at + 1);
    path[start..].to_vec()
}

/// The backend variable's value, when it is set.
fn backend() -> Option<Vec<u8>> {
    // SAFETY: getenv with a NUL-terminated name; its answer, when not null,
    // is a NUL-terminated string, copied at once.
    unsafe {
        let value = libc::getenv(BACKEND.as_ptr());
        (!value.is_null()).then(|| CStr::from_ptr(value).to_bytes().to_vec())
    }
}

/// The user's cache folder, as `confstr` gives it.
fn cache() -> Option<Vec<u8>> {
    let mut buffer = [0 as c_char; PATH_MAX];
    // SAFETY: confstr writes at most the buffer's length, ending with NUL, and
    // answers the length it needs, NUL included, or 0 when it has none.
    let needed = unsafe {
        libc::confstr(
            libc::_CS_DARWIN_USER_CACHE_DIR,
            buffer.as_mut_ptr(),
            buffer.len(),
        )
    };
    if needed == 0 || needed > buffer.len() {
        return None;
    }
    // SAFETY: confstr ended what it wrote with NUL, inside the buffer.
    Some(
        unsafe { CStr::from_ptr(buffer.as_ptr()) }
            .to_bytes()
            .to_vec(),
    )
}

/// The program's name, as Wine set it: the Windows program's file name.
fn program() -> Vec<u8> {
    // SAFETY: getprogname answers a NUL-terminated string or null.
    unsafe {
        let name = libc::getprogname();
        if name.is_null() {
            return Vec::new();
        }
        CStr::from_ptr(name).to_bytes().to_vec()
    }
}

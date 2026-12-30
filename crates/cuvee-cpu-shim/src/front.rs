//! The front part, which has D3DMetal opened through Cuvee's library in
//! front of it: waits for the two files of Apple's that ask `getenv` for a
//! variable Cuvee answers, and puts a function of its own in front of it for
//! each. Whom to answer, and what, is `cuvee-cpu`'s to say.

use std::ffi::{CStr, CString, c_char, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use cuvee_cpu::front::{Asker, DIGEST_LEN, Digest, NO_OVERLAP, only_pointer};
use mach2::loader::mach_header_64;

use crate::image::Image;
use crate::pointer::Pointer;
use crate::start;

/// The library to open in D3DMetal's place.
struct Library {
    path: CString,
    digest: Digest,
}

/// Set before any image is waited for, and kept as long as the process runs,
/// so the path given to Apple's code stays good.
static LIBRARY: OnceLock<Library> = OnceLock::new();

/// Whether `libd3dshared` was given the library's path.
static OPENED: AtomicBool = AtomicBool::new(false);

/// `getenv`: the variable's name, and its value or null.
type GetEnv = unsafe extern "C" fn(*const c_char) -> *mut c_char;

/// The type of a section that holds pointers to other libraries' functions,
/// in the low byte of its flags (`<mach-o/loader.h>`).
const S_NON_LAZY_SYMBOL_POINTERS: u32 = 0x6;
const SECTION_TYPE: u32 = 0xff;

unsafe extern "C" {
    /// `<CommonCrypto/CommonDigest.h>`, in the system library.
    fn CC_SHA256(data: *const c_void, len: u32, digest: *mut u8) -> *mut u8;
}

/// Has D3DMetal, once it is asked for, opened through the library at `path`,
/// as long as that is the file with `digest`.
pub(crate) fn open_first(path: &Path, digest: Digest) {
    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
        return;
    };
    if LIBRARY.set(Library { path, digest }).is_ok() {
        start::watch_images(added);
    }
}

/// Runs on whichever thread loads an image, under dyld's lock.
extern "C" fn added(header: *const mach_header_64, slide: isize) {
    // SAFETY: dyld gives the header and slide of an image it has mapped, and
    // it is used only here, while dyld keeps the image.
    let image = unsafe { Image::new(header, slide) };
    let Some(asker) = image.install_name().and_then(Asker::named) else {
        return;
    };
    if !asker.is_answered(OPENED.load(Ordering::Acquire)) {
        return;
    }
    let answering = answer_for(asker, image);
    if start::tracing() {
        let name = asker.variable().to_string_lossy();
        match answering {
            Ok(()) => eprintln!("cuvee: ready to answer {name}"),
            Err(reason) => eprintln!("cuvee: {name} stays unanswered: {reason}"),
        }
    }
}

/// Puts this part's function in front of `getenv` for `asker`, whose image
/// is `image`; why not, when it cannot.
fn answer_for(asker: Asker, image: Image) -> Result<(), &'static str> {
    let answer: GetEnv = match asker {
        Asker::Shared => {
            if !is_as_installed() {
                return Err("cuvee-d3dmetal.dylib is not the file Cuvee installed");
            }
            answer_shared
        }
        Asker::D3dMetal => answer_d3dmetal,
    };
    let getenv = libc::getenv as *const () as usize;
    let address =
        only_pointer(pointers(image), getenv).ok_or("its getenv is not where it is expected")?;
    // SAFETY: `pointers` gives those dyld set in the image, which the image's
    // own code never writes.
    let pointer = unsafe { Pointer::new(address, getenv) };
    // SAFETY: `answer` takes what getenv takes and returns what its callers
    // expect: a string that stays, or null.
    unsafe { pointer.lead_to(answer as *const () as usize) }
        .then_some(())
        .ok_or("its pointer to getenv cannot be changed")
}

/// Whether the library is the file the engine installed.
fn is_as_installed() -> bool {
    let Some(library) = LIBRARY.get() else {
        return false;
    };
    let path = Path::new(std::ffi::OsStr::from_bytes(library.path.as_bytes()));
    let Ok(file) = std::fs::read(path) else {
        return false;
    };
    let Ok(len) = u32::try_from(file.len()) else {
        return false;
    };
    let mut digest = [0; DIGEST_LEN];
    // SAFETY: reads `len` bytes of the file's and writes a SHA-256's 32.
    unsafe { CC_SHA256(file.as_ptr().cast(), len, digest.as_mut_ptr()) };
    library.digest.is(&digest)
}

/// The pointers `image` calls other libraries through: where each lies, and
/// the function it leads to.
fn pointers(image: Image) -> impl Iterator<Item = (u64, usize)> {
    image
        .sections()
        .filter(|section| section.flags & SECTION_TYPE == S_NON_LAZY_SYMBOL_POINTERS)
        .flat_map(move |section| {
            let start = image.at(section.addr);
            (start..start + section.size)
                .step_by(size_of::<usize>())
                // SAFETY: the section holds aligned pointers, which dyld has
                // set by the time it tells of the image.
                .map(|address| (address, unsafe { (address as *const usize).read() }))
        })
}

/// What `libd3dshared` calls in place of `getenv`.
///
/// # Safety
///
/// As for `getenv`.
unsafe extern "C" fn answer_shared(name: *const c_char) -> *mut c_char {
    // SAFETY: the caller's own argument.
    unsafe {
        answer(Asker::Shared, name, || {
            let library = LIBRARY.get()?;
            OPENED.store(true, Ordering::Release);
            Some(library.path.as_c_str())
        })
    }
}

/// What D3DMetal calls in place of `getenv`.
///
/// # Safety
///
/// As for `getenv`.
unsafe extern "C" fn answer_d3dmetal(name: *const c_char) -> *mut c_char {
    // SAFETY: the caller's own argument.
    unsafe { answer(Asker::D3dMetal, name, || Some(NO_OVERLAP)) }
}

/// `getenv`'s own answer, or `told` where `asker` is to be answered.
///
/// # Safety
///
/// As for `getenv`.
unsafe fn answer(
    asker: Asker,
    name: *const c_char,
    told: impl FnOnce() -> Option<&'static CStr>,
) -> *mut c_char {
    // SAFETY: the caller's own argument.
    let held = unsafe { libc::getenv(name) };
    // SAFETY: getenv takes a NUL-terminated name, so this is one.
    let name = unsafe { CStr::from_ptr(name) };
    if !asker.answers(name, !held.is_null()) {
        return held;
    }
    told().map_or(held, |told| told.as_ptr().cast_mut())
}

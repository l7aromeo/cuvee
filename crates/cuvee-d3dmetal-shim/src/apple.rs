//! Apple's D3DMetal behind the library: its lookup function and the two
//! calls the ray tracing part changes and passes on.

use std::ffi::{CStr, c_void};
use std::mem::{MaybeUninit, transmute};
use std::sync::OnceLock;

use cuvee_d3dmetal::nvapi::{self, BuildParams, Call, PrebuildParams, Status};

use crate::{conf, log};

windows! {
    /// `nvapi_QueryInterface`.
    type Lookup = fn(u32) -> *mut c_void;
}

windows! {
    /// The build call: the command list and the parameters.
    pub(crate) type Build = fn(*mut c_void, *const BuildParams) -> Status;
}

windows! {
    /// The size query: the device and the parameters.
    pub(crate) type Prebuild = fn(*mut c_void, *mut PrebuildParams) -> Status;
}

/// D3DMetal's two geometry calls.
#[derive(Clone, Copy)]
pub(crate) struct Calls {
    pub(crate) build: Build,
    pub(crate) prebuild: Prebuild,
}

/// What was found of D3DMetal as the library loaded.
struct Apple {
    lookup: Lookup,
    /// `None` when the ray tracing part is off or must not change anything.
    calls: Option<Calls>,
}

static APPLE: OnceLock<Apple> = OnceLock::new();

unsafe extern "C" {
    /// Apple's; only its address is used, to find the file it is in.
    fn D3D12CreateDevice();
}

/// The constructor dyld runs once as the library loads, after D3DMetal's own
/// and before anyone can call.
#[used]
// SAFETY: __mod_init_func holds pointers to `extern "C" fn()` that dyld calls
// once at load; this is one.
#[unsafe(link_section = "__DATA,__mod_init_func")]
static CONSTRUCTOR: extern "C" fn() = constructor;

extern "C" fn constructor() {
    // A panic must not print from inside the game; with panic = "abort" the
    // process then ends.
    std::panic::set_hook(Box::new(|_| {}));
    log::start();
    crate::interpolator::start();
    crate::pacing::start(conf::mode());
    let Some(apple) = find() else {
        log::say(format_args!("D3DMetal's NVAPI was not found, so it is off"));
        return;
    };
    let active = apple.calls.is_some();
    if APPLE.set(apple).is_ok() {
        log::say(if active {
            format_args!("in front of D3DMetal, without opacity micromaps")
        } else if conf::settings().ray_tracing {
            format_args!("in front of D3DMetal, which needs no changes: all passes through")
        } else {
            format_args!("in front of D3DMetal, whose ray tracing is as it was")
        });
    }
}

/// Finds D3DMetal's lookup function, and its geometry calls where the ray
/// tracing part is on and needed.
fn find() -> Option<Apple> {
    let lookup = lookup_function()?;
    // SAFETY: D3DMetal's own function, which takes any id and has run its
    // constructors.
    let ask = |call: Call| unsafe { lookup(call.id()) };
    let on = conf::settings().ray_tracing;
    let calls = (on && nvapi::needed(|call| !ask(call).is_null())).then(|| {
        // SAFETY: D3DMetal gives the functions NVAPI defines for these ids,
        // which take these arguments; neither is null, as `needed` found.
        unsafe {
            Calls {
                build: transmute::<*mut c_void, Build>(ask(Call::Build)),
                prebuild: transmute::<*mut c_void, Prebuild>(ask(Call::Prebuild)),
            }
        }
    });
    Some(Apple { lookup, calls })
}

/// D3DMetal's own `nvapi_QueryInterface`. This library exports the name too,
/// so it is asked for in the file that holds another of D3DMetal's.
fn lookup_function() -> Option<Lookup> {
    let function = symbol(c"nvapi_QueryInterface");
    // SAFETY: the function NVAPI defines by that name has this type; a null
    // address is `None`.
    unsafe { transmute::<*mut c_void, Option<Lookup>>(function) }
}

/// The address of D3DMetal's own export `name`, or null. This library
/// exports some of D3DMetal's names itself, so they are looked up in the
/// file that holds another of D3DMetal's.
pub(crate) fn symbol(name: &CStr) -> *mut c_void {
    /// D3DMetal's handle, as an address: found once and kept, as D3DMetal
    /// stays loaded with this library.
    static IMAGE: OnceLock<usize> = OnceLock::new();
    let image = *IMAGE.get_or_init(|| {
        let Some(file) = file_of(D3D12CreateDevice as *const c_void) else {
            return 0;
        };
        // SAFETY: a C string; dlopen only finds the loaded image again, as
        // RTLD_NOLOAD says.
        unsafe { libc::dlopen(file.as_ptr(), libc::RTLD_NOW | libc::RTLD_NOLOAD) as usize }
    });
    if image == 0 {
        return std::ptr::null_mut();
    }
    // SAFETY: a handle dlopen gave, never closed, and a C string.
    unsafe { libc::dlsym(image as *mut c_void, name.as_ptr()) }
}

/// The file the function at `inside` was loaded from: this library's own or
/// D3DMetal's, which stay loaded, so their names do too.
pub(crate) fn file_of(inside: *const c_void) -> Option<&'static CStr> {
    let mut info = MaybeUninit::<libc::Dl_info>::uninit();
    // SAFETY: dladdr writes `info` when it answers other than 0, for an
    // address in a loaded image; the name is that image's, a NUL-terminated
    // string that stays with it.
    unsafe {
        if libc::dladdr(inside, info.as_mut_ptr()) == 0 {
            return None;
        }
        let name = info.assume_init().dli_fname;
        (!name.is_null()).then(|| CStr::from_ptr(name))
    }
}

/// D3DMetal's geometry calls; `None` when nothing is to be changed.
pub(crate) fn calls() -> Option<Calls> {
    APPLE.get()?.calls
}

/// What D3DMetal answers for `id`.
pub(crate) fn look_up(id: u32) -> *mut c_void {
    match APPLE.get() {
        // SAFETY: D3DMetal's own function, which takes any id.
        Some(apple) => unsafe { (apple.lookup)(id) },
        None => std::ptr::null_mut(),
    }
}

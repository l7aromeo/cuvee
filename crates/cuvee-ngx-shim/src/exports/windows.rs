//! The Windows side: the loader's entry, the layer's four own exports, the
//! loading of the real `nvngx.dll`, and the loaded marker.
//!
//! The real file is loaded at the first call through any export, not in
//! DllMain. DllMain runs under the loader lock, where Windows' rules forbid
//! LoadLibrary and FreeLibrary: a nested load can deadlock or run the other
//! file's initialisation out of order. Wine's loader takes its lock
//! recursively and would allow it, but nothing here relies on that. Loading
//! late also means a process that loads NGX only to look at it, as
//! Streamline does once before loading it for use, never loads the real
//! file, so nothing has to be freed when this layer is unloaded.
//!
//! A process that unloads this layer after calling it keeps the real file's
//! reference: freeing it would mean FreeLibrary in DllMain. That leak is
//! accepted, as it is bounded at one reference per unload after use, which
//! Streamline does not do.

use std::ffi::{OsStr, OsString, c_char, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{Mutex, Once, OnceLock, PoisonError};

use cuvee_ngx::layer::{Answer, Layer};
use cuvee_ngx::marker::{self, Loaded, Utc};
use cuvee_ngx::ngx;

use super::{Evaluation, FORWARD, Gpu, InputKey, Parameters, Tracer, missing};
use crate::d3d12::{Device, GraphicsCommandList};
use crate::interp::Generator;

type Module = *mut c_void;

/// `DLL_PROCESS_ATTACH`.
const PROCESS_ATTACH: u32 = 1;
/// `MAX_PATH` doubled: room for long paths without a retry loop. Longer
/// ones are cut, which only shortens what the marker says.
const PATH_UNITS: usize = 520;

#[repr(C)]
#[derive(Default)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> Module;
    fn FreeLibrary(module: Module) -> i32;
    fn GetProcAddress(module: Module, name: *const c_char) -> *mut c_void;
    fn GetModuleFileNameW(module: Module, name: *mut u16, size: u32) -> u32;
    fn GetSystemTime(time: *mut SystemTime);
}

type EvaluateFn = unsafe extern "system" fn(
    *mut GraphicsCommandList,
    *const c_void,
    *const Parameters,
    *mut c_void,
) -> u32;
type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;
type ShutdownFn = unsafe extern "system" fn() -> u32;
type Shutdown1Fn = unsafe extern "system" fn(*mut Device) -> u32;

/// The real file's versions of the layer's own exports; None when it
/// lacks one, which then answers [`ngx::FAIL`].
#[derive(Default)]
struct Real {
    evaluate: Option<EvaluateFn>,
    release: Option<ReleaseFn>,
    shutdown: Option<ShutdownFn>,
    shutdown1: Option<Shutdown1Fn>,
}

static REAL: OnceLock<Real> = OnceLock::new();

/// This layer's own module, which DllMain records: the only thing it does.
static ME: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

/// Loading the real file happens once, at the first call through any export.
static LOADED: Once = Once::new();

/// The layer's state across calls, and the game's queue and fence.
#[derive(Default)]
struct State {
    layer: Layer<Generator, InputKey>,
    gpu: Gpu,
    /// Set once at load from `CUVEE_NGX_TRACE`; None leaves the layer
    /// untraced, at the cost of one branch per decision.
    tracer: Option<Tracer>,
}

// SAFETY: the generators, queue and fence are D3D12 objects, which may be
// used from any thread; every use is under STATE's lock. Command lists are
// not shared: each call records only on the list its caller passed.
unsafe impl Send for State {}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Runs `f` with the layer and a backend on the given call's objects.
fn with_layer<R>(
    list: *mut GraphicsCommandList,
    params: *const Parameters,
    f: impl FnOnce(&mut Layer<Generator, InputKey>, &mut Evaluation<'_>) -> R,
) -> R {
    let mut guard = state();
    let State { layer, gpu, tracer } = &mut *guard;
    f(
        layer,
        &mut Evaluation {
            gpu,
            tracer: tracer.as_mut(),
            list,
            params,
        },
    )
}

/// Routes one frame: Cuvee's generator makes it, or the real export does.
///
/// # Safety
/// NGX's contract: `list` is the caller's open command list and `params`
/// its live parameter object.
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub unsafe extern "system" fn NVSDK_NGX_D3D12_EvaluateFeature(
    list: *mut GraphicsCommandList,
    handle: *const c_void,
    params: *const Parameters,
    callback: *mut c_void,
) -> u32 {
    load_real();
    // SAFETY: NGX's contract: `params` is the caller's live parameter object
    // and `list` its open command list.
    let call = unsafe { super::call(params) };
    let answer = with_layer(list, params, |layer, backend| layer.evaluate(backend, call));
    match (answer, REAL.get().and_then(|r| r.evaluate)) {
        (Answer::Generated, _) => ngx::SUCCESS,
        // SAFETY: the real export, called with the caller's own arguments.
        (Answer::Forward, Some(real)) => unsafe { real(list, handle, params, callback) },
        (Answer::Forward, None) => ngx::FAIL,
    }
}

fn drain() {
    with_layer(ptr::null_mut(), ptr::null(), |layer, backend| {
        layer.drain(backend)
    });
}

/// Waits for the generator's GPU work, then releases the feature.
///
/// # Safety
/// NGX's contract, as for the real export.
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub unsafe extern "system" fn NVSDK_NGX_D3D12_ReleaseFeature(handle: *mut c_void) -> u32 {
    load_real();
    drain();
    match REAL.get().and_then(|r| r.release) {
        // SAFETY: the real export, called with the caller's own argument.
        Some(real) => unsafe { real(handle) },
        None => ngx::FAIL,
    }
}

/// Waits for the generator's GPU work, then shuts NGX down.
///
/// # Safety
/// NGX's contract, as for the real export.
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub unsafe extern "system" fn NVSDK_NGX_D3D12_Shutdown() -> u32 {
    load_real();
    drain();
    shut_down();
    match REAL.get().and_then(|r| r.shutdown) {
        // SAFETY: the real export.
        Some(real) => unsafe { real() },
        None => ngx::FAIL,
    }
}

/// Waits for the generator's GPU work, then shuts NGX down for `device`.
///
/// # Safety
/// NGX's contract, as for the real export.
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub unsafe extern "system" fn NVSDK_NGX_D3D12_Shutdown1(device: *mut Device) -> u32 {
    load_real();
    drain();
    shut_down();
    match REAL.get().and_then(|r| r.shutdown1) {
        // SAFETY: the real export, called with the caller's own argument.
        Some(real) => unsafe { real(device) },
        None => ngx::FAIL,
    }
}

/// Lets go of the queue and fence, and writes the trace's summary.
fn shut_down() {
    let mut state = state();
    state.gpu.forget();
    if let Some(tracer) = &mut state.tracer {
        tracer.finish();
    }
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}

/// A module's path; the program's for null.
fn module_path(module: Module) -> String {
    let mut buffer = [0u16; PATH_UNITS];
    // SAFETY: the buffer and its length are ours; a null module names the
    // program.
    let n = unsafe { GetModuleFileNameW(module, buffer.as_mut_ptr(), PATH_UNITS as u32) } as usize;
    OsString::from_wide(&buffer[..n.min(PATH_UNITS)])
        .to_string_lossy()
        .into_owned()
}

/// Resolves `name` in the real file.
///
/// # Safety
/// `real` is null or a loaded module.
unsafe fn resolve(real: Module, name: &str) -> *mut c_void {
    if real.is_null() {
        return ptr::null_mut();
    }
    let name: Vec<u8> = name.bytes().chain([0]).collect();
    // SAFETY: the caller's contract; the name is NUL-terminated.
    unsafe { GetProcAddress(real, name.as_ptr().cast()) }
}

/// Writes the marker whole: a temporary file, then one rename over the old.
fn write_marker(text: &str) {
    let path = std::env::var_os("CUVEE_NGX_MARKER")
        .map_or_else(|| PathBuf::from(marker::DEFAULT_PATH), PathBuf::from);
    let mut temporary = path.clone().into_os_string();
    temporary.push(marker::WRITING_SUFFIX);
    let temporary = PathBuf::from(temporary);
    let written = (|| {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = std::fs::File::create(&temporary)?;
        std::io::Write::write_all(&mut file, text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, &path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
}

/// Loads the real `nvngx.dll` once, at the first call through any export:
/// fills the jumps and the own exports' table, opens the trace, and writes
/// the marker. Later calls return at once. The jumps reach it through
/// `first_call` while their slots are empty.
pub(super) extern "system" fn load_real() {
    LOADED.call_once(|| load(ME.load(Ordering::Acquire)));
}

fn load(me: Module) {
    let real_path =
        std::env::var_os("CUVEE_NGX_REAL").unwrap_or_else(|| marker::DEFAULT_REAL.into());
    // SAFETY: the path is NUL-terminated.
    let mut real = unsafe { LoadLibraryW(wide(&real_path).as_ptr()) };
    // A loader that answers the real name with this module would make every
    // jump land on itself; forward nothing then.
    if real == me {
        // SAFETY: drops the reference LoadLibraryW just added to this
        // module, outside DllMain; the loader's own reference keeps it
        // loaded.
        unsafe { FreeLibrary(real) };
        real = ptr::null_mut();
    }
    let mut found = 0;
    for (slot, name) in FORWARD.0.iter().zip(ngx::FORWARDED) {
        // SAFETY: `real` is null or the module just loaded.
        let p = unsafe { resolve(real, name) };
        found += usize::from(!p.is_null());
        slot.store(
            if p.is_null() {
                missing as *mut c_void
            } else {
                p
            },
            Ordering::Release,
        );
    }
    // SAFETY: each export, when present, has the signature NGX declares for
    // its name, which these types spell.
    let own = unsafe {
        let [evaluate, release, shutdown, shutdown1] = ngx::OWN.map(|n| resolve(real, n));
        Real {
            evaluate: (!evaluate.is_null())
                .then(|| std::mem::transmute::<*mut c_void, EvaluateFn>(evaluate)),
            release: (!release.is_null())
                .then(|| std::mem::transmute::<*mut c_void, ReleaseFn>(release)),
            shutdown: (!shutdown.is_null())
                .then(|| std::mem::transmute::<*mut c_void, ShutdownFn>(shutdown)),
            shutdown1: (!shutdown1.is_null())
                .then(|| std::mem::transmute::<*mut c_void, Shutdown1Fn>(shutdown1)),
        }
    };
    found += [
        own.evaluate.is_some(),
        own.release.is_some(),
        own.shutdown.is_some(),
        own.shutdown1.is_some(),
    ]
    .iter()
    .filter(|&&f| f)
    .count();
    let _ = REAL.set(own);
    if let Some(path) = std::env::var_os("CUVEE_NGX_TRACE") {
        state().tracer = Tracer::open(Path::new(&path), found);
    }
    let mut t = SystemTime::default();
    // SAFETY: writes into `t`.
    unsafe { GetSystemTime(&mut t) };
    let real_name = (!real.is_null()).then(|| module_path(real));
    let text = marker::text(&Loaded {
        at: Utc {
            year: t.year,
            month: t.month,
            day: t.day,
            hour: t.hour,
            minute: t.minute,
            second: t.second,
        },
        module: &module_path(me),
        process: &module_path(ptr::null_mut()),
        real: real_name.as_deref(),
        found,
    });
    write_marker(&text);
}

/// The loader's entry: records this module and nothing else (see the
/// module's doc for why the real file is loaded later).
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub extern "system" fn DllMain(me: Module, reason: u32, _reserved: *mut c_void) -> i32 {
    if reason == PROCESS_ATTACH {
        ME.store(me, Ordering::Release);
    }
    1
}

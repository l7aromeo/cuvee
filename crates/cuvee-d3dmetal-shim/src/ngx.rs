//! The NGX functions the library has in place of D3DMetal's, for the frame
//! generator. Each passes the call on to D3DMetal's own; with the frame
//! generator on, they also:
//!
//! - answer `DLSSG.MultiFrameCountMax` on the capability parameters, which
//!   D3DMetal leaves unknown, so that Streamline offers 3x and 4x, once the
//!   generator's pipelines have built ([`interpolator::able`]);
//! - note which of the features the game makes are frame generation's;
//! - read the `DLSSG.*` values of each of its evaluations and hand them, in
//!   order, to the interpolator encodes D3DMetal makes for those
//!   evaluations ([`take`]): one each, on D3DMetal's own thread, once the
//!   command list runs. The camera's jitter, which both have, keeps an
//!   encode from taking another frame's;
//! - have the frame generator wait for the GPU and let go of its
//!   generators before frame generation is released or NGX shuts down;
//! - note with each evaluation the real frame it is for, for pacing to
//!   learn of each batch at its first encode, and tell pacing that frame
//!   generation ended with a release or a shutdown.
//!
//! The parameters are D3DMetal's own objects. Their methods are reached
//! through D3DMetal's exported names, never their vtables, which a bottle's
//! Wine replaces with its own.

use cuvee_d3dmetal::pacing::drain::Ask;
use std::ffi::{CStr, c_char, c_void};
use std::mem::transmute;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use cuvee_d3dmetal::mfg::layer::Call;
use cuvee_d3dmetal::mfg::ngx::{Jitter, Taken, Ticket, Waiting, key, succeeded};
use cuvee_d3dmetal::tally::Tally;

use crate::{apple, interpolator, log, pacing};

/// `NVSDK_NGX_Result_Fail`: what a call answers when D3DMetal lacks it.
const FAIL: u32 = 0xBAD0_0000;
/// The most frames the generator makes per real frame: 4x.
const MAX_FRAMES: i32 = 3;

windows! {
    type Parameters = fn(*mut *mut c_void) -> u32;
}
windows! {
    /// A command list, the feature's kind, its parameters and the place for
    /// its handle.
    type Create = fn(*mut c_void, u32, *mut c_void, *mut *mut c_void) -> u32;
}
windows! {
    type Evaluate = fn(*mut c_void, *const c_void, *const c_void, *mut c_void) -> u32;
}
windows! {
    type Release = fn(*mut c_void) -> u32;
}
windows! {
    type Shutdown = fn() -> u32;
}
windows! {
    /// `NVSDK_NGX_Parameter::Set(const char*, int)`.
    type SetInt = fn(*mut c_void, *const c_char, i32);
}
windows! {
    /// `NVSDK_NGX_Parameter::Get(const char*, unsigned int*) const`.
    type GetUInt = fn(*const c_void, *const c_char, *mut u32) -> u32;
}
windows! {
    /// `NVSDK_NGX_Parameter::Get(const char*, int*) const`.
    type GetInt = fn(*const c_void, *const c_char, *mut i32) -> u32;
}
windows! {
    /// `NVSDK_NGX_Parameter::Get(const char*, float*) const`.
    type GetFloat = fn(*const c_void, *const c_char, *mut f32) -> u32;
}

/// D3DMetal's functions behind the library's, each None when D3DMetal
/// lacks it.
struct Functions {
    capability: Option<Parameters>,
    create: Option<Create>,
    evaluate: Option<Evaluate>,
    release: Option<Release>,
    shutdown: Option<Shutdown>,
    shutdown1: Option<Release>,
    set_int: Option<SetInt>,
    get_uint: Option<GetUInt>,
    get_int: Option<GetInt>,
    get_float: Option<GetFloat>,
}

fn functions() -> &'static Functions {
    static FUNCTIONS: OnceLock<Functions> = OnceLock::new();
    FUNCTIONS.get_or_init(|| {
        // SAFETY: each name is D3DMetal's export of the function NGX's
        // header declares by it, of the type it is given here; a null
        // address is None.
        unsafe {
            Functions {
                capability: transmute::<*mut c_void, Option<Parameters>>(apple::symbol(
                    c"NVSDK_NGX_D3D12_GetCapabilityParameters",
                )),
                create: transmute::<*mut c_void, Option<Create>>(apple::symbol(
                    c"NVSDK_NGX_D3D12_CreateFeature",
                )),
                evaluate: transmute::<*mut c_void, Option<Evaluate>>(apple::symbol(
                    c"NVSDK_NGX_D3D12_EvaluateFeature",
                )),
                release: transmute::<*mut c_void, Option<Release>>(apple::symbol(
                    c"NVSDK_NGX_D3D12_ReleaseFeature",
                )),
                shutdown: transmute::<*mut c_void, Option<Shutdown>>(apple::symbol(
                    c"NVSDK_NGX_D3D12_Shutdown",
                )),
                shutdown1: transmute::<*mut c_void, Option<Release>>(apple::symbol(
                    c"NVSDK_NGX_D3D12_Shutdown1",
                )),
                set_int: transmute::<*mut c_void, Option<SetInt>>(apple::symbol(
                    c"_ZN19NVSDK_NGX_Parameter3SetEPKci",
                )),
                get_uint: transmute::<*mut c_void, Option<GetUInt>>(apple::symbol(
                    c"_ZNK19NVSDK_NGX_Parameter3GetEPKcPj",
                )),
                get_int: transmute::<*mut c_void, Option<GetInt>>(apple::symbol(
                    c"_ZNK19NVSDK_NGX_Parameter3GetEPKcPi",
                )),
                get_float: transmute::<*mut c_void, Option<GetFloat>>(apple::symbol(
                    c"_ZNK19NVSDK_NGX_Parameter3GetEPKcPf",
                )),
            }
        }
    })
}

/// The frame generation evaluations whose encodes have not come yet.
static WAITING: Mutex<Waiting> = Mutex::new(Waiting::new());

fn waiting() -> MutexGuard<'static, Waiting> {
    // A panic aborts the process, so the lock is never poisoned.
    WAITING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The values for the encode at hand, of a frame with `jitter`: those of
/// the evaluation it comes from ([`Waiting::take`]).
pub(crate) fn take(jitter: Jitter) -> Option<Call> {
    static PASSED: Tally = Tally::new();
    let Taken { call, passed } = waiting().take(jitter)?;
    if passed > 0 {
        log::count(
            &PASSED,
            format_args!("frame generation: left out evaluations that got no encode: {passed}"),
        );
    }
    Some(call)
}

/// Forgets every evaluation waiting for its encode: frame generation goes.
fn forget() {
    waiting().forget();
}

/// Queues the values of an evaluation of the feature `handle` for its
/// encode, when it is frame generation's.
fn queue(handle: *const c_void, jitter: Option<Jitter>, call: Call) -> Option<Ticket> {
    let queued = waiting().queue(handle.addr(), jitter, call)?;
    if queued.restarted {
        log::say(format_args!(
            "frame generation: encodes stopped following evaluations; started again"
        ));
    }
    Some(queued.ticket)
}

/// A whole-number parameter of D3DMetal's `params`, as unsigned or signed,
/// or None when it is not set.
fn number(params: *const c_void, key: &CStr) -> Option<u32> {
    let f = functions();
    if let Some(get) = f.get_uint {
        let mut value = 0u32;
        // SAFETY: D3DMetal's own parameter object, its own method, a C
        // string and a place for the answer.
        if succeeded(unsafe { get(params, key.as_ptr(), &mut value) }) {
            return Some(value);
        }
    }
    let get = f.get_int?;
    let mut value = 0i32;
    // SAFETY: as above.
    succeeded(unsafe { get(params, key.as_ptr(), &mut value) }).then_some(value as u32)
}

/// A decimal parameter of D3DMetal's `params`, or None when it is not set.
fn decimal(params: *const c_void, key: &CStr) -> Option<f32> {
    let get = functions().get_float?;
    let mut value = 0f32;
    // SAFETY: as in `number`.
    succeeded(unsafe { get(params, key.as_ptr(), &mut value) }).then_some(value)
}

/// The jitter of an evaluation's frame, or None when it is not set.
fn jitter(params: *const c_void) -> Option<Jitter> {
    let x = decimal(params, key::JITTER_OFFSET_X)?;
    Some((x, decimal(params, key::JITTER_OFFSET_Y)?))
}

/// What routing reads of an evaluation's parameters.
fn call(params: *const c_void) -> Call {
    Call {
        count: number(params, key::MULTI_FRAME_COUNT),
        index: number(params, key::MULTI_FRAME_INDEX),
        mvec_jittered: number(params, key::MVEC_JITTERED).map(|jittered| jittered != 0),
        reset: number(params, key::RESET).is_some_and(|reset| reset != 0),
        seen: pacing::seen(),
        // Pacing decides it at the batch's encode.
        ask: Ask::Nothing,
    }
}

windows! {
    /// D3DMetal's capability parameters, which say 4x is possible when the
    /// frame generator is on.
    ///
    /// # Safety
    ///
    /// `out` is null or a place for a pointer, as NGX's header says.
    #[unsafe(no_mangle)]
    pub(crate) fn NVSDK_NGX_D3D12_GetCapabilityParameters(out: *mut *mut c_void) -> u32 {
        let f = functions();
        let Some(capability) = f.capability else {
            return FAIL;
        };
        // SAFETY: D3DMetal's function, given what the caller gave.
        let result = unsafe { capability(out) };
        if succeeded(result) && interpolator::able() && !out.is_null() {
            // SAFETY: on success D3DMetal wrote its object's address there.
            let params = unsafe { *out };
            if let (false, Some(set)) = (params.is_null(), f.set_int) {
                // SAFETY: D3DMetal's own object and method, and a C string.
                unsafe { set(params, key::MULTI_FRAME_COUNT_MAX.as_ptr(), MAX_FRAMES) };
                log::say(format_args!("frame generation offers up to {}x", MAX_FRAMES + 1));
            }
        }
        result
    }
}

windows! {
    /// D3DMetal's making of a feature, noted when it is frame generation's.
    ///
    /// # Safety
    ///
    /// The arguments are NGX's, as its header says.
    #[unsafe(no_mangle)]
    pub(crate) fn NVSDK_NGX_D3D12_CreateFeature(
        list: *mut c_void,
        kind: u32,
        params: *mut c_void,
        out: *mut *mut c_void
    ) -> u32 {
        let Some(create) = functions().create else {
            return FAIL;
        };
        // SAFETY: D3DMetal's function, given what the caller gave.
        let result = unsafe { create(list, kind, params, out) };
        if succeeded(result) && !out.is_null() {
            // SAFETY: on success D3DMetal wrote the feature's handle there.
            let handle = unsafe { *out };
            waiting().made(kind, handle.addr());
        }
        result
    }
}

windows! {
    /// D3DMetal's evaluation, with frame generation's `DLSSG.*` values
    /// queued for the interpolator encode it leads to.
    ///
    /// # Safety
    ///
    /// The arguments are NGX's, as its header says.
    #[unsafe(no_mangle)]
    pub(crate) fn NVSDK_NGX_D3D12_EvaluateFeature(
        list: *mut c_void,
        handle: *const c_void,
        params: *const c_void,
        callback: *mut c_void
    ) -> u32 {
        let Some(evaluate) = functions().evaluate else {
            return FAIL;
        };
        let queued = (interpolator::on() && !params.is_null())
            .then(|| (jitter(params), call(params)))
            .and_then(|(jitter, call)| queue(handle, jitter, call));
        // SAFETY: D3DMetal's function, given what the caller gave.
        let result = unsafe { evaluate(list, handle, params, callback) };
        if let (Some(ticket), false) = (queued, succeeded(result)) {
            waiting().withdraw(ticket);
        }
        result
    }
}

windows! {
    /// D3DMetal's release of a feature: of frame generation's, once the
    /// frame generator is done with its generators.
    ///
    /// # Safety
    ///
    /// `handle` is NGX's, as its header says.
    #[unsafe(no_mangle)]
    pub(crate) fn NVSDK_NGX_D3D12_ReleaseFeature(handle: *mut c_void) -> u32 {
        if waiting().release(handle.addr()) {
            interpolator::drain();
            pacing::ended();
        }
        match functions().release {
            // SAFETY: D3DMetal's function, given what the caller gave.
            Some(release) => unsafe { release(handle) },
            None => FAIL,
        }
    }
}

windows! {
    /// D3DMetal's shutdown, once the frame generator is done with its
    /// generators.
    ///
    /// # Safety
    ///
    /// None beyond NGX's.
    #[unsafe(no_mangle)]
    pub(crate) fn NVSDK_NGX_D3D12_Shutdown() -> u32 {
        forget();
        interpolator::drain();
        pacing::ended();
        match functions().shutdown {
            // SAFETY: D3DMetal's function, which takes nothing.
            Some(shutdown) => unsafe { shutdown() },
            None => FAIL,
        }
    }
}

windows! {
    /// D3DMetal's shutdown for one device, once the frame generator is done
    /// with its generators.
    ///
    /// # Safety
    ///
    /// `device` is NGX's, as its header says.
    #[unsafe(no_mangle)]
    pub(crate) fn NVSDK_NGX_D3D12_Shutdown1(device: *mut c_void) -> u32 {
        forget();
        interpolator::drain();
        pacing::ended();
        match functions().shutdown1 {
            // SAFETY: D3DMetal's function, given what the caller gave.
            Some(shutdown) => unsafe { shutdown(device) },
            None => FAIL,
        }
    }
}

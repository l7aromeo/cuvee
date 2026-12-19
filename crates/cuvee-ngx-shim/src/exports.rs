//! The DLL's face: its 28 exports, the real `nvngx.dll` they pass to, and
//! the game's objects [`cuvee_ngx::layer`] works through.
//!
//! 24 exports are jumps to the real file's export of the same name, so
//! their arguments and results pass untouched whatever their signatures.
//! The other four are the layer's own: `EvaluateFeature` routes each frame,
//! and `ReleaseFeature`, `Shutdown` and `Shutdown1` first wait for the
//! generator's GPU work. The exports and the loader's entry exist only on
//! Windows; the rest also builds on the Mac, for the harness.

use std::ffi::{CStr, c_char, c_void};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::ptr;
use std::sync::atomic::AtomicPtr;
use std::time::{Duration, Instant};

use cuvee_ngx::layer::{Backend, Call, Failure};
use cuvee_ngx::ngx::{self, key};
use cuvee_ngx::trace::{self, Event, Trace};

use crate::d3d12::*;
use crate::interp::{E_INVALIDARG, E_POINTER, E_UNSUPPORTED, FrameInputs, Generator};

/// The real file's exports the 24 jumps go through, in [`ngx::FORWARDED`]'s
/// order. All are null until the first call through any export, which
/// loads the real file and fills every slot: with the real export, or with
/// [`missing`] when the real file lacks it. A jump reads its slot as a
/// plain pointer.
#[repr(C)]
pub struct Forward(pub [AtomicPtr<c_void>; ngx::FORWARDED.len()]);

pub static FORWARD: Forward =
    Forward([const { AtomicPtr::new(ptr::null_mut()) }; ngx::FORWARDED.len()]);

/// What an export the real file lacks answers.
pub extern "system" fn missing() -> u32 {
    ngx::FAIL
}

/// Declares the jumps, in order, and checks their names against
/// [`ngx::FORWARDED`] in a test.
macro_rules! forwarded {
    ($($slot:literal $name:ident),* $(,)?) => {
        $(
            /// Jumps to the real file's export of the same name.
            #[cfg(windows)]
            #[allow(non_snake_case)]
            #[unsafe(naked)]
            #[unsafe(no_mangle)]
            pub extern "system" fn $name() {
                // A filled slot is jumped to with every register and the
                // stack as the caller left them. An empty one hands its
                // number to `first_call` in r11, which, like rax, carries
                // no argument in the Windows x64 convention.
                core::arch::naked_asm!(
                    "mov rax, qword ptr [rip + {table} + {offset}]",
                    "test rax, rax",
                    "jz 2f",
                    "jmp rax",
                    "2:",
                    "mov r11d, {slot}",
                    "jmp {first}",
                    table = sym FORWARD,
                    offset = const $slot * size_of::<usize>(),
                    slot = const $slot,
                    first = sym first_call,
                );
            }
        )*
        /// The jumps' names, by slot.
        pub const JUMPS: [&str; ngx::FORWARDED.len()] = [$(stringify!($name)),*];
    };
}

/// Where a jump goes while its slot is empty: keeps the caller's argument
/// registers (rcx, rdx, r8, r9 and xmm0 to xmm3; arguments past the fourth
/// are on the caller's stack, which this leaves as it was), has
/// [`windows::load_real`] fill every slot, and jumps to the slot numbered in
/// r11. The real file is loaded here, at the first call, rather than in
/// DllMain, where the loader lock is held.
#[cfg(windows)]
#[unsafe(naked)]
extern "system" fn first_call() {
    // On entry rsp is 8 past a 16-byte boundary (the caller's return
    // address); the push makes it a boundary, so the saves below are
    // aligned for movaps and the call starts aligned with its 32 bytes of
    // shadow space at rsp.
    core::arch::naked_asm!(
        "push r11",
        "sub rsp, 0x80",
        "mov [rsp + 0x20], rcx",
        "mov [rsp + 0x28], rdx",
        "mov [rsp + 0x30], r8",
        "mov [rsp + 0x38], r9",
        "movaps [rsp + 0x40], xmm0",
        "movaps [rsp + 0x50], xmm1",
        "movaps [rsp + 0x60], xmm2",
        "movaps [rsp + 0x70], xmm3",
        "call {load}",
        "movaps xmm3, [rsp + 0x70]",
        "movaps xmm2, [rsp + 0x60]",
        "movaps xmm1, [rsp + 0x50]",
        "movaps xmm0, [rsp + 0x40]",
        "mov r9, [rsp + 0x38]",
        "mov r8, [rsp + 0x30]",
        "mov rdx, [rsp + 0x28]",
        "mov rcx, [rsp + 0x20]",
        "add rsp, 0x80",
        "pop r11",
        "lea rax, [rip + {table}]",
        "jmp qword ptr [rax + r11 * 8]",
        load = sym windows::load_real,
        table = sym FORWARD,
    );
}

forwarded!(
    0 NVSDK_NGX_D3D11_AllocateParameters,
    1 NVSDK_NGX_D3D11_CreateFeature,
    2 NVSDK_NGX_D3D11_DestroyParameters,
    3 NVSDK_NGX_D3D11_EvaluateFeature,
    4 NVSDK_NGX_D3D11_GetCapabilityParameters,
    5 NVSDK_NGX_D3D11_GetFeatureRequirements,
    6 NVSDK_NGX_D3D11_GetParameters,
    7 NVSDK_NGX_D3D11_GetScratchBufferSize,
    8 NVSDK_NGX_D3D11_Init,
    9 NVSDK_NGX_D3D11_Init_Ext,
    10 NVSDK_NGX_D3D11_Init_ProjectID,
    11 NVSDK_NGX_D3D11_ReleaseFeature,
    12 NVSDK_NGX_D3D11_Shutdown,
    13 NVSDK_NGX_D3D11_Shutdown1,
    14 NVSDK_NGX_D3D12_AllocateParameters,
    15 NVSDK_NGX_D3D12_CreateFeature,
    16 NVSDK_NGX_D3D12_DestroyParameters,
    17 NVSDK_NGX_D3D12_GetCapabilityParameters,
    18 NVSDK_NGX_D3D12_GetFeatureRequirements,
    19 NVSDK_NGX_D3D12_GetParameters,
    20 NVSDK_NGX_D3D12_GetScratchBufferSize,
    21 NVSDK_NGX_D3D12_Init,
    22 NVSDK_NGX_D3D12_Init_Ext,
    23 NVSDK_NGX_D3D12_Init_ProjectID,
);

/// `NVSDK_NGX_Parameter`, the object NGX passes the game's settings in.
#[repr(C)]
pub struct Parameters {
    pub vtbl: *const ParametersVtbl,
}

/// The parameter object's methods the layer calls, in the order callers
/// see them (MSVC's), as the traced runs measured.
#[repr(C)]
pub struct ParametersVtbl {
    pub skip_0_3: [Skip; 4],
    pub set_u32: unsafe extern "system" fn(*mut Parameters, *const c_char, u32),
    pub skip_5_7: [Skip; 3],
    pub get_ptr:
        unsafe extern "system" fn(*const Parameters, *const c_char, *mut *mut c_void) -> u32,
    pub skip_9_10: [Skip; 2],
    pub get_i32: unsafe extern "system" fn(*const Parameters, *const c_char, *mut i32) -> u32,
    pub get_u32: unsafe extern "system" fn(*const Parameters, *const c_char, *mut u32) -> u32,
    pub skip_13: Skip,
    pub get_f32: unsafe extern "system" fn(*const Parameters, *const c_char, *mut f32) -> u32,
}

const _: () = {
    use std::mem::offset_of;
    assert!(offset_of!(ParametersVtbl, set_u32) == 4 * size_of::<Skip>());
    assert!(offset_of!(ParametersVtbl, get_ptr) == 8 * size_of::<Skip>());
    assert!(offset_of!(ParametersVtbl, get_i32) == 11 * size_of::<Skip>());
    assert!(offset_of!(ParametersVtbl, get_u32) == 12 * size_of::<Skip>());
    assert!(offset_of!(ParametersVtbl, get_f32) == 14 * size_of::<Skip>());
};

/// Reads one setting with getter `$get` into a value that starts as
/// `$empty`, or None when the object is null or does not have it. Only
/// inside `unsafe`: a non-null object is live.
macro_rules! get {
    ($params:expr, $get:ident, $key:expr, $empty:expr) => {{
        let params: *const Parameters = $params;
        let mut value = $empty;
        if !params.is_null()
            && ((*(*params).vtbl).$get)(params, $key.as_ptr(), &mut value) == ngx::SUCCESS
        {
            Some(value)
        } else {
            None
        }
    }};
}

/// The parts of an `EvaluateFeature` routing reads.
///
/// # Safety
/// `params` is null or a live parameter object.
pub unsafe fn call(params: *const Parameters) -> Call {
    // SAFETY: the caller's contract.
    unsafe {
        Call {
            count: get!(params, get_u32, key::MULTI_FRAME_COUNT, 0u32),
            index: get!(params, get_u32, key::MULTI_FRAME_INDEX, 0u32),
            reset: get!(params, get_i32, key::RESET, 0i32).is_some_and(|r| r != 0),
        }
    }
}

/// A resource setting, or None when unset or null.
///
/// # Safety
/// `params` is null or a live parameter object.
unsafe fn resource(params: *const Parameters, name: &CStr) -> Option<*mut Resource> {
    // SAFETY: the caller's contract.
    unsafe { get!(params, get_ptr, name, ptr::null_mut::<c_void>()) }
        .filter(|p| !p.is_null())
        .map(|p| p.cast::<Resource>())
}

/// The state the layer is told the game's inputs and output are in. NGX is
/// not told Streamline's states, and D3DMetal keeps none.
const INPUT_STATE: i32 = state::COMMON;

/// The game's queue (`DLSSG.CmdQueue`), held with a reference, and the
/// layer's fence on it, made once a device is known.
pub struct Gpu {
    queue: *mut CommandQueue,
    fence: *mut Fence,
}

impl Default for Gpu {
    fn default() -> Self {
        Self {
            queue: ptr::null_mut(),
            fence: ptr::null_mut(),
        }
    }
}

/// How often [`Backend::wait`] looks at the fence. It waits only while the
/// feature or NGX goes, at most [`cuvee_ngx::layer::DRAIN_TIMEOUT`].
const WAIT_STEP: Duration = Duration::from_millis(1);

impl Gpu {
    /// Holds the game's queue when it names one other than the held one.
    ///
    /// # Safety
    /// `params` is null or a live parameter object, whose queue, if set, is
    /// a live `ID3D12CommandQueue`.
    unsafe fn keep_queue(&mut self, params: *const Parameters) {
        // SAFETY: the caller's contract; AddRef and Release balance the
        // reference held.
        unsafe {
            let queue = get!(params, get_ptr, key::QUEUE, ptr::null_mut::<c_void>())
                .unwrap_or(ptr::null_mut())
                .cast::<CommandQueue>();
            if queue.is_null() || queue == self.queue {
                return;
            }
            com!(queue.cast::<Unknown>(), add_ref);
            if !self.queue.is_null() {
                com!(self.queue.cast::<Unknown>(), release);
            }
            self.queue = queue;
        }
    }

    /// Makes the fence once, on `device`.
    ///
    /// # Safety
    /// `device` is a live `ID3D12Device`.
    unsafe fn make_fence(&mut self, device: *mut Device) {
        if !self.fence.is_null() {
            return;
        }
        let mut fence: *mut c_void = ptr::null_mut();
        // SAFETY: the caller's contract; the out pointer is ours.
        let hr = unsafe { com!(device, create_fence, 0, 0, &IID_FENCE, &mut fence) };
        if hr >= 0 {
            self.fence = fence.cast();
        }
    }

    /// Lets go of the queue and the fence, when NGX shuts down.
    pub fn forget(&mut self) {
        // SAFETY: each is null or holds the reference this struct took.
        unsafe {
            if !self.fence.is_null() {
                com!(self.fence.cast::<Unknown>(), release);
            }
            if !self.queue.is_null() {
                com!(self.queue.cast::<Unknown>(), release);
            }
        }
        *self = Self::default();
    }
}

/// The inputs' sizes and formats: inputs refused once are not tried again
/// until these change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputKey {
    width: u64,
    height: u32,
    colour: i32,
    depth: i32,
    motion: i32,
    ui: bool,
}

/// The trace file `CUVEE_NGX_TRACE` names, and what is written to it.
pub struct Tracer {
    file: File,
    start: Instant,
    trace: Trace,
    /// Lines waiting to be written, kept to reuse its allocation.
    out: String,
}

impl Tracer {
    /// Opens `path` to append to, and writes the header; None when it
    /// cannot be opened, which leaves the layer untraced.
    pub fn open(path: &Path, found: usize) -> Option<Self> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .ok()?;
        let mut tracer = Self {
            file,
            start: Instant::now(),
            trace: Trace::default(),
            out: trace::header(found),
        };
        tracer.flush();
        Some(tracer)
    }

    fn note(&mut self, event: Event) {
        self.trace.event(self.start.elapsed(), event, &mut self.out);
        self.flush();
    }

    /// Writes the count summary, when NGX shuts down.
    pub fn finish(&mut self) {
        self.trace.summary(self.start.elapsed(), &mut self.out);
        self.flush();
    }

    /// Appends the waiting lines. A failed write loses them: the trace
    /// never changes what the layer does.
    fn flush(&mut self) {
        if !self.out.is_empty() {
            let _ = self.file.write_all(self.out.as_bytes());
            self.out.clear();
        }
    }
}

/// One `EvaluateFeature`'s view of the game's objects.
pub struct Evaluation<'a> {
    pub gpu: &'a mut Gpu,
    /// The trace, when `CUVEE_NGX_TRACE` named a file.
    pub tracer: Option<&'a mut Tracer>,
    pub list: *mut GraphicsCommandList,
    pub params: *const Parameters,
}

impl Evaluation<'_> {
    fn inputs(&self) -> FrameInputs {
        // SAFETY: an Evaluation is made only with a null or live parameter
        // object, whose resources are live resources of the game's device.
        unsafe {
            let (colour, ui) = ngx::colour_and_ui(
                resource(self.params, key::BACKBUFFER),
                resource(self.params, key::HUDLESS),
                resource(self.params, key::UI),
            );
            FrameInputs {
                colour: colour.unwrap_or(ptr::null_mut()),
                depth: resource(self.params, key::DEPTH).unwrap_or(ptr::null_mut()),
                motion: resource(self.params, key::MOTION).unwrap_or(ptr::null_mut()),
                ui: ui.unwrap_or(ptr::null_mut()),
                motion_scale: (
                    get!(self.params, get_f32, key::MOTION_SCALE_X, 0f32).unwrap_or(1.0),
                    get!(self.params, get_f32, key::MOTION_SCALE_Y, 0f32).unwrap_or(1.0),
                ),
                depth_inverted: get!(self.params, get_i32, key::DEPTH_INVERTED, 0i32)
                    .is_some_and(|d| d != 0),
                state: INPUT_STATE,
            }
        }
    }
}

/// A resource's description, or the default one for null.
///
/// # Safety
/// `resource` is null or live.
unsafe fn desc(resource: *mut Resource) -> ResourceDesc {
    let mut d = ResourceDesc::default();
    if !resource.is_null() {
        // SAFETY: the caller's contract; GetDesc writes into `d`.
        unsafe { com!(resource, get_desc, &mut d) };
    }
    d
}

fn failure(hr: HResult) -> Failure {
    match hr {
        E_UNSUPPORTED => Failure::Unsupported,
        E_INVALIDARG => Failure::Changed,
        hr => Failure::Failed(hr),
    }
}

impl Backend for Evaluation<'_> {
    type Generator = Generator;
    type Key = InputKey;

    fn key(&mut self) -> InputKey {
        let i = self.inputs();
        // SAFETY: the inputs' resources are null or live (see `inputs`).
        let (c, d, m) = unsafe { (desc(i.colour), desc(i.depth), desc(i.motion)) };
        InputKey {
            width: c.width,
            height: c.height,
            colour: c.format,
            depth: d.format,
            motion: m.format,
            ui: !i.ui.is_null(),
        }
    }

    fn create(&mut self) -> Result<Generator, Failure> {
        let inputs = self.inputs();
        if inputs.colour.is_null() {
            return Err(Failure::Failed(E_POINTER));
        }
        let mut device: *mut c_void = ptr::null_mut();
        // SAFETY: the colour input is live (see `inputs`); GetDevice adds a
        // reference to the device, released below once the generator and
        // the fence hold their own.
        unsafe {
            let hr = com!(inputs.colour, get_device, &IID_DEVICE, &mut device);
            if hr < 0 || device.is_null() {
                return Err(Failure::Failed(hr));
            }
            let device = device.cast::<Device>();
            self.gpu.keep_queue(self.params);
            self.gpu.make_fence(device);
            let made = Generator::new(device, &inputs).map_err(failure);
            com!(device.cast::<Unknown>(), release);
            made
        }
    }

    fn set_inputs(&mut self, generator: &mut Generator) -> Result<(), Failure> {
        let inputs = self.inputs();
        // SAFETY: the inputs are live resources of the generator's device,
        // used by this frame's lists, which the game executes before it
        // releases them.
        unsafe { generator.set_inputs(&inputs) }.map_err(failure)
    }

    fn reset(&mut self, generator: &mut Generator) {
        generator.reset();
    }

    fn generate(&mut self, generator: &mut Generator, phases: &[f32]) -> Result<(), Failure> {
        // SAFETY: the parameter object is live; the game's list is open
        // for recording, and its frames' lists execute in order on one queue.
        unsafe {
            self.gpu.keep_queue(self.params);
            generator.generate(self.list, phases)
        }
        .map_err(failure)
    }

    fn copy_out(&mut self, generator: &mut Generator, phase: usize) -> Result<(), Failure> {
        // SAFETY: as for `generate`; the output is a live resource of the
        // game's device.
        unsafe {
            let output = resource(self.params, key::OUTPUT).unwrap_or(ptr::null_mut());
            generator.copy_out(self.list, phase, output, INPUT_STATE)
        }
        .map_err(failure)
    }

    fn signal(&mut self, value: u64) -> bool {
        if self.gpu.queue.is_null() || self.gpu.fence.is_null() {
            return false;
        }
        // SAFETY: both are held by `Gpu`.
        unsafe { com!(self.gpu.queue, signal, self.gpu.fence, value) >= 0 }
    }

    fn completed(&mut self) -> Option<u64> {
        if self.gpu.queue.is_null() || self.gpu.fence.is_null() {
            return None;
        }
        // SAFETY: the fence is held by `Gpu`.
        Some(unsafe { com!(self.gpu.fence, get_completed_value) })
    }

    fn note(&mut self, event: Event) {
        if let Some(tracer) = &mut self.tracer {
            tracer.note(event);
        }
    }

    fn wait(&mut self, value: u64, timeout: Duration) -> bool {
        let start = Instant::now();
        loop {
            if self.completed().is_some_and(|c| c >= value) {
                return true;
            }
            if start.elapsed() >= timeout {
                return false;
            }
            std::thread::sleep(WAIT_STEP);
        }
    }
}

#[cfg(windows)]
pub mod windows;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_jumps_are_the_forwarded_exports_in_order() {
        assert_eq!(JUMPS, ngx::FORWARDED);
    }

    #[test]
    fn hresults_map_to_failures() {
        assert_eq!(failure(E_UNSUPPORTED), Failure::Unsupported);
        assert_eq!(failure(E_INVALIDARG), Failure::Changed);
        assert_eq!(failure(E_POINTER), Failure::Failed(E_POINTER));
    }
}

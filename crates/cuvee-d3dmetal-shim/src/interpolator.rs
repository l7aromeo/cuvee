//! The frame generator in D3DMetal's process: it takes MetalFX's frame
//! interpolator encodes that `cuvee_d3dmetal::mfg::layer` gives to Cuvee.
//!
//! D3DMetal makes its interpolator through the public
//! `-[MTLFXFrameInterpolatorDescriptor newFrameInterpolatorWithDevice:compiler:]`,
//! and encodes it with the interpolator's `encodeToCommandBuffer:` once per
//! generated frame, on its own thread once the command list holding NGX's
//! evaluation of that frame runs. The library replaces both methods'
//! implementations. The first makes the generator's pipelines on the
//! interpolator's device, so that no frame waits for them, and replaces the
//! encode of the interpolator's class. The encode asks the layer, with its
//! evaluation's values ([`ngx::take`]); a frame the layer leaves to MetalFX
//! goes to the original encode unchanged.
//!
//! Cuvee's work goes on the same command buffer, into the interpolator's
//! own output, between a wait for and an update of the interpolator's fence
//! when it has one, as MetalFX's would.

use std::ffi::CStr;
use std::mem::transmute;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use cuvee_cpu::settings::OWN_FRAME_GENERATION;
use cuvee_d3dmetal::mfg::layer::{self, Answer, Backend, Call, Layer};
use cuvee_d3dmetal::mfg::layer::{Route, route};
use cuvee_d3dmetal::mfg::trace::{self, Described, Event, Trace};
use cuvee_d3dmetal::mfg::{Inputs, Refusal, Texture};
use cuvee_d3dmetal::pacing::drain::Ask;
use cuvee_d3dmetal::pacing::handoff::{batch_of, continues};
use cuvee_d3dmetal::tally::Tally;
use objc2::Message;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, ProtocolObject, Sel};
use objc2::sel;
use objc2_metal::{
    MTL4CommandBuffer, MTL4CommandEncoder, MTL4ComputeCommandEncoder, MTLCreateSystemDefaultDevice,
    MTLDevice, MTLFence, MTLGPUFamily, MTLStages, MTLTexture,
};
use objc2_metal_fx::{MTL4FXFrameInterpolator, MTLFXFrameInterpolatorBase};

use crate::generator::{self, Frame, Generator, Kernels, Object, compute_encoder};
use crate::marker::Marker;
use crate::{conf, log, ngx, pacing};

/// Whether the frame generator is on: turned on ([`turned_on`]) and both
/// methods replaced. Off, the library changes nothing of NGX's or MetalFX's.
static ON: AtomicBool = AtomicBool::new(false);

/// The original implementations of the two methods.
static NEW: OnceLock<Imp> = OnceLock::new();
static ENCODE: OnceLock<Imp> = OnceLock::new();

/// What pacing asked of the batch being encoded ([`ASKS`]). Read and
/// written on D3DMetal's encode thread alone.
static ASKED: AtomicU8 = AtomicU8::new(0);

/// The asks [`ASKED`] holds, by index.
const ASKS: [Ask; 3] = [Ask::Nothing, Ask::Drain, Ask::Refill];

fn set_asked(ask: Ask) {
    let code = ASKS.iter().position(|&a| a == ask).unwrap_or(0);
    ASKED.store(code as u8, Ordering::Relaxed);
}

fn asked() -> Ask {
    ASKS.get(usize::from(ASKED.load(Ordering::Relaxed)))
        .copied()
        .unwrap_or(Ask::Nothing)
}

/// Refills whose extra frame could not be copied, told now and then.
static EXTRA_REFUSED: Tally = Tally::new();

/// The layer and what lives across encodes.
static STATE: Mutex<Option<State>> = Mutex::new(None);

/// Whether the layer holds a generator, in use or retired: `idle` has
/// nothing to do otherwise. Written under STATE's lock.
static ALIVE: AtomicBool = AtomicBool::new(false);

type New = unsafe extern "C-unwind" fn(
    *mut AnyObject,
    Sel,
    *mut AnyObject,
    *mut AnyObject,
) -> *mut AnyObject;
type Encode = unsafe extern "C-unwind" fn(
    &ProtocolObject<dyn MTL4FXFrameInterpolator>,
    Sel,
    &ProtocolObject<dyn MTL4CommandBuffer>,
);

/// Whether the frame generator is on.
pub(crate) fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Whether the generator can make frames here: it is on, the system's GPU
/// has Metal 4, and the generator's pipelines build on it. Games are
/// offered 3x and 4x only then, since without the generator they would get
/// MetalFX's midpoint and repeats of the real frame. Checked once; the
/// pipelines made are kept for the interpolator D3DMetal makes on that GPU.
pub(crate) fn able() -> bool {
    static ABLE: OnceLock<bool> = OnceLock::new();
    on() && *ABLE.get_or_init(|| {
        let Some(device) = MTLCreateSystemDefaultDevice() else {
            log::say(format_args!("frame generation is off: no GPU"));
            return false;
        };
        if !device.supportsFamily(MTLGPUFamily::Metal4) {
            log::say(format_args!(
                "frame generation is off: the GPU has no Metal 4"
            ));
            return false;
        }
        prepare(&device);
        lock().as_ref().is_some_and(|state| state.kernels.is_some())
    })
}

/// Whether the frame generator is turned on: by the game's environment, or,
/// where that does not say, by the settings.
fn turned_on() -> bool {
    let (variable, on) = OWN_FRAME_GENERATION;
    std::env::var_os(variable).map_or_else(
        || conf::settings().frame_generation.is_some(),
        |value| value == on,
    )
}

/// Starts the frame generator where it is turned on: replaces the
/// descriptor's method that makes Metal 4 interpolators. Called once, as the
/// library loads.
pub(crate) fn start() {
    if !turned_on() {
        return;
    }
    const DESCRIPTOR: &CStr = c"MTLFXFrameInterpolatorDescriptor";
    let method = AnyClass::get(DESCRIPTOR)
        .and_then(|class| class.instance_method(sel!(newFrameInterpolatorWithDevice:compiler:)));
    let Some(method) = method else {
        log::say(format_args!(
            "frame generation is off: MetalFX has no Metal 4 frame interpolator"
        ));
        return;
    };
    // SAFETY: `new` takes and returns what the method does: the descriptor,
    // the selector, a device and a compiler, returning a retained
    // interpolator or nil. It calls the original with the same arguments.
    let original = unsafe { method.set_implementation(transmute::<New, Imp>(new)) };
    let _ = NEW.set(original);
    ON.store(true, Ordering::Relaxed);
    log::say(format_args!("frame generation is on"));
}

/// The descriptor's method, replaced: the original's interpolator, with
/// the generator's pipelines made on its device and its class's encode
/// replaced.
unsafe extern "C-unwind" fn new(
    descriptor: *mut AnyObject,
    selector: Sel,
    device: *mut AnyObject,
    compiler: *mut AnyObject,
) -> *mut AnyObject {
    let Some(original) = NEW.get() else {
        return std::ptr::null_mut();
    };
    // SAFETY: the method's original implementation, of this type (see
    // `start`), given the caller's arguments.
    let made = unsafe { transmute::<Imp, New>(*original)(descriptor, selector, device, compiler) };
    // SAFETY: a non-null object is the interpolator the method returns.
    if let Some(interpolator) = unsafe { made.as_ref() } {
        replace_encode(interpolator.class());
    }
    // SAFETY: the method's `device` is an MTLDevice, or nil.
    if let Some(device) = unsafe { device.cast::<ProtocolObject<dyn MTLDevice>>().as_ref() } {
        prepare(device);
    }
    made
}

/// Replaces `encodeToCommandBuffer:` of the interpolators' class, once.
fn replace_encode(class: &AnyClass) {
    static REPLACED: OnceLock<()> = OnceLock::new();
    REPLACED.get_or_init(|| {
        let Some(method) = class.instance_method(sel!(encodeToCommandBuffer:)) else {
            log::say(format_args!(
                "frame generation is off: the interpolator has no encode"
            ));
            ON.store(false, Ordering::Relaxed);
            return;
        };
        // SAFETY: `encode` takes what the Metal 4 interpolator's method
        // takes, which this class's is: it was made by the compiler variant.
        // It calls the original with the same arguments.
        let original = unsafe { method.set_implementation(transmute::<Encode, Imp>(encode)) };
        let _ = ENCODE.set(original);
    });
}

/// Makes the generator's pipelines on `device`, so that no frame waits.
fn prepare(device: &ProtocolObject<dyn MTLDevice>) {
    let mut state = lock();
    let state = state.get_or_insert_with(State::default);
    let same = state.kernels.as_ref().is_some_and(|(made_on, _)| {
        std::ptr::eq::<ProtocolObject<dyn MTLDevice>>(&**made_on, device)
    });
    if same {
        return;
    }
    match Kernels::new(device) {
        Ok(kernels) => state.kernels = Some((device.retain(), kernels)),
        Err(failure) => log::say(format_args!("frame generation: {failure:?}")),
    }
}

/// The interpolator's encode, replaced.
unsafe extern "C-unwind" fn encode(
    interpolator: &ProtocolObject<dyn MTL4FXFrameInterpolator>,
    selector: Sel,
    command_buffer: &ProtocolObject<dyn MTL4CommandBuffer>,
) {
    // SAFETY: plain properties of the interpolator being encoded, read on
    // the thread encoding it.
    let jitter = unsafe { (interpolator.jitterOffsetX(), interpolator.jitterOffsetY()) };
    let mut call = ngx::take(jitter);
    // Each encode is one generated frame D3DMetal presents after it; the
    // first begins its batch, which pacing may drain or refill when Cuvee
    // makes it.
    if let Some(call) = &mut call {
        if let Some(generated) = batch_of(call.count, call.index) {
            pacing::batch(call.seen, generated);
            let cuvee = on()
                && matches!(
                    route(call.count, Some(1), Ask::Nothing),
                    Route::Cuvee { .. }
                );
            set_asked(if cuvee {
                pacing::asked(generated)
            } else {
                Ask::Nothing
            });
        } else if continues(call.count, call.index) {
            pacing::encoded();
        } else {
            set_asked(Ask::Nothing);
        }
        call.ask = asked();
        // The frame waits in the interpolator's output to be handed over,
        // whoever makes it.
        let part = batch_of(call.count, call.index).is_some() || continues(call.count, call.index);
        // SAFETY: a property of the interpolator being encoded, read on
        // the thread encoding it.
        if part && let Some(output) = unsafe { interpolator.outputTexture() } {
            pacing::made(command_buffer, &output, call.index.unwrap_or(1));
            watch_copies(command_buffer);
        }
    }
    let answer = match call {
        Some(call) if on() => {
            let mut state = lock();
            let state = state.get_or_insert_with(State::default);
            state.encode(interpolator, command_buffer, call)
        }
        _ => Answer::Forward,
    };
    if answer == Answer::Generated {
        pacing::watch_commit(command_buffer);
    }
    let asked = call.map_or(Ask::Nothing, |call| call.ask);
    // A refilled batch's last index copies its extra frame too; when it
    // could not, the refill is called off.
    let last = call.is_some_and(|call| call.index.is_some() && call.index == call.count);
    if answer == Answer::Generated && !(asked == Ask::Refill && last && !pacing::extra_copied()) {
        return;
    }
    // MetalFX makes this frame at its own time, or the extra frame was not
    // made: the batch is not retimed.
    if asked != Ask::Nothing {
        set_asked(Ask::Nothing);
        pacing::called_off();
    }
    if answer == Answer::Generated {
        return;
    }
    let Some(original) = ENCODE.get() else {
        return;
    };
    // MetalFX's own history skipped the frames Cuvee made.
    let behind = lock()
        .as_mut()
        .is_some_and(|state| std::mem::take(&mut state.behind));
    // SAFETY: the interpolator's property, read and written on the thread
    // encoding it, around the method's original implementation, of this type
    // (see `replace_encode`), given the caller's arguments.
    unsafe {
        let reset = interpolator.shouldResetHistory();
        if behind {
            interpolator.setShouldResetHistory(true);
        }
        transmute::<Imp, Encode>(*original)(interpolator, selector, command_buffer);
        if behind {
            interpolator.setShouldResetHistory(reset);
        }
    }
}

/// Has pacing watch D3DMetal's texture copies, from the class of a compute
/// encoder of `command_buffer`: made once, with nothing encoded, at the
/// first encode of a batch. D3DMetal has no encoder open on the buffer
/// when it has the interpolator encode into it.
fn watch_copies(command_buffer: &ProtocolObject<dyn MTL4CommandBuffer>) {
    static WATCHED: AtomicBool = AtomicBool::new(false);
    if WATCHED.swap(true, Ordering::Relaxed) {
        return;
    }
    if let Ok(encoder) = compute_encoder(command_buffer) {
        pacing::watch_copies(&encoder);
        encoder.endEncoding();
    }
}

/// Before frame generation is released or NGX shuts down: waits for the GPU
/// to be done with every generator, then lets them go.
pub(crate) fn drain() {
    if !on() {
        return;
    }
    if let Some(state) = lock().as_mut() {
        let mut backend = Metal {
            shared: &mut state.shared,
            encode: None,
        };
        state.layer.drain(&mut backend);
        state.mark_alive();
    }
}

/// At each of the game's frames, on its thread: retires a generator no 3x
/// or 4x call has come to for the layer's idle time, and frees retired ones
/// the GPU is past. With none alive it costs one relaxed load and takes no
/// lock; while an encode holds the lock it leaves this frame out, since the
/// generator is not idle then.
pub(crate) fn idle() {
    if !ALIVE.load(Ordering::Relaxed) {
        return;
    }
    let Ok(mut state) = STATE.try_lock() else {
        return;
    };
    if let Some(state) = state.as_mut() {
        let mut backend = Metal {
            shared: &mut state.shared,
            encode: None,
        };
        state.layer.idle(&mut backend);
        state.mark_alive();
    }
}

fn lock() -> std::sync::MutexGuard<'static, Option<State>> {
    // A panic aborts the process, so the lock is never poisoned; take it
    // anyway rather than stop.
    STATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What lives across encodes.
#[derive(Default)]
struct State {
    layer: Layer<Generator, Option<Inputs>>,
    shared: Shared,
    /// The pipelines, and the device they were made on.
    kernels: Option<(Object<dyn MTLDevice>, Kernels)>,
    /// Cuvee made frames since MetalFX last did.
    behind: bool,
}

// SAFETY: Metal's objects may be used from any thread (Metal's
// documentation), and the state is only touched under STATE's lock.
unsafe impl Send for State {}

/// What the backend keeps across encodes.
#[derive(Default)]
struct Shared {
    marker: Option<Marker>,
    trace: Trace,
    /// When the trace's clock started.
    started: Option<Instant>,
}

impl State {
    fn encode(
        &mut self,
        interpolator: &ProtocolObject<dyn MTL4FXFrameInterpolator>,
        command_buffer: &ProtocolObject<dyn MTL4CommandBuffer>,
        call: Call,
    ) -> Answer {
        let Some(textures) = Textures::of(interpolator) else {
            return Answer::Forward;
        };
        let frame = textures.frame(interpolator);
        // SAFETY: a property of the interpolator being encoded, read on the
        // thread encoding it.
        let fence = unsafe { interpolator.fence() };
        let kernels = self.kernels.as_ref().map(|(_, kernels)| kernels);
        let mut backend = Metal {
            shared: &mut self.shared,
            encode: Some(Encoding {
                command_buffer,
                frame,
                mvec_jittered: call.mvec_jittered,
                kernels,
                fence,
                encoder: None,
            }),
        };
        let answer = self.layer.evaluate(&mut backend, call);
        backend.finish();
        if answer == Answer::Generated {
            self.behind = true;
        }
        self.mark_alive();
        answer
    }

    /// Tells `idle` whether there is a generator to look after.
    fn mark_alive(&self) {
        let alive = self.layer.has_generator() || self.layer.retired() > 0;
        ALIVE.store(alive, Ordering::Relaxed);
    }
}

/// The interpolator's textures for this encode, kept while it is encoded.
struct Textures {
    colour: Object<dyn MTLTexture>,
    depth: Object<dyn MTLTexture>,
    motion: Object<dyn MTLTexture>,
    ui: Option<Object<dyn MTLTexture>>,
    output: Object<dyn MTLTexture>,
}

impl Textures {
    /// None when one the generator needs is missing.
    fn of(interpolator: &ProtocolObject<dyn MTL4FXFrameInterpolator>) -> Option<Self> {
        // SAFETY: properties of the interpolator being encoded, read on the
        // thread encoding it; each is a texture or nil.
        unsafe {
            Some(Self {
                colour: interpolator.colorTexture()?,
                depth: interpolator.depthTexture()?,
                motion: interpolator.motionTexture()?,
                ui: interpolator.uiTexture(),
                output: interpolator.outputTexture()?,
            })
        }
    }

    fn frame(&self, interpolator: &ProtocolObject<dyn MTL4FXFrameInterpolator>) -> Frame<'_> {
        // SAFETY: plain properties of the interpolator being encoded, read on
        // the thread encoding it.
        let (motion_scale, jitter, depth_inverted, ui_composited) = unsafe {
            (
                (
                    interpolator.motionVectorScaleX(),
                    interpolator.motionVectorScaleY(),
                ),
                (interpolator.jitterOffsetX(), interpolator.jitterOffsetY()),
                interpolator.isDepthReversed(),
                interpolator.isUITextureComposited(),
            )
        };
        Frame {
            colour: &self.colour,
            depth: &self.depth,
            motion: &self.motion,
            ui: self.ui.as_deref(),
            output: &self.output,
            motion_scale,
            jitter,
            depth_inverted,
            ui_composited,
        }
    }
}

/// The Metal work of one encode.
struct Encoding<'a> {
    command_buffer: &'a ProtocolObject<dyn MTL4CommandBuffer>,
    frame: Frame<'a>,
    /// The evaluation's `DLSSG.MvecJittered`, for the trace.
    mvec_jittered: Option<bool>,
    /// The pipelines made in advance, if any.
    kernels: Option<&'a Kernels>,
    fence: Option<Retained<ProtocolObject<dyn MTLFence>>>,
    /// Made at the first work, ended by [`Metal::finish`].
    encoder: Option<Object<dyn MTL4ComputeCommandEncoder>>,
}

impl Encoding<'_> {
    fn encoder(
        &mut self,
    ) -> Result<&ProtocolObject<dyn MTL4ComputeCommandEncoder>, layer::Failure> {
        if self.encoder.is_none() {
            let encoder = compute_encoder(self.command_buffer).map_err(failure)?;
            if let Some(fence) = &self.fence {
                encoder
                    .waitForFence_beforeEncoderStages(fence, MTLStages::Dispatch | MTLStages::Blit);
            }
            self.encoder = Some(encoder);
        }
        self.encoder.as_deref().ok_or(layer::Failure::Failed)
    }
}

/// The layer's backend: on an encode, or with none, draining.
struct Metal<'a> {
    shared: &'a mut Shared,
    encode: Option<Encoding<'a>>,
}

impl<'a> Metal<'a> {
    /// Ends the encoder, if work was encoded: before the original encode
    /// makes its own, or the command buffer goes on.
    fn finish(&mut self) {
        let Some(encoding) = &mut self.encode else {
            return;
        };
        if let Some(encoder) = encoding.encoder.take() {
            if let Some(fence) = &encoding.fence {
                encoder
                    .updateFence_afterEncoderStages(fence, MTLStages::Dispatch | MTLStages::Blit);
            }
            encoder.endEncoding();
        }
    }

    fn encoding(&mut self) -> Result<&mut Encoding<'a>, layer::Failure> {
        self.encode.as_mut().ok_or(layer::Failure::Failed)
    }
}

/// The layer's name for a generator's failure.
fn failure(failure: generator::Failure) -> layer::Failure {
    match failure {
        generator::Failure::Refused(Refusal::Unsupported(what)) => {
            layer::Failure::Unsupported(what)
        }
        generator::Failure::Refused(Refusal::Mismatch) => layer::Failure::Changed,
        generator::Failure::Metal(what) => {
            log::say(format_args!("frame generation: {what}"));
            layer::Failure::Failed
        }
    }
}

impl Backend for Metal<'_> {
    type Generator = Generator;
    type Key = Option<Inputs>;

    fn key(&mut self) -> Option<Inputs> {
        self.encode.as_ref().map(|encoding| encoding.frame.inputs())
    }

    fn create(&mut self) -> Result<Generator, layer::Failure> {
        let encoding = self.encoding()?;
        let device = encoding.command_buffer.device();
        let kernels = match encoding.kernels {
            Some(kernels) => kernels.clone(),
            None => Kernels::new(&device).map_err(failure)?,
        };
        Generator::new(&device, kernels, &encoding.frame).map_err(failure)
    }

    fn set_inputs(&mut self, generator: &mut Generator) -> Result<(), layer::Failure> {
        let encoding = self.encoding()?;
        if generator.fits(&encoding.frame) {
            Ok(())
        } else {
            Err(layer::Failure::Changed)
        }
    }

    fn reset(&mut self, generator: &mut Generator) {
        generator.reset();
    }

    fn generate(
        &mut self,
        generator: &mut Generator,
        phases: &[f32],
    ) -> Result<bool, layer::Failure> {
        let encoding = self.encoding()?;
        encoding
            .command_buffer
            .useResidencySet(generator.residency());
        let frame = encoding.frame;
        let encoder = encoding.encoder()?;
        generator.generate(encoder, &frame, phases).map_err(failure)
    }

    fn copy_out(&mut self, generator: &mut Generator, phase: usize) -> Result<(), layer::Failure> {
        let encoding = self.encoding()?;
        encoding
            .command_buffer
            .useResidencySet(generator.residency());
        let output = encoding.frame.output;
        let encoder = encoding.encoder()?;
        generator.copy_out(encoder, phase, output).map_err(failure)
    }

    fn copy_extra(
        &mut self,
        generator: &mut Generator,
        phase: usize,
    ) -> Result<(), layer::Failure> {
        let encoding = self.encoding()?;
        encoding
            .command_buffer
            .useResidencySet(generator.residency());
        let command_buffer = encoding.command_buffer;
        let output = encoding.frame.output;
        let encoder = encoding.encoder()?;
        pacing::copy_extra(|texture, residency| {
            command_buffer.useResidencySet(residency);
            let copied = generator.copy_out(encoder, phase, texture).map_err(failure);
            if copied.is_err() {
                // The extra frame is a slot of the layer's; the phases are
                // the interpolator output's format and size.
                log::count(
                    &EXTRA_REFUSED,
                    format_args!(
                        "frame generation: a refill's extra frame ({:?} {}x{}) does not take the interpolator output's format and size ({:?} {}x{})",
                        texture.pixelFormat(),
                        texture.width(),
                        texture.height(),
                        output.pixelFormat(),
                        output.width(),
                        output.height()
                    ),
                );
            }
            copied
        })
        .unwrap_or(Err(layer::Failure::Failed))
    }

    fn signal(&mut self, value: u64) -> bool {
        let Some(encoding) = &mut self.encode else {
            return false;
        };
        if self.shared.marker.is_none() {
            match Marker::new(&encoding.command_buffer.device()) {
                Ok(marker) => self.shared.marker = Some(marker),
                Err(failure) => {
                    log::say(format_args!("frame generation: {failure:?}"));
                    return false;
                }
            }
        }
        let Some(marker) = &self.shared.marker else {
            return false;
        };
        encoding.command_buffer.useResidencySet(marker.residency());
        let Ok(encoder) = encoding.encoder() else {
            return false;
        };
        marker.write(encoder, value);
        true
    }

    fn completed(&mut self) -> Option<u64> {
        self.shared.marker.as_ref().map(Marker::read)
    }

    fn wait(&mut self, value: u64, timeout: Duration) -> bool {
        self.shared
            .marker
            .as_ref()
            .is_some_and(|marker| marker.wait(value, timeout))
    }

    fn clock(&mut self) -> Duration {
        self.shared
            .started
            .get_or_insert_with(Instant::now)
            .elapsed()
    }

    fn note(&mut self, event: Event) {
        let started = *self.shared.started.get_or_insert_with(Instant::now);
        let mut lines = String::new();
        self.shared
            .trace
            .event(started.elapsed(), event, &mut lines);
        // Where a generator is made or refused, the inputs that decided it.
        if let (Event::Created | Event::Refused { .. }, Some(encoding)) = (event, &self.encode) {
            let frame = &encoding.frame;
            let inputs = frame.inputs();
            let size = |t: Texture| (t.width, t.height);
            let described = Described {
                colour: size(inputs.colour),
                depth: size(inputs.depth),
                motion: size(inputs.motion),
                motion_scale: frame.motion_scale,
                jitter: frame.jitter,
                mvec_jittered: encoding.mvec_jittered,
            };
            trace::inputs(started.elapsed(), &described, &mut lines);
        }
        for line in lines.lines() {
            log::say(format_args!("{line}"));
        }
    }
}

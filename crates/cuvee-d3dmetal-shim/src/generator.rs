//! Cuvee's frame generator on Metal 4: the kernels `cuvee_d3dmetal::mfg`
//! describes, encoded into a command buffer someone else owns.
//!
//! It never commits, waits or makes a queue. It reads the newest frame's
//! textures where they are (depth in a depth format through its own R32Float
//! copy, made by `read_depth`; depth and vectors below the colour's size
//! through its own copies at that size, made by the upsample), keeps copies
//! of them for the next frame, and
//! writes its phases into textures of its own, which [`Generator::copy_out`]
//! copies into the caller's output. When the output is larger than the
//! colour, the phases are made at the colour's size and the scale pass
//! brings them to the output's, the UI laid over them there. Metal 4 tracks no hazards, so every
//! encode starts with a barrier on the queue's earlier work and puts one
//! between its own steps.

use std::ffi::c_void;
use std::ptr::NonNull;

use cuvee_d3dmetal::mfg::{
    ARGS_WORDS, Dispatch, GROUP, Generate, Gpu, Inputs, KERNELS, MOST_PHASES, MOST_RUNS, Pass,
    Refusal, Schedule, Shape, Texture, UiStep, buffer, format, hud_lists, texture,
};
use dispatch2::DispatchData;
use objc2::Message;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTL4ArgumentTable, MTL4ArgumentTableDescriptor, MTL4CommandBuffer, MTL4CommandEncoder,
    MTL4ComputeCommandEncoder, MTL4VisibilityOptions, MTLBuffer, MTLComputePipelineState,
    MTLDataType, MTLDevice, MTLFunctionConstantValues, MTLLibrary, MTLOrigin, MTLPixelFormat,
    MTLReadWriteTextureTier, MTLResidencySet, MTLResidencySetDescriptor, MTLResourceOptions,
    MTLSize, MTLStages, MTLStorageMode, MTLTexture, MTLTextureDescriptor, MTLTextureType,
    MTLTextureUsage,
};

/// A Metal object, as objc2 hands it.
pub(crate) type Object<T> = Retained<ProtocolObject<T>>;

/// Runs of the kernels whose arguments may be in flight at once. Each run
/// writes its `Args` into the next slot of a ring, which the GPU reads when
/// it runs the work; a generate takes at most two runs and D3DMetal keeps
/// at most three frames in flight, so a slot is written again long after
/// the GPU has read it.
const ARGS_RING: usize = 8;
/// Bytes between two slots of the ring: Metal's buffer offset alignment for
/// constant data on every Apple GPU.
const ARGS_STRIDE: usize = 256;
/// `kFoundHud`'s function constant index in `interp.metal`.
const FOUND_HUD: usize = 0;

/// Why a call failed. Nothing usable was encoded; the caller hands the
/// frame to MetalFX.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Failure {
    /// The generator does not take these inputs ([`Refusal`]).
    Refused(Refusal),
    /// A Metal object could not be made; says which.
    Metal(String),
}

impl From<Refusal> for Failure {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

fn made<T: ?Sized>(object: Option<Retained<T>>, what: &str) -> Result<Retained<T>, Failure> {
    object.ok_or_else(|| Failure::Metal(format!("no {what}")))
}

/// A private 2D texture of `device`'s, of a size and format the shape
/// checked.
fn sized(
    device: &ProtocolObject<dyn MTLDevice>,
    (width, height): (u32, u32),
    format: u64,
    usage: MTLTextureUsage,
    what: &str,
) -> Result<Object<dyn MTLTexture>, Failure> {
    // SAFETY: a plain 2D descriptor of a size and format the shape checked;
    // the width and height are at least 1.
    let descriptor = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            MTLPixelFormat(format as usize),
            width as usize,
            height as usize,
            false,
        )
    };
    descriptor.setUsage(usage);
    descriptor.setStorageMode(MTLStorageMode::Private);
    made(device.newTextureWithDescriptor(&descriptor), what)
}

/// One real frame's textures, as the caller has them.
#[derive(Clone, Copy)]
pub(crate) struct Frame<'a> {
    pub(crate) colour: &'a ProtocolObject<dyn MTLTexture>,
    pub(crate) depth: &'a ProtocolObject<dyn MTLTexture>,
    pub(crate) motion: &'a ProtocolObject<dyn MTLTexture>,
    pub(crate) ui: Option<&'a ProtocolObject<dyn MTLTexture>>,
    /// Where phases are copied to; only described here, written by
    /// [`Generator::copy_out`].
    pub(crate) output: &'a ProtocolObject<dyn MTLTexture>,
    /// Multiplies the vectors into pixels of the depth's and vectors' size.
    pub(crate) motion_scale: (f32, f32),
    /// MetalFX's `jitterOffset`: the negative of where the depth's and
    /// vectors' samples were taken within their pixels, in those pixels
    /// ([`Shape::args`]).
    pub(crate) jitter: (f32, f32),
    /// Depth stored larger nearer.
    pub(crate) depth_inverted: bool,
    /// `ui` is the UI composited over `colour`, not a layer of its own.
    pub(crate) ui_composited: bool,
}

/// What the generator needs to know of a texture.
pub(crate) fn describe(texture: &ProtocolObject<dyn MTLTexture>) -> Texture {
    Texture {
        plain: texture.textureType() == MTLTextureType::Type2D && texture.sampleCount() == 1,
        width: texture.width() as u64,
        height: texture.height() as u64,
        format: texture.pixelFormat().0 as u64,
    }
}

impl Frame<'_> {
    /// What the generator needs to know of the frame's textures.
    pub(crate) fn inputs(&self) -> Inputs {
        Inputs {
            colour: describe(self.colour),
            depth: describe(self.depth),
            motion: describe(self.motion),
            ui: self.ui.map(describe),
            output: describe(self.output),
        }
    }
}

/// The kernels' pipelines, one per [`Pass`], made from the embedded
/// metallib, and those a frame without a UI layer runs made again with
/// `kFoundHud` set. Made once per device, when a feature is made, so that no
/// frame waits for them.
#[derive(Clone)]
pub(crate) struct Kernels {
    pipelines: Vec<Object<dyn MTLComputePipelineState>>,
    /// `Pass::FINDING_HUD`'s, in its order.
    finding_hud: Vec<Object<dyn MTLComputePipelineState>>,
}

impl Kernels {
    pub(crate) fn new(device: &ProtocolObject<dyn MTLDevice>) -> Result<Self, Failure> {
        let data = DispatchData::from_static_bytes(KERNELS);
        let library = device
            .newLibraryWithData_error(&data)
            .map_err(|e| Failure::Metal(format!("the kernels' library: {e}")))?;
        // Every function that reads a function constant is made with its
        // value given, even where it is off.
        let found_hud = |mut on: bool| {
            let values = MTLFunctionConstantValues::new();
            // SAFETY: `on` is a bool, as the type says, and lives through
            // the call, which copies it; index FOUND_HUD is kFoundHudSet's.
            unsafe {
                values.setConstantValue_type_atIndex(
                    NonNull::from(&mut on).cast(),
                    MTLDataType::Bool,
                    FOUND_HUD,
                );
            }
            values
        };
        let make = |pass: &Pass, values: &MTLFunctionConstantValues| {
            let name = NSString::from_str(pass.name());
            let function = library
                .newFunctionWithName_constantValues_error(&name, values)
                .map_err(|e| Failure::Metal(format!("the {} function: {e}", pass.name())))?;
            device
                .newComputePipelineStateWithFunction_error(&function)
                .map_err(|e| Failure::Metal(format!("the {} pipeline: {e}", pass.name())))
        };
        let (off, on) = (found_hud(false), found_hud(true));
        let pipelines = Pass::ALL
            .iter()
            .map(|pass| make(pass, &off))
            .collect::<Result<_, _>>()?;
        let finding_hud = Pass::FINDING_HUD
            .iter()
            .map(|pass| make(pass, &on))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            pipelines,
            finding_hud,
        })
    }

    /// `pass`'s pipeline, with `kFoundHud` set when `finds_hud`.
    fn pipeline(
        &self,
        pass: Pass,
        finds_hud: bool,
    ) -> &ProtocolObject<dyn MTLComputePipelineState> {
        let found = finds_hud
            .then(|| Pass::FINDING_HUD.iter().position(|p| *p == pass))
            .flatten();
        match found {
            Some(i) => &self.finding_hud[i],
            None => &self.pipelines[Pass::ALL.iter().position(|p| *p == pass).unwrap_or(0)],
        }
    }
}

/// A generator for one shape of inputs, with everything it owns.
pub(crate) struct Generator {
    kernels: Kernels,
    shape: Shape,
    schedule: Schedule,
    /// One argument table per run of the kernels, so a later run's bindings
    /// never change what an earlier dispatch reads.
    tables: [Object<dyn MTL4ArgumentTable>; MOST_RUNS],
    residency: Object<dyn MTLResidencySet>,
    /// The planes, in `buffer::BEST`, `INDEX`, `OUT_DEPTH`, `NEAR` order.
    planes: [Object<dyn MTLBuffer>; 4],
    args: Object<dyn MTLBuffer>,
    /// The HUD finder's tile lists (`hud_lists`).
    hud_lists: Object<dyn MTLBuffer>,
    /// The ring slot the next generate writes.
    args_slot: usize,
    /// Copies of the previous real frame's colour, depth and motion; the
    /// depth as R32Float, as the kernels read it.
    previous: [Object<dyn MTLTexture>; 3],
    /// When the game's depth is a depth format or smaller than the colour:
    /// this frame's depth as R32Float at the colour's size, which
    /// `read_depth` or the upsample writes. It trades places with the
    /// previous depth after each frame instead of being copied.
    depth: Option<Object<dyn MTLTexture>>,
    /// When the vectors are smaller than the colour: this frame's at the
    /// colour's size, which the upsample writes. It trades places with the
    /// previous vectors as the depth does.
    motion: Option<Object<dyn MTLTexture>>,
    /// The phases the last generate made, at the output's size.
    phases: [Object<dyn MTLTexture>; MOST_PHASES],
    /// When the output is larger than the colour: the phases at the
    /// colour's size, before the scale pass.
    scenes: Option<[Object<dyn MTLTexture>; MOST_PHASES]>,
    /// The HUD finder's count, the HUD it found in this frame, the one it
    /// found in the kept frame, the two's tiles, its seeds' tiles, and
    /// whether each of the two frames has any; each pair trades places after
    /// each frame it runs on.
    hud: [Object<dyn MTLTexture>; 8],
    /// A composited UI as the last frame that laid one kept it, the k fit
    /// to it and its tiles (`texture::UI_KEPT` on), each written in place:
    /// made on the first frame with a UI, so that a game without one keeps
    /// none.
    ui: Option<[Object<dyn MTLTexture>; 3]>,
    /// Whether the last generate laid a composited UI, so that the kept UI
    /// is that UI and not a layer's.
    kept_composited: bool,
    /// The output of the call that generated, when the scale pass wrote the
    /// first phase straight into it (`Shape::writes_first_output`): that
    /// phase is copied out from there, not from `phases`.
    written: Option<Object<dyn MTLTexture>>,
}

impl Generator {
    /// A generator for frames like `first`.
    pub(crate) fn new(
        device: &ProtocolObject<dyn MTLDevice>,
        kernels: Kernels,
        first: &Frame<'_>,
    ) -> Result<Self, Failure> {
        let gpu = Gpu {
            filters_float32: device.supports32BitFloatFiltering(),
            reads_writes_r8: device.readWriteTextureSupport() == MTLReadWriteTextureTier::Tier2,
        };
        let shape = Shape::new(&first.inputs(), gpu)?;
        let sized = |size: (u32, u32), format: u64, usage: MTLTextureUsage, what: &str| {
            sized(device, size, format, usage, what)
        };
        let colour_size = (shape.width, shape.height);
        let texture = |format: u64, usage: MTLTextureUsage, what: &str| {
            sized(colour_size, format, usage, what)
        };
        let read = MTLTextureUsage::ShaderRead;
        let write = MTLTextureUsage::ShaderRead | MTLTextureUsage::ShaderWrite;
        // Written into, the depth and vectors trade places with the kept
        // ones, so both textures of each are written.
        let own_depth = shape.reads_depth() || shape.resamples();
        let own_motion = shape.resamples();
        let usage = |own: bool| if own { write } else { read };
        let previous = [
            texture(shape.colour, read, "previous colour")?,
            texture(format::R32_FLOAT, usage(own_depth), "previous depth")?,
            texture(shape.motion, usage(own_motion), "previous motion")?,
        ];
        let depth = own_depth
            .then(|| texture(format::R32_FLOAT, write, "depth"))
            .transpose()?;
        let motion = own_motion
            .then(|| texture(shape.motion, write, "motion"))
            .transpose()?;
        let output_size = (shape.output_width, shape.output_height);
        let phases = [
            sized(output_size, shape.output, write, "phase")?,
            sized(output_size, shape.output, write, "phase")?,
            sized(output_size, shape.output, write, "phase")?,
            sized(output_size, shape.output, write, "phase")?,
        ];
        let scenes = shape
            .scales()
            .then(|| {
                Ok::<_, Failure>([
                    texture(shape.output, write, "scene phase")?,
                    texture(shape.output, write, "scene phase")?,
                    texture(shape.output, write, "scene phase")?,
                    texture(shape.output, write, "scene phase")?,
                ])
            })
            .transpose()?;
        let hud = [
            texture(format::R8_UINT, write, "HUD count")?,
            texture(format::R8_UNORM, write, "HUD")?,
            texture(format::R8_UNORM, write, "previous HUD")?,
            sized(shape.hud_tiles(), format::R8_UNORM, write, "HUD tiles")?,
            sized(
                shape.hud_tiles(),
                format::R8_UNORM,
                write,
                "previous HUD tiles",
            )?,
            sized(shape.hud_tiles(), format::R8_UINT, write, "HUD count tiles")?,
            sized((1, 1), format::R8_UNORM, write, "any HUD")?,
            sized((1, 1), format::R8_UNORM, write, "previous any HUD")?,
        ];
        let buffer = |length: usize, what: &str| {
            made(
                device.newBufferWithLength_options(length, MTLResourceOptions::StorageModePrivate),
                what,
            )
        };
        let [best, index, out_depth, near] = shape.plane_sizes();
        let planes = [
            buffer(best as usize, "depth planes")?,
            buffer(index as usize, "index planes")?,
            buffer(out_depth as usize, "resolved depth")?,
            buffer(near as usize, "miss test rows")?,
        ];
        let args = made(
            device.newBufferWithLength_options(
                ARGS_RING * ARGS_STRIDE,
                MTLResourceOptions::StorageModeShared,
            ),
            "arguments",
        )?;
        let hud_lists = made(
            device.newBufferWithLength_options(
                shape.hud_lists_size() as usize,
                MTLResourceOptions::StorageModeShared,
            ),
            "HUD tile lists",
        )?;
        // Both lists start empty, and each dispatches its length in groups
        // across, one down and one deep; the kernels change only the length.
        let lists: NonNull<c_void> = hud_lists.contents();
        for at in [hud_lists::LOOK_ARGS, hud_lists::MASK_ARGS] {
            // SAFETY: the buffer is shared and at least hud_lists::LISTS
            // bytes long, so the three words at each list's arguments lie in
            // it, aligned to their size; no command has used it yet.
            unsafe {
                let words = lists.as_ptr().cast::<u8>().add(at as usize).cast::<u32>();
                std::ptr::copy_nonoverlapping([0u32, 1, 1].as_ptr(), words, 3);
            }
        }

        let descriptor = MTL4ArgumentTableDescriptor::new();
        descriptor.setMaxBufferBindCount(buffer::COUNT);
        descriptor.setMaxTextureBindCount(texture::COUNT);
        let table = || {
            device
                .newArgumentTableWithDescriptor_error(&descriptor)
                .map_err(|e| Failure::Metal(format!("the argument table: {e}")))
        };
        let tables = [table()?, table()?];
        let residency = device
            .newResidencySetWithDescriptor_error(&MTLResidencySetDescriptor::new())
            .map_err(|e| Failure::Metal(format!("the residency set: {e}")))?;
        let scene_textures = scenes.iter().flatten();
        for texture in previous
            .iter()
            .chain(&phases)
            .chain(scene_textures)
            .chain(&hud)
            .chain(&depth)
            .chain(&motion)
        {
            residency.addAllocation(ProtocolObject::from_ref(&**texture));
        }
        for buffer in planes.iter().chain([&args, &hud_lists]) {
            residency.addAllocation(ProtocolObject::from_ref(&**buffer));
        }
        residency.commit();
        residency.requestResidency();

        Ok(Self {
            kernels,
            shape,
            schedule: Schedule::default(),
            tables,
            residency,
            planes,
            args,
            hud_lists,
            args_slot: 0,
            previous,
            depth,
            motion,
            phases,
            scenes,
            hud,
            ui: None,
            kept_composited: false,
            written: None,
        })
    }

    /// The textures a composited UI is kept in (`ui`), made resident: R32Uint
    /// and R16Uint at the output's size, 6 bytes a pixel, and a texel per
    /// tile.
    fn kept_ui(
        &self,
        device: &ProtocolObject<dyn MTLDevice>,
    ) -> Result<[Object<dyn MTLTexture>; 3], Failure> {
        let write = MTLTextureUsage::ShaderRead | MTLTextureUsage::ShaderWrite;
        let output = (self.shape.output_width, self.shape.output_height);
        let ui = [
            sized(device, output, format::R32_UINT, write, "kept UI")?,
            sized(device, output, format::R16_UINT, write, "kept UI's k")?,
            sized(
                device,
                self.shape.ui_tiles(),
                format::R32_UINT,
                write,
                "kept UI tiles",
            )?,
        ];
        for texture in &ui {
            self.residency
                .addAllocation(ProtocolObject::from_ref(&**texture));
        }
        self.residency.commit();
        Ok(ui)
    }

    /// Whether `frame` fits this generator; a frame that does not needs a
    /// new one.
    pub(crate) fn fits(&self, frame: &Frame<'_>) -> bool {
        self.shape.check(&frame.inputs()).is_ok()
    }

    /// Encodes every phase at `t` between the kept frame and `frame` into
    /// `encoder`, then keeps `frame`. Returns whether phases were made:
    /// false for the first frame, which is only kept. The command buffer
    /// must use [`Generator::residency`].
    pub(crate) fn generate(
        &mut self,
        encoder: &ProtocolObject<dyn MTL4ComputeCommandEncoder>,
        frame: &Frame<'_>,
        t: &[f32],
    ) -> Result<bool, Failure> {
        self.shape.check(&frame.inputs())?;
        let plan = self
            .schedule
            .generate(t.len(), frame.ui.is_some(), self.shape.scales())?;
        // A kept UI tells the composited one only when it was composited too.
        let composited = frame.ui.is_some() && frame.ui_composited;
        let ui_step = if plan.ui_step == UiStep::Follows && composited && self.kept_composited {
            UiStep::Follows
        } else {
            UiStep::Afresh
        };
        let plan = Generate { ui_step, ..plan };
        if frame.ui.is_some() && self.ui.is_none() {
            let command_buffer = made(encoder.commandBuffer(), "command buffer")?;
            self.ui = Some(self.kept_ui(&command_buffer.device())?);
        }
        // Earlier work on the queue drew this frame and read the kept one.
        encoder.barrierAfterQueueStages_beforeStages_visibilityOptions(
            MTLStages::All,
            MTLStages::Dispatch | MTLStages::Blit,
            MTL4VisibilityOptions::Device,
        );
        // The generator's own depth and vectors are written on every frame,
        // the first included, so that the kept ones are what the kernels read.
        let first = if self.shape.resamples() {
            Some(if self.shape.reads_depth() {
                Pass::UpsampleDepth
            } else {
                Pass::Upsample
            })
        } else {
            self.depth.is_some().then_some(Pass::ReadDepth)
        };
        let writable = frame.output.usage().contains(MTLTextureUsage::ShaderWrite);
        self.written = (plan.passes.is_some() && self.shape.writes_first_output(writable))
            .then(|| frame.output.retain());
        let size = |(w, h): (u32, u32)| MTLSize {
            width: w as usize,
            height: h as usize,
            depth: 1,
        };
        let group = size((GROUP, GROUP));
        // Up to MAX_PHASES phases a run; a refill's fourth phase runs the
        // phase passes again in the first run's planes, into its own phase
        // texture, so a 4x batch's planes do for it.
        for (run, (from, count)) in Generate::runs(t.len()).enumerate() {
            let (lead, passes) = if run == 0 {
                (first, plan.passes)
            } else {
                (None, plan.again)
            };
            if lead.is_none() && passes.is_none() {
                continue;
            }
            let Some(phases) = t.get(from..from + count) else {
                break;
            };
            // A later run lays the UI this frame kept in the first, writing
            // nothing of it: fit again, it would fit the frame to itself.
            let plan = if run > 0 && plan.ui_step != UiStep::Afresh {
                Generate {
                    ui_step: UiStep::Again,
                    ..plan
                }
            } else {
                plan
            };
            self.bind(run, frame, phases, from, &plan);
            encoder.setArgumentTable(self.tables.get(run).map(|t| &**t));
            for pass in lead.iter().chain(passes.into_iter().flatten()) {
                encoder.setComputePipelineState(self.kernels.pipeline(*pass, plan.finds_hud));
                match pass.dispatch() {
                    Dispatch::Pixels => {
                        encoder.dispatchThreads_threadsPerThreadgroup(
                            size(self.shape.threads()),
                            group,
                        );
                    }
                    Dispatch::Output => encoder.dispatchThreads_threadsPerThreadgroup(
                        size(self.shape.output_threads()),
                        group,
                    ),
                    Dispatch::Tiles => {
                        encoder.dispatchThreads_threadsPerThreadgroup(
                            size(self.shape.hud_tiles()),
                            group,
                        );
                    }
                    // SAFETY: the address is the dispatch arguments' in the
                    // lists buffer, which lives in `self`, is resident, and
                    // holds three words there: a length the pass before
                    // wrote, at most the tiles, and the 1s set when it was
                    // made.
                    Dispatch::Listed(at) => unsafe {
                        encoder.dispatchThreadgroupsWithIndirectBuffer_threadsPerThreadgroup(
                            self.hud_lists.gpuAddress() + at,
                            group,
                        );
                    },
                }
                // Each pass reads what the one before wrote; the copies below
                // overwrite what the passes read.
                encoder.barrierAfterEncoderStages_beforeEncoderStages_visibilityOptions(
                    MTLStages::Dispatch,
                    MTLStages::Dispatch | MTLStages::Blit,
                    MTL4VisibilityOptions::Device,
                );
            }
        }
        // This frame's own depth and vectors become the kept ones; the next
        // frame's first pass writes over the old kept ones.
        if let Some(depth) = &mut self.depth {
            std::mem::swap(depth, &mut self.previous[1]);
        }
        if let Some(motion) = &mut self.motion {
            std::mem::swap(motion, &mut self.previous[2]);
        }
        // The HUD found in this frame is the kept frame's for the next.
        // The UI kept in this frame is the last frame's for the next.
        self.kept_composited = composited && plan.passes.is_some();
        if plan.finds_hud {
            let [
                _,
                hud,
                previous,
                tiles,
                previous_tiles,
                _,
                any,
                previous_any,
            ] = &mut self.hud;
            std::mem::swap(hud, previous);
            std::mem::swap(tiles, previous_tiles);
            std::mem::swap(any, previous_any);
        }
        let depth_copy = self
            .depth
            .is_none()
            .then_some((frame.depth, &self.previous[1]));
        let motion_copy = self
            .motion
            .is_none()
            .then_some((frame.motion, &self.previous[2]));
        let copied = [(frame.colour, &self.previous[0])];
        let origin = MTLOrigin { x: 0, y: 0, z: 0 };
        let region = size((self.shape.width, self.shape.height));
        for (from, to) in copied.into_iter().chain(depth_copy).chain(motion_copy) {
            // SAFETY: both are 2D textures of the same format, as `check`
            // found, `to` of the colour's size and `from` at least that
            // large (depth and vectors are copied only when they are not
            // upsampled, so their shared size is the colour's, and either
            // may be a rounding larger), so the region from the origin lies
            // in both; their first mip and slice exist. `to` lives in `self`,
            // `from` is the caller's until the command buffer has run.
            unsafe {
                encoder.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                    from, 0, 0, origin, region, to, 0, 0, origin,
                );
            }
        }
        Ok(plan.passes.is_some())
    }

    /// Encodes a copy of phase `phase` (from 0) of the last generate into
    /// `output`, which must be the frame's output as described there.
    pub(crate) fn copy_out(
        &self,
        encoder: &ProtocolObject<dyn MTL4ComputeCommandEncoder>,
        phase: usize,
        output: &ProtocolObject<dyn MTLTexture>,
    ) -> Result<(), Failure> {
        self.schedule.check_phase(phase)?;
        let described = describe(output);
        if !(described.plain
            && described.format == self.shape.output
            && described.width == u64::from(self.shape.output_width)
            && described.height == u64::from(self.shape.output_height))
        {
            return Err(Refusal::Mismatch.into());
        }
        // The first phase is where the scale pass wrote it, when it wrote it
        // into an output: nothing to copy when that is this one.
        let from = match &self.written {
            Some(written) if phase == 0 => {
                if std::ptr::eq(&**written, output) {
                    return Ok(());
                }
                &**written
            }
            _ => &*self.phases[phase],
        };
        // The generate's passes may run in an earlier encoder; the output may
        // still be read by earlier work.
        encoder.barrierAfterQueueStages_beforeStages_visibilityOptions(
            MTLStages::All,
            MTLStages::Blit,
            MTL4VisibilityOptions::Device,
        );
        // SAFETY: both are 2D textures of the output's size and format, as
        // checked above (the first phase's earlier output when it was written
        // there, checked by its generate), with a first mip and slice; the
        // phase lives in `self`, the output is the caller's until it has run.
        unsafe {
            encoder.copyFromTexture_sourceSlice_sourceLevel_toTexture_destinationSlice_destinationLevel_sliceCount_levelCount(
                from, 0, 0, output, 0, 0, 1, 1,
            );
        }
        Ok(())
    }

    /// Forgets the kept frame: the next generate only keeps its frame.
    pub(crate) fn reset(&mut self) {
        self.schedule.reset();
    }

    /// The generator's own textures and buffers, which every command buffer
    /// it encodes into must use.
    pub(crate) fn residency(&self) -> &ProtocolObject<dyn MTLResidencySet> {
        &self.residency
    }

    /// Bytes of GPU memory the generator's own textures and buffers take.
    #[cfg(test)]
    #[allow(
        dead_code,
        reason = "for tests/metal.rs, which builds the generator on its own; the library's tests do not call it"
    )]
    pub(crate) fn allocated(&self) -> usize {
        use objc2_metal::MTLResource as _;
        let textures = self
            .previous
            .iter()
            .chain(&self.depth)
            .chain(&self.motion)
            .chain(&self.phases)
            .chain(self.scenes.iter().flatten())
            .chain(&self.hud)
            .chain(self.ui.iter().flatten());
        let buffers = self.planes.iter().chain([&self.args, &self.hud_lists]);
        textures.map(|t| t.allocatedSize()).sum::<usize>()
            + buffers.map(|b| b.allocatedSize()).sum::<usize>()
    }

    /// The HUD finder's lists once the last generate has run: `HudEvidence`'s
    /// length, and `HudMask`'s tiles.
    #[cfg(test)]
    #[allow(
        dead_code,
        reason = "for tests/metal.rs, which builds the generator on its own; the library's tests do not call it"
    )]
    pub(crate) fn hud_lists(&self) -> (u32, Vec<u32>) {
        let words = (self.shape.hud_lists_size() / hud_lists::WORD) as usize;
        let lists: NonNull<c_void> = self.hud_lists.contents();
        // SAFETY: the buffer is shared and `words` words long, and the caller
        // waited for the last command that wrote it.
        let words = unsafe { std::slice::from_raw_parts(lists.as_ptr().cast::<u32>(), words) };
        let (across, down) = self.shape.hud_tiles();
        let tiles = (across * down) as usize;
        let at = |bytes: u64| (bytes / hud_lists::WORD) as usize;
        let mask = at(hud_lists::LISTS) + tiles;
        let length = words[at(hud_lists::MASK_ARGS)] as usize;
        (
            words[at(hud_lists::LOOK_ARGS)],
            words[mask..mask + length.min(tiles)].to_vec(),
        )
    }

    /// Writes run `run`'s arguments into the next ring slot and binds
    /// everything the kernels read and write into its table: phases `t`,
    /// made into the phase textures from `from` on.
    fn bind(&mut self, run: usize, frame: &Frame<'_>, t: &[f32], from: usize, plan: &Generate) {
        let Some(table) = self.tables.get(run) else {
            return;
        };
        let args = self.shape.args(
            t,
            frame.motion_scale,
            frame.jitter,
            frame.depth_inverted,
            frame.ui_composited,
            plan,
        );
        let offset = self.args_slot * ARGS_STRIDE;
        self.args_slot = (self.args_slot + 1) % ARGS_RING;
        let contents: NonNull<c_void> = self.args.contents();
        // SAFETY: the buffer is shared and ARGS_RING * ARGS_STRIDE bytes
        // long; the slot starts at `offset` and holds ARGS_WORDS words, fewer
        // than ARGS_STRIDE bytes. The GPU reads this slot only for this
        // generate, which has not been committed yet.
        unsafe {
            let slot = contents.as_ptr().cast::<u8>().add(offset).cast::<u32>();
            std::ptr::copy_nonoverlapping(args.as_ptr(), slot, ARGS_WORDS);
        }
        // The passes before the scale write the phases at the colour's size:
        // the output's own when it is that size.
        let made = self.scenes.as_ref().unwrap_or(&self.phases);
        // The phase texture slot `i` of this run writes.
        let phase = |i: usize| (from + i).min(MOST_PHASES - 1);
        let textures = [
            (texture::PREVIOUS_COLOUR, &*self.previous[0]),
            (texture::COLOUR, frame.colour),
            (texture::PREVIOUS_DEPTH, &*self.previous[1]),
            (texture::DEPTH, self.depth.as_deref().unwrap_or(frame.depth)),
            (texture::GAME_DEPTH, frame.depth),
            (texture::PREVIOUS_MOTION, &*self.previous[2]),
            (
                texture::MOTION,
                self.motion.as_deref().unwrap_or(frame.motion),
            ),
            (texture::GAME_MOTION, frame.motion),
            (texture::UI, frame.ui.unwrap_or(&*self.phases[0])),
            // A run of fewer phases leaves its later slots unwritten; they
            // only hold a valid texture.
            (texture::FIRST_PHASE, &*made[phase(0)]),
            (texture::FIRST_PHASE + 1, &*made[phase(1)]),
            (texture::FIRST_PHASE + 2, &*made[phase(2)]),
            (texture::HUD_COUNT, &*self.hud[0]),
            (texture::HUD, &*self.hud[1]),
            (texture::PREVIOUS_HUD, &*self.hud[2]),
            (texture::HUD_TILES, &*self.hud[3]),
            (texture::PREVIOUS_HUD_TILES, &*self.hud[4]),
            (texture::HUD_COUNT_TILES, &*self.hud[5]),
            (texture::HUD_ANY, &*self.hud[6]),
            (texture::PREVIOUS_HUD_ANY, &*self.hud[7]),
            // The caller's output takes the first phase only.
            (
                texture::FIRST_OUTPUT,
                match &self.written {
                    Some(written) if from == 0 => written,
                    _ => &self.phases[phase(0)],
                },
            ),
            (texture::FIRST_OUTPUT + 1, &*self.phases[phase(1)]),
            (texture::FIRST_OUTPUT + 2, &*self.phases[phase(2)]),
        ];
        let buffers = [
            (buffer::ARGS, self.args.gpuAddress() + offset as u64),
            (buffer::BEST, self.planes[0].gpuAddress()),
            (buffer::INDEX, self.planes[1].gpuAddress()),
            (buffer::OUT_DEPTH, self.planes[2].gpuAddress()),
            (buffer::HUD_LISTS, self.hud_lists.gpuAddress()),
            (buffer::NEAR, self.planes[3].gpuAddress()),
        ];
        let kept_ui = self.ui.iter().flat_map(|ui| {
            [texture::UI_KEPT, texture::UI_ESTIMATES, texture::UI_TILES]
                .into_iter()
                .zip(ui.iter().map(|t| &**t))
        });
        // SAFETY: every index is below the table's texture::COUNT and
        // buffer::COUNT bindings; the textures and buffers live in `self` or
        // are the caller's until the command buffer has run. With no UI layer
        // no composite runs (the fill lays the HUD found), so the UI slot
        // only holds a valid texture, and the kept UI's slots, bound from the
        // first frame with one, are not read; the game's depth and vectors slots are read only by
        // `read_depth` and the upsample, which run only for a depth format
        // or a render size below the colour's; the output phases' slots are
        // written only by the scale passes, which run only when the output
        // is larger than the colour; the first is the caller's output only
        // when it can be written by a kernel.
        unsafe {
            for (index, texture) in textures.into_iter().chain(kept_ui) {
                table.setTexture_atIndex(texture.gpuResourceID(), index);
            }
            for (index, address) in buffers {
                table.setAddress_atIndex(address, index);
            }
        }
    }
}

/// A compute encoder on `command_buffer` for the generator to encode into.
pub(crate) fn compute_encoder(
    command_buffer: &ProtocolObject<dyn MTL4CommandBuffer>,
) -> Result<Object<dyn MTL4ComputeCommandEncoder>, Failure> {
    made(command_buffer.computeCommandEncoder(), "compute encoder")
}

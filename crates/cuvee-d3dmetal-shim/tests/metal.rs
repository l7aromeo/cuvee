//! Cuvee's frame generator on plain Metal 4, checked against the CPU model
//! of its kernels on the synthetic scenes.
//!
//! It needs a GPU with Metal 4; without one the test says so and passes
//! without running.
//!
//! A GPU may round a division or a conversion to 8 bits differently from
//! the CPU, so a byte may differ from the model's by one; any more is a
//! defect in the kernels or the model, and the test names the pixel, the
//! phase and the pass that decided it.

#![cfg(target_os = "macos")]

// The library cannot be linked without D3DMetal, so the test compiles the
// generator's module on its own. It drives every part the library uses
// except `fits` and `reset`, which the library's own calls carry out.
#[path = "../src/generator.rs"]
#[allow(dead_code)]
mod generator;

use std::fmt::Write as _;
use std::ptr::NonNull;

use cuvee_d3dmetal::mfg::model::MISS_TOLERANCE;
use cuvee_d3dmetal::mfg::model::{self, Args, Frame as SceneFrame, Phase, Ui};
use cuvee_d3dmetal::mfg::scenes::{FRAMES, SIZES, Scene};
use cuvee_d3dmetal::mfg::{DEPTH_TOLERANCE, format};
use generator::{Frame, Generator, Kernels, Object};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTL4CommandAllocator, MTL4CommandBuffer, MTL4CommandEncoder, MTL4CommandQueue,
    MTL4ComputeCommandEncoder, MTLBlitOption, MTLBuffer, MTLCreateSystemDefaultDevice, MTLDevice,
    MTLGPUFamily, MTLOrigin, MTLPixelFormat, MTLRegion, MTLResidencySet, MTLResidencySetDescriptor,
    MTLResourceOptions, MTLSharedEvent, MTLSize, MTLStorageMode, MTLTexture, MTLTextureDescriptor,
    MTLTextureUsage,
};

// The layer's 3x and 4x phases. No landing in the scenes falls near a half
// pixel at these, so a GPU that fuses multiply and add lands every sample
// where the CPU does.
use cuvee_d3dmetal::mfg::layer::{FOUR_X, THREE_X};
/// 2x's phase.
const TWO_X: [f32; 1] = [0.5];
/// Bytes per texel of RGBA8, R32F and RG16F.
const FOUR: usize = 4;
/// Bytes per texel of RG32F.
const EIGHT: usize = 8;
/// Bytes per texel of Depth16Unorm.
const TWO: usize = 2;
/// Depth16Unorm's largest value, which stands for depth 1.
const DEPTH16_ONE: f32 = 65535.0;
/// How far a GPU byte may be from the model's.
const TOLERANCE: u8 = 1;
/// Pixels past the tolerance named per phase; the rest are counted.
const NAMED: usize = 8;
/// How long a frame's work may take before the test gives up on the GPU.
const WAIT_MS: u64 = 10_000;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// What a case draws: one of the shared scenes, or [`rules`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Picture {
    Scene(Scene),
    Rules,
}

impl Picture {
    fn name(self) -> &'static str {
        match self {
            Self::Scene(scene) => scene.name(),
            Self::Rules => "rules",
        }
    }

    fn frame(self, width: u32, height: u32, k: u32) -> SceneFrame {
        match self {
            Self::Scene(scene) => scene.frame(width, height, k),
            Self::Rules => rules(width, height, k),
        }
    }

    fn ui(self, width: u32, height: u32) -> Option<Vec<[u8; 4]>> {
        match self {
            Self::Scene(scene) => scene.ui(width, height),
            Self::Rules => Some(rules_ui(width, height)),
        }
    }
}

/// Side of the rules picture's hole: its centre is RULES_HOLE / 2 + 1
/// pixels from the nearest pixel that lands, as far as the fill reaches.
const RULES_HOLE: u32 = 7;
/// Where the hole's top left corner is, in x and y.
const RULES_HOLE_AT: u32 = 20;
/// A vector that carries a pixel off the screen in every phase.
const AWAY: f32 = 10_000.0;
/// Alpha of the rules picture's faint UI patch: well below a half.
const FAINT: u8 = 51;
/// Row of a composited UI's nudged pixels, where its layer is clear: every
/// other one is one step off the colour, a rounding and no UI, and the rest
/// two steps off, the least that is UI.
const NUDGED_ROW: u32 = 200;
/// The nudged pixels' columns.
const NUDGED: std::ops::Range<u32> = 300..340;

/// A picture for the rules the scenes leave alone: a flat surface whose
/// depth jitters within the same-surface tolerance and whose colour changes
/// every frame, so its phases blend; a square whose pixels leave the screen
/// in both frames, so the fill reaches its full radius at the centre; and
/// (in [`rules_ui`]) a faint UI patch.
fn rules(width: u32, height: u32, k: u32) -> SceneFrame {
    /// Relative depth jitter: under DEPTH_TOLERANCE, over nothing.
    const JITTER: f32 = 0.0005;
    const { assert!(JITTER < DEPTH_TOLERANCE && JITTER < MISS_TOLERANCE) };
    let mut frame = SceneFrame::default();
    for y in 0..height {
        for x in 0..width {
            let hash = (x.wrapping_mul(73_856_093)
                ^ y.wrapping_mul(19_349_663)
                ^ k.wrapping_mul(83_492_791))
                % 1000;
            frame
                .depth
                .push(0.5 * (1.0 + JITTER * hash as f32 / 1000.0));
            let shade = (40 + 50 * k + x % 16) as u8;
            frame
                .colour
                .push([shade, 255 - shade, (y % 200) as u8, 255]);
            let hole = RULES_HOLE_AT..RULES_HOLE_AT + RULES_HOLE;
            let away = hole.contains(&x) && hole.contains(&y);
            // The newest frame's vector leaves the screen at every phase
            // short of 1; so does the previous frame's, reversed.
            frame
                .motion
                .push(if away { [AWAY, 0.0] } else { [0.0, 0.0] });
        }
    }
    frame
}

/// The rules picture's UI: one faint patch.
fn rules_ui(width: u32, height: u32) -> Vec<[u8; 4]> {
    let mut ui = vec![[0u8; 4]; (width * height) as usize];
    for y in 4..12 {
        for x in 40..60.min(width) {
            ui[(y * width + x) as usize] = [255, 255, 255, FAINT];
        }
    }
    ui
}

/// One run of the generator over a scene's frames.
struct Case {
    scene: Picture,
    size: (u32, u32),
    phases: &'static [f32],
    /// Hands the generator depth stored larger-nearer (1 - depth).
    inverted: bool,
    /// Hands it vectors in units of this many pixels (divided by it).
    motion_scale: f32,
    /// Hands it vectors as RG16Float, as D3DMetal does, instead of RG32Float.
    half_motion: bool,
    /// Hands it the UI composited over each frame's colour, as D3DMetal
    /// does, instead of a layer with its own alpha.
    composited_ui: bool,
    /// The depth texture's format: R32Float, or a depth format as D3DMetal
    /// hands it (Depth32Float_Stencil8).
    depth_format: u64,
}

impl Case {
    fn name(&self) -> String {
        let (w, h) = self.size;
        let mut name = format!("{} {w}x{h} {}x", self.scene.name(), self.phases.len() + 1);
        if self.inverted {
            name.push_str(" inverted depth");
        }
        if self.motion_scale != 1.0 {
            let _ = write!(name, " motion scale {}", self.motion_scale);
        }
        if self.half_motion {
            name.push_str(" half-float motion");
        }
        if self.composited_ui {
            name.push_str(" composited UI");
        }
        match self.depth_format {
            format::DEPTH16_UNORM => name.push_str(" Depth16Unorm"),
            format::DEPTH32_FLOAT => name.push_str(" Depth32Float"),
            format::DEPTH32_FLOAT_STENCIL8 => name.push_str(" Depth32Float_Stencil8"),
            _ => {}
        }
        name
    }

    /// The UI texture for real frame k: the picture's UI layer, or that
    /// layer composited over the frame's colour.
    fn ui(&self, k: u32) -> Option<Vec<[u8; 4]>> {
        let layer = self.scene.ui(self.size.0, self.size.1)?;
        if !self.composited_ui {
            return Some(layer);
        }
        let over = |c: u8, u: u8, a: u8| {
            let a = f32::from(a) / 255.0;
            (f32::from(c) + a * (f32::from(u) - f32::from(c))).round() as u8
        };
        let colour = self.frame(k).colour;
        let composited = colour.iter().zip(&layer);
        let mut ui: Vec<[u8; 4]> = composited
            .map(|(c, u)| {
                [
                    over(c[0], u[0], u[3]),
                    over(c[1], u[1], u[3]),
                    over(c[2], u[2], u[3]),
                    255,
                ]
            })
            .collect();
        for x in NUDGED {
            let at = (NUDGED_ROW * self.size.0 + x) as usize;
            let step = if x % 2 == 0 { 1 } else { 2 };
            let c = &mut ui[at][1];
            *c = if *c < 128 { *c + step } else { *c - step };
        }
        Some(ui)
    }

    /// What the model is given for the UI texture `texels`.
    fn model_ui<'a>(&self, texels: &'a [[u8; 4]]) -> Ui<'a> {
        if self.composited_ui {
            Ui::Composited(texels)
        } else {
            Ui::Layer(texels)
        }
    }

    /// Real frame k as the game would hand it over.
    fn frame(&self, k: u32) -> SceneFrame {
        let mut frame = self.scene.frame(self.size.0, self.size.1, k);
        if self.inverted {
            frame.depth.iter_mut().for_each(|d| *d = 1.0 - *d);
        }
        if self.depth_format == format::DEPTH16_UNORM {
            // What the texture holds, for the model too.
            frame
                .depth
                .iter_mut()
                .for_each(|d| *d = (*d * DEPTH16_ONE).round() / DEPTH16_ONE);
        }
        for m in &mut frame.motion {
            *m = m.map(|v| v / self.motion_scale);
        }
        frame
    }

    fn args(&self) -> Args<'static> {
        Args {
            width: self.size.0,
            height: self.size.1,
            t: self.phases,
            depth_tolerance: DEPTH_TOLERANCE,
            motion_scale: [self.motion_scale; 2],
            depth_inverted: self.inverted,
        }
    }
}

/// Every scene at every size at 4x, then the other phase counts, inverted
/// depth, scaled vectors and half-float vectors on one scene each, and the
/// rules the scenes leave alone.
fn cases() -> Vec<Case> {
    let plain = |scene, size| Case {
        scene,
        size,
        phases: &FOUR_X,
        inverted: false,
        motion_scale: 1.0,
        half_motion: false,
        composited_ui: false,
        depth_format: format::R32_FLOAT,
    };
    let mut cases: Vec<Case> = SIZES
        .iter()
        .flat_map(|&size| Scene::ALL.map(|scene| plain(Picture::Scene(scene), size)))
        .collect();
    cases.push(Case {
        phases: &THREE_X,
        inverted: true,
        // Halves of the scenes' vectors: still whole multiples of a half pixel.
        motion_scale: 2.0,
        ..plain(Picture::Scene(Scene::Plain), SIZES[1])
    });
    cases.push(Case {
        phases: &TWO_X,
        ..plain(Picture::Scene(Scene::Hard), SIZES[0])
    });
    cases.push(Case {
        half_motion: true,
        ..plain(Picture::Scene(Scene::Hard), SIZES[1])
    });
    cases.push(plain(Picture::Rules, SIZES[1]));
    cases.push(Case {
        composited_ui: true,
        ..plain(Picture::Rules, SIZES[1])
    });
    // Its translucent banner over a panning background.
    cases.push(Case {
        composited_ui: true,
        ..plain(Picture::Scene(Scene::Banner), SIZES[1])
    });
    // Depth as D3DMetal hands it, and the other depth formats.
    cases.push(Case {
        depth_format: format::DEPTH32_FLOAT_STENCIL8,
        ..plain(Picture::Scene(Scene::Hard), SIZES[1])
    });
    cases.push(Case {
        depth_format: format::DEPTH32_FLOAT,
        inverted: true,
        ..plain(Picture::Scene(Scene::Plain), SIZES[1])
    });
    cases.push(Case {
        depth_format: format::DEPTH16_UNORM,
        ..plain(Picture::Scene(Scene::Plain), SIZES[0])
    });
    cases
}

fn floats(values: impl Iterator<Item = f32>) -> Vec<u8> {
    values.flat_map(f32::to_le_bytes).collect()
}

/// `v` as an IEEE half float, for values a half holds exactly: the scenes'
/// vectors are whole multiples of a half pixel well below 1024.
fn half(v: f32) -> u16 {
    /// A half's exponent bias, less a float's.
    const REBIAS: i32 = 127 - 15;
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    if v == 0.0 {
        return sign;
    }
    let exponent = ((bits >> 23) & 0xff) as i32 - REBIAS;
    let mantissa = bits & 0x7f_ffff;
    assert!(
        (1..31).contains(&exponent) && mantissa & 0x1fff == 0,
        "{v} is not exact as a half"
    );
    sign | ((exponent as u16) << 10) | (mantissa >> 13) as u16
}

/// Set to 1 where the GPU has Metal 4 (`just test` and `just mutants` off
/// CI), so that the GPU test fails there rather than skipping without it.
const REQUIRE_METAL4: &str = "CUVEE_REQUIRE_METAL4";

/// The GPU and what the test makes on it.
struct Gpu {
    device: Object<dyn MTLDevice>,
    queue: Object<dyn MTL4CommandQueue>,
    allocator: Object<dyn MTL4CommandAllocator>,
    command_buffer: Object<dyn MTL4CommandBuffer>,
    event: Object<dyn MTLSharedEvent>,
    signalled: u64,
}

impl Gpu {
    /// The system's GPU, or None when it has no Metal 4.
    fn open() -> Option<Self> {
        let device = MTLCreateSystemDefaultDevice()?;
        // A GPU without Metal 4, such as a virtual machine's, lacks the MTL4
        // methods altogether: calling one would abort the test.
        if !device.supportsFamily(MTLGPUFamily::Metal4) {
            return None;
        }
        Some(Self {
            queue: device.newMTL4CommandQueue()?,
            allocator: device.newCommandAllocator()?,
            command_buffer: device.newCommandBuffer()?,
            event: device.newSharedEvent()?,
            device,
            signalled: 0,
        })
    }

    /// A shared 2D texture the test can fill and read, or, in a depth
    /// format, a private one [`Gpu::upload_depth`] fills.
    fn texture(&self, (w, h): (u32, u32), format: u64) -> Result<Object<dyn MTLTexture>> {
        // SAFETY: a plain 2D descriptor of a nonzero size.
        let descriptor = unsafe {
            MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                MTLPixelFormat(format as usize),
                w as usize,
                h as usize,
                false,
            )
        };
        descriptor.setUsage(MTLTextureUsage::ShaderRead);
        descriptor.setStorageMode(if format::depth_format(format) {
            MTLStorageMode::Private
        } else {
            MTLStorageMode::Shared
        });
        self.device
            .newTextureWithDescriptor(&descriptor)
            .ok_or_else(|| "no texture".into())
    }

    /// A shared buffer of `length` bytes.
    fn buffer(&self, length: usize) -> Result<Object<dyn MTLBuffer>> {
        self.device
            .newBufferWithLength_options(length, MTLResourceOptions::StorageModeShared)
            .ok_or_else(|| "no buffer".into())
    }

    /// Fills `depth`, a private texture in a depth format, with `values`
    /// through `staging`, a shared buffer both are resident in `residency`
    /// with, and waits for it.
    fn upload_depth(
        &mut self,
        depth: &ProtocolObject<dyn MTLTexture>,
        staging: &ProtocolObject<dyn MTLBuffer>,
        residency: &ProtocolObject<dyn MTLResidencySet>,
        size: (u32, u32),
        values: &[f32],
    ) -> Result<()> {
        let format = depth.pixelFormat().0 as u64;
        let bytes: Vec<u8> = if format == format::DEPTH16_UNORM {
            values
                .iter()
                .flat_map(|d| ((d * DEPTH16_ONE).round() as u16).to_le_bytes())
                .collect()
        } else {
            floats(values.iter().copied())
        };
        let texel = if format == format::DEPTH16_UNORM {
            TWO
        } else {
            FOUR
        };
        assert_eq!(bytes.len(), size.0 as usize * size.1 as usize * texel);
        assert!(bytes.len() <= staging.length());
        // SAFETY: the buffer is shared and at least as long as `bytes`, as
        // asserted, and no GPU work on it is in flight.
        unsafe {
            std::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                staging.contents().as_ptr().cast::<u8>(),
                bytes.len(),
            );
        }
        // Depth32Float_Stencil8 takes the depth plane only, by its option.
        let options = if format == format::DEPTH32_FLOAT_STENCIL8 {
            MTLBlitOption::DepthFromDepthStencil
        } else {
            MTLBlitOption::empty()
        };
        let encoder = self.begin(&[residency])?;
        // SAFETY: the buffer holds one row of `texel`-byte depths per row
        // of the texture, which is 2D, of `size`, with a first mip and slice.
        unsafe {
            encoder.copyFromBuffer_sourceOffset_sourceBytesPerRow_sourceBytesPerImage_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin_options(
                staging,
                0,
                size.0 as usize * texel,
                bytes.len(),
                region(size).size,
                depth,
                0,
                0,
                MTLOrigin { x: 0, y: 0, z: 0 },
                options,
            );
        }
        self.finish(&encoder, Ok(()))
    }

    /// Starts a command buffer that uses `residency`, and gives its encoder.
    fn begin(
        &self,
        residency: &[&ProtocolObject<dyn MTLResidencySet>],
    ) -> Result<Object<dyn MTL4ComputeCommandEncoder>> {
        self.command_buffer
            .beginCommandBufferWithAllocator(&self.allocator);
        for set in residency {
            self.command_buffer.useResidencySet(set);
        }
        generator::compute_encoder(&self.command_buffer).map_err(|e| format!("{e:?}").into())
    }

    /// Ends what `begin` started, and runs it and waits for it unless the
    /// encoding failed.
    fn finish(
        &mut self,
        encoder: &ProtocolObject<dyn MTL4ComputeCommandEncoder>,
        encoded: Result<()>,
    ) -> Result<()> {
        encoder.endEncoding();
        self.command_buffer.endCommandBuffer();
        encoded?;
        let buffers = [NonNull::from(&*self.command_buffer)];
        // SAFETY: one ended command buffer, which lives in `self`.
        unsafe { self.queue.commit_count(NonNull::from(&buffers).cast(), 1) };
        self.signalled += 1;
        self.queue
            .signalEvent_value(ProtocolObject::from_ref(&*self.event), self.signalled);
        if !self
            .event
            .waitUntilSignaledValue_timeoutMS(self.signalled, WAIT_MS)
        {
            return Err("the GPU did not finish".into());
        }
        // The allocator's memory is free again once the work has run.
        self.allocator.reset();
        Ok(())
    }
}

fn region((w, h): (u32, u32)) -> MTLRegion {
    MTLRegion {
        origin: MTLOrigin { x: 0, y: 0, z: 0 },
        size: MTLSize {
            width: w as usize,
            height: h as usize,
            depth: 1,
        },
    }
}

fn upload(texture: &ProtocolObject<dyn MTLTexture>, size: (u32, u32), bytes: &[u8], texel: usize) {
    assert_eq!(bytes.len(), size.0 as usize * size.1 as usize * texel);
    // SAFETY: the texture is shared, 2D and of `size`; `bytes` holds one
    // row of `texel`-byte texels per row of it, as asserted.
    unsafe {
        texture.replaceRegion_mipmapLevel_withBytes_bytesPerRow(
            region(size),
            0,
            NonNull::new_unchecked(bytes.as_ptr().cast_mut()).cast(),
            size.0 as usize * texel,
        );
    }
}

fn download(texture: &ProtocolObject<dyn MTLTexture>, size: (u32, u32)) -> Vec<u8> {
    let mut bytes = vec![0u8; size.0 as usize * size.1 as usize * FOUR];
    // SAFETY: the texture is shared, 2D, RGBA8 and of `size`, and no GPU
    // work on it is in flight; `bytes` holds all of it.
    unsafe {
        texture.getBytes_bytesPerRow_fromRegion_mipmapLevel(
            NonNull::new_unchecked(bytes.as_mut_ptr()).cast(),
            size.0 as usize * FOUR,
            region(size),
            0,
        );
    }
    bytes
}

/// Runs the case's frames through the generator, and returns what it made
/// between each pair of frames, by phase, as RGBA8 bytes.
fn generate(gpu: &mut Gpu, case: &Case) -> Result<Vec<Vec<Vec<u8>>>> {
    let size = case.size;
    let motion_format = if case.half_motion {
        format::RG16_FLOAT
    } else {
        format::RG32_FLOAT
    };
    let colour = gpu.texture(size, format::RGBA8_UNORM)?;
    let depth = gpu.texture(size, case.depth_format)?;
    let staging = gpu.buffer(size.0 as usize * size.1 as usize * FOUR)?;
    let motion = gpu.texture(size, motion_format)?;
    let outputs = [
        gpu.texture(size, format::RGBA8_UNORM)?,
        gpu.texture(size, format::RGBA8_UNORM)?,
        gpu.texture(size, format::RGBA8_UNORM)?,
    ];
    let ui = match case.ui(0) {
        Some(_) => Some(gpu.texture(size, format::RGBA8_UNORM)?),
        None => None,
    };
    let own: Retained<ProtocolObject<dyn MTLResidencySet>> = gpu
        .device
        .newResidencySetWithDescriptor_error(&MTLResidencySetDescriptor::new())
        .map_err(|e| e.to_string())?;
    for texture in [&colour, &depth, &motion]
        .into_iter()
        .chain(&outputs)
        .chain(&ui)
    {
        own.addAllocation(ProtocolObject::from_ref(&**texture));
    }
    own.addAllocation(ProtocolObject::from_ref(&*staging));
    own.commit();

    let kernels = Kernels::new(&gpu.device).map_err(|e| format!("{e:?}"))?;
    let mut kernels = Some(kernels);
    let mut generator: Option<Generator> = None;
    let mut made = Vec::new();
    for k in 0..FRAMES {
        let scene = case.frame(k);
        upload(&colour, size, &scene.colour.concat(), FOUR);
        if let (Some(ui), Some(texels)) = (&ui, case.ui(k)) {
            upload(ui, size, &texels.concat(), FOUR);
        }
        if format::depth_format(case.depth_format) {
            gpu.upload_depth(&depth, &staging, &own, size, &scene.depth)?;
        } else {
            upload(&depth, size, &floats(scene.depth.iter().copied()), FOUR);
        }
        if case.half_motion {
            let halves: Vec<u8> = scene
                .motion
                .iter()
                .flatten()
                .flat_map(|v| half(*v).to_le_bytes())
                .collect();
            upload(&motion, size, &halves, FOUR);
        } else {
            upload(
                &motion,
                size,
                &floats(scene.motion.iter().flatten().copied()),
                EIGHT,
            );
        }
        let frame = Frame {
            colour: &colour,
            depth: &depth,
            motion: &motion,
            ui: ui.as_deref(),
            output: &outputs[0],
            motion_scale: (case.motion_scale, case.motion_scale),
            depth_inverted: case.inverted,
            ui_composited: case.composited_ui,
        };
        if generator.is_none() {
            let kernels = kernels.take().ok_or("kernels used twice")?;
            let made =
                Generator::new(&gpu.device, kernels, &frame).map_err(|e| format!("{e:?}"))?;
            generator = Some(made);
        }
        let g = generator.as_mut().ok_or("no generator")?;
        let encoder = gpu.begin(&[g.residency(), &own])?;
        let mut encode = || -> Result<bool> {
            let generated = g
                .generate(&encoder, &frame, case.phases)
                .map_err(|e| format!("{e:?}"))?;
            if generated {
                for (i, output) in outputs.iter().take(case.phases.len()).enumerate() {
                    g.copy_out(&encoder, i, output)
                        .map_err(|e| format!("{e:?}"))?;
                }
            }
            Ok(generated)
        };
        let encoded = encode();
        let generated = *encoded.as_ref().unwrap_or(&false);
        gpu.finish(&encoder, encoded.map(|_| ()))?;
        assert_eq!(generated, k > 0, "{}: frame {k}", case.name());
        if generated {
            made.push(
                outputs
                    .iter()
                    .take(case.phases.len())
                    .map(|o| download(o, size))
                    .collect(),
            );
        }
    }
    Ok(made)
}

/// How many pixels of `made` are more than TOLERANCE from the model's
/// phase, and the first few, each named with the pass that decided it in
/// the model.
fn compare(made: &[u8], expected: &Phase, width: u32) -> (usize, Vec<String>) {
    let mut count = 0;
    let mut named = Vec::new();
    let texels = made.as_chunks::<FOUR>().0;
    for (i, (got, want)) in texels.iter().zip(&expected.texels).enumerate() {
        if got
            .iter()
            .zip(want)
            .all(|(a, b)| a.abs_diff(*b) <= TOLERANCE)
        {
            continue;
        }
        count += 1;
        if named.len() < NAMED {
            let (x, y) = (i as u32 % width, i as u32 / width);
            let under = if expected.under_ui[i] {
                ", under the UI"
            } else {
                ""
            };
            named.push(format!(
                "({x}, {y}): {got:?}, model {want:?} from {:?}{under}",
                expected.source[i]
            ));
        }
    }
    (count, named)
}

#[test]
fn phases_match_the_cpu_model() {
    let Some(mut gpu) = Gpu::open() else {
        let required = std::env::var_os(REQUIRE_METAL4).is_some_and(|v| v == "1");
        assert!(
            !required,
            "this Mac's GPU has no Metal 4, and {REQUIRE_METAL4}=1 says it has"
        );
        eprintln!("skipped: this Mac's GPU has no Metal 4");
        return;
    };
    let mut report = String::new();
    for case in cases() {
        let made = generate(&mut gpu, &case).unwrap();
        assert_eq!(made.len(), FRAMES as usize - 1, "{}", case.name());
        for (k, phases) in (1..).zip(&made) {
            let ui = case.ui(k);
            let expected = model::generate(
                &case.frame(k - 1),
                &case.frame(k),
                ui.as_deref().map(|texels| case.model_ui(texels)),
                &case.args(),
            );
            assert_eq!(phases.len(), expected.len(), "{}", case.name());
            for (i, (phase, want)) in phases.iter().zip(&expected).enumerate() {
                let (count, named) = compare(phase, want, case.size.0);
                let at = format!("{}, frames {} to {k}, phase {}", case.name(), k - 1, i + 1);
                eprintln!("{at}: {count} pixels past ±{TOLERANCE}");
                if count > 0 {
                    let _ = writeln!(report, "{at}: {count} pixels past ±{TOLERANCE}");
                    for n in named {
                        let _ = writeln!(report, "  {n}");
                    }
                }
            }
        }
    }
    assert!(
        report.is_empty(),
        "the generator differs from the CPU model:\n{report}"
    );
}

#[test]
fn bytes_within_one_match_and_others_are_named() {
    let phase = Phase {
        texels: vec![[10, 20, 30, 255], [100, 100, 100, 255]],
        source: vec![model::Source::Blend, model::Source::Fill],
        under_ui: vec![false, true],
    };
    let (count, named) = compare(&[11, 19, 30, 255, 100, 102, 100, 255], &phase, 1);
    assert_eq!(count, 1);
    assert_eq!(
        named,
        ["(0, 1): [100, 102, 100, 255], model [100, 100, 100, 255] from Fill, under the UI"]
    );
}

#[test]
fn every_scene_and_size_is_checked() {
    let cases = cases();
    for scene in Scene::ALL {
        for size in SIZES {
            assert!(
                cases
                    .iter()
                    .any(|c| c.scene == Picture::Scene(scene) && c.size == size)
            );
        }
    }
    assert!(cases.iter().any(|c| c.inverted && c.motion_scale != 1.0));
    assert!(cases.iter().any(|c| c.half_motion));
    assert!(cases.iter().any(|c| c.composited_ui));
    for depth in [
        format::DEPTH16_UNORM,
        format::DEPTH32_FLOAT,
        format::DEPTH32_FLOAT_STENCIL8,
    ] {
        assert!(cases.iter().any(|c| c.depth_format == depth), "{depth}");
    }
    for count in 1..=3 {
        assert!(cases.iter().any(|c| c.phases.len() == count), "{count}");
    }
    assert_eq!(
        cases[12].name(),
        "plain 646x363 3x inverted depth motion scale 2"
    );
    assert_eq!(cases[14].name(), "hard 646x363 4x half-float motion");
    assert_eq!(cases[15].name(), "rules 646x363 4x");
    assert_eq!(cases[16].name(), "rules 646x363 4x composited UI");
    assert_eq!(cases[17].name(), "banner 646x363 4x composited UI");
    assert_eq!(cases[18].name(), "hard 646x363 4x Depth32Float_Stencil8");
    assert_eq!(
        cases[19].name(),
        "plain 646x363 4x inverted depth Depth32Float"
    );
}

#[test]
fn a_case_hands_over_the_frames_as_asked() {
    let case = &cases()[12];
    let scene = case.scene.frame(case.size.0, case.size.1, 2);
    let handed = case.frame(2);
    assert_eq!(handed.depth[0], 1.0 - scene.depth[0]);
    let moving = scene.motion.iter().position(|m| m[0] != 0.0).unwrap();
    assert_eq!(handed.motion[moving][0] * 2.0, scene.motion[moving][0]);
    assert_eq!(handed.colour, scene.colour);
}

#[test]
fn halves_are_exact() {
    assert_eq!(half(0.0), 0);
    assert_eq!(half(1.0), 0x3c00);
    assert_eq!(half(-2.5), 0xc100);
    assert_eq!(half(32.0), 0x5000);
    assert_eq!(half(0.5), 0x3800);
}

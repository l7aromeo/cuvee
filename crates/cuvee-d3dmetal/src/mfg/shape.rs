//! What a generator is made for: its inputs' size and formats.

use super::{
    ARGS_WORDS, DEPTH_TOLERANCE, GROUP, Generate, Input, MAX_PHASES, Refusal, Unsupported, format,
    hud_lists,
};

/// The largest jitter the upsample takes, in render pixels, either way. A
/// sample's jitter lies within its pixel, half a pixel either way; the
/// upsample's texel search (`texel` in interp.metal) reaches one.
const MAX_JITTER: f32 = 1.0;

/// Texels by which the depth and the vectors may differ in each direction
/// and still be one render size. A game rounds its render size two ways for
/// two targets: one at the viewport's size, one padded (the vectors at
/// 1003x564 beside depth at 1004x564, under an upscaler whose content is
/// 1003x564). Both start at the same texel, so the generator reads both over
/// the size they share and leaves the padding out.
const ROUNDING: u64 = 1;

/// What a texture is, as far as the generator cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Texture {
    /// One 2D texture with one sample, which the kernels and a copy of its
    /// first mip need.
    pub plain: bool,
    pub width: u64,
    pub height: u64,
    /// Its `MTLPixelFormat`.
    pub format: u64,
}

/// One real frame's inputs, described, and the texture its phases go to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inputs {
    pub colour: Texture,
    pub depth: Texture,
    pub motion: Texture,
    /// A UI layer laid over every phase, if the game gives one.
    pub ui: Option<Texture>,
    pub output: Texture,
}

/// What the GPU a generator runs on can do, as far as the shape cares;
/// read once, when the generator is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gpu {
    /// Whether a linear sampler reads 32-bit float textures
    /// (`supports32BitFloatFiltering`).
    pub filters_float32: bool,
    /// Whether a kernel may read and write an 8-bit integer texture
    /// (`readWriteTextureSupport` tier 2).
    pub reads_writes_r8: bool,
}

/// The sizes and formats a generator is made for, from its first frame.
/// Its own textures have the same formats, since a copy needs them equal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// The colour's size, at which every phase is made.
    pub width: u32,
    pub height: u32,
    /// The output's size, which the UI shares: the colour's, or larger when
    /// the game scales its upscaled colour up once more before the UI goes
    /// over it. The phases are then scaled to it the same way
    /// ([`Pass::Scale`](super::Pass::Scale)).
    pub output_width: u32,
    pub output_height: u32,
    /// The size the depth and the vectors share, at which the kernels read
    /// both: the colour's, or smaller when the game renders below the size
    /// it shows and upscales the colour.
    pub input_width: u32,
    pub input_height: u32,
    /// The depth's and the vectors' own sizes, each the input size or up to
    /// `ROUNDING` texels larger in each direction.
    pub depth_size: (u32, u32),
    pub motion_size: (u32, u32),
    pub colour: u64,
    pub depth: u64,
    pub motion: u64,
    pub output: u64,
}

impl Shape {
    /// The shape of a generator for `first` on `gpu`, or why there can be
    /// none.
    pub fn new(first: &Inputs, gpu: Gpu) -> Result<Self, Refusal> {
        let takes = |input: Input, texture: &Texture, of: fn(u64) -> bool| {
            if !texture.plain {
                Err(Unsupported::NotPlain(input))
            } else if !of(texture.format) {
                Err(Unsupported::Format {
                    input,
                    format: texture.format,
                })
            } else {
                Ok(())
            }
        };
        let taken = takes(Input::Colour, &first.colour, format::colour)
            .and_then(|()| takes(Input::Depth, &first.depth, format::depth))
            .and_then(|()| takes(Input::Motion, &first.motion, format::motion))
            .and_then(|()| takes(Input::Output, &first.output, format::colour))
            .and_then(|()| {
                first
                    .ui
                    .as_ref()
                    .map_or(Ok(()), |ui| takes(Input::Ui, ui, format::ui))
            });
        taken.map_err(Refusal::Unsupported)?;
        // The resolve samples the colour; the output is only written.
        if format::float32(first.colour.format) && !gpu.filters_float32 {
            return Err(Refusal::Unsupported(Unsupported::Unfilterable {
                input: Input::Colour,
                format: first.colour.format,
            }));
        }
        // Every frame without a UI layer runs the HUD finder, and any frame
        // may come without one, so a GPU that cannot run it takes none.
        if !gpu.reads_writes_r8 {
            return Err(Refusal::Unsupported(Unsupported::NoReadWrite));
        }
        let too_large = |_| Refusal::Unsupported(Unsupported::TooLarge);
        let fits = |n: u64| u32::try_from(n).map_err(too_large);
        let (width, height) = (fits(first.colour.width)?, fits(first.colour.height)?);
        let (input_width, input_height) = sizes(first).map_err(Refusal::Unsupported)?;
        let size = |t: &Texture| Ok::<_, Refusal>((fits(t.width)?, fits(t.height)?));
        Ok(Self {
            width,
            height,
            output_width: fits(first.output.width)?,
            output_height: fits(first.output.height)?,
            // No larger than the colour, as `sizes` found, so they fit too.
            input_width: fits(input_width)?,
            input_height: fits(input_height)?,
            depth_size: size(&first.depth)?,
            motion_size: size(&first.motion)?,
            colour: first.colour.format,
            depth: first.depth.format,
            motion: first.motion.format,
            output: first.output.format,
        })
    }

    /// Whether a frame's inputs fit this shape: every texture its size and
    /// the inputs and output the same formats. A UI layer may come and go
    /// and change format: the kernels only read it.
    pub fn check(&self, inputs: &Inputs) -> Result<(), Refusal> {
        let at = |texture: &Texture, (width, height): (u32, u32), format: Option<u64>| {
            texture.plain
                && texture.width == u64::from(width)
                && texture.height == u64::from(height)
                && format.is_none_or(|f| texture.format == f)
        };
        let shown = (self.width, self.height);
        let output = (self.output_width, self.output_height);
        let ui = inputs
            .ui
            .as_ref()
            .is_none_or(|ui| at(ui, output, None) && format::ui(ui.format));
        if at(&inputs.colour, shown, Some(self.colour))
            && at(&inputs.depth, self.depth_size, Some(self.depth))
            && at(&inputs.motion, self.motion_size, Some(self.motion))
            && at(&inputs.output, output, Some(self.output))
            && ui
        {
            Ok(())
        } else {
            Err(Refusal::Mismatch)
        }
    }

    /// Whether the depth and vectors are smaller than the colour, so that an
    /// upsample pass brings them to its size before the others.
    pub fn resamples(&self) -> bool {
        (self.input_width, self.input_height) != (self.width, self.height)
    }

    /// Whether the output is larger than the colour, so that a scale pass
    /// brings each phase to its size and lays the UI over it there.
    pub fn scales(&self) -> bool {
        (self.output_width, self.output_height) != (self.width, self.height)
    }

    /// Whether the scale pass writes the first phase straight into the
    /// output of the call that generates, which kernels can write (`writable`),
    /// rather than into the generator's own and copying it there.
    pub fn writes_first_output(&self, writable: bool) -> bool {
        self.scales() && writable
    }

    /// Whether the game's depth is a depth format, which the `read_depth`
    /// pass reads into the generator's own R32Float texture before the
    /// others; R32Float depth they read where it is.
    pub fn reads_depth(&self) -> bool {
        format::depth_format(self.depth)
    }

    /// Bytes of each plane buffer: the nearest depth landing on each pixel
    /// (two planes per phase, then the chain's), the source index that won
    /// (as many), the resolved depth (one plane per phase), and the miss
    /// test's rows (one plane per real frame).
    pub fn plane_sizes(&self) -> [u64; 4] {
        /// Bytes per pixel of one plane of 32-bit values.
        const PLANE: u64 = 4;
        let plane = u64::from(self.width) * u64::from(self.height) * PLANE;
        let phases = MAX_PHASES as u64;
        let landings = (2 * phases + 1) * plane;
        [landings, landings, phases * plane, 2 * plane]
    }

    /// Threads each kernel is dispatched with, in x and y: one per pixel,
    /// rounded up to whole groups, which the kernels' bounds check trims.
    pub fn threads(&self) -> (u32, u32) {
        whole_groups(self.width, self.height)
    }

    /// The size of the HUD finder's tiles texture: one texel per group of
    /// the colour's threads (`texture::HUD_TILES`).
    pub fn hud_tiles(&self) -> (u32, u32) {
        (self.width.div_ceil(GROUP), self.height.div_ceil(GROUP))
    }

    /// The size of the kept UI's tiles texture: one texel per group of the
    /// output's threads (`texture::UI_TILES`).
    pub fn ui_tiles(&self) -> (u32, u32) {
        (
            self.output_width.div_ceil(GROUP),
            self.output_height.div_ceil(GROUP),
        )
    }

    /// Bytes of the HUD finder's tile lists: the dispatch arguments, then a
    /// word per tile for each of the two lists, which hold each tile at
    /// most once.
    pub fn hud_lists_size(&self) -> u64 {
        let (across, down) = self.hud_tiles();
        hud_lists::LISTS + 2 * u64::from(across) * u64::from(down) * hud_lists::WORD
    }

    /// Threads the scale pass is dispatched with: one per output pixel, in
    /// whole groups.
    pub fn output_threads(&self) -> (u32, u32) {
        whole_groups(self.output_width, self.output_height)
    }

    /// The kernels' `Args` for one generate: the phases, how many there are,
    /// the size, the depth tolerance, the motion vector scale, whether depth
    /// is inverted and the UI composited, the depth's and vectors' size and
    /// the jitter of their samples, in their pixels; word 7 is the plan's
    /// [`prev_step`](Generate::prev_step), and word 18 its
    /// [`hud_turn`](Generate::hud_turn), and word 19 its
    /// [`ui_step`](Generate::ui_step).
    ///
    /// `motion_scale` takes the game's vectors to pixels of their own size;
    /// the kernels read them at the colour's size, so it grows by as much.
    /// `jitter_offset` is MetalFX's `jitterOffset` as D3DMetal sets it: the
    /// negative of where in their pixels the samples were taken, which is
    /// what the kernels read. Depth edges line up with the output colour's
    /// at that negative on every frame of the SR recordings. A jitter that
    /// is not a number reads as none, and one beyond a render pixel either
    /// way (`MAX_JITTER`) as that much. Words 16 and 17 are the output's
    /// size.
    pub fn args(
        &self,
        t: &[f32],
        motion_scale: (f32, f32),
        jitter_offset: (f32, f32),
        depth_inverted: bool,
        ui_composited: bool,
        plan: &Generate,
    ) -> [u32; ARGS_WORDS] {
        let phase = |i: usize| t.get(i).copied().unwrap_or(0.0).to_bits();
        // A schedule takes at most MAX_PHASES, so the count fits.
        let count = u32::try_from(t.len().min(MAX_PHASES)).unwrap_or(0);
        // Metal's textures are at most 16384 wide, so exact as f32.
        let grow = |shown: u32, input: u32| shown as f32 / input as f32;
        let motion_scale = (
            motion_scale.0 * grow(self.width, self.input_width),
            motion_scale.1 * grow(self.height, self.input_height),
        );
        // Where the samples were taken, within MAX_JITTER.
        let held = |offset: f32| {
            if offset.is_nan() {
                0.0
            } else {
                (-offset).clamp(-MAX_JITTER, MAX_JITTER)
            }
        };
        [
            phase(0),
            phase(1),
            phase(2),
            count,
            self.width,
            self.height,
            DEPTH_TOLERANCE.to_bits(),
            plan.prev_step().to_bits(),
            motion_scale.0.to_bits(),
            motion_scale.1.to_bits(),
            u32::from(depth_inverted),
            u32::from(ui_composited),
            self.input_width,
            self.input_height,
            held(jitter_offset.0).to_bits(),
            held(jitter_offset.1).to_bits(),
            self.output_width,
            self.output_height,
            plan.hud_turn,
            plan.ui_step as u32,
        ]
    }
}

/// Threads covering `width` by `height` pixels in whole groups, which the
/// kernels' bounds checks trim.
fn whole_groups(width: u32, height: u32) -> (u32, u32) {
    (
        width.div_ceil(GROUP) * GROUP,
        height.div_ceil(GROUP) * GROUP,
    )
}

/// Whether the first frame's textures have sizes a generator takes, and the
/// size the depth and vectors share: the vectors the depth's size to within
/// `ROUNDING` texels each way, that shared size no larger than the colour,
/// the output no smaller than the colour, and the UI the output's size.
/// Names the first that does not fit.
fn sizes(first: &Inputs) -> Result<(u64, u64), Unsupported> {
    let size = |t: &Texture| (t.width, t.height);
    let unfit = |input, texture: &Texture, against, other: &Texture| Unsupported::Size {
        input,
        size: size(texture),
        against,
        against_size: size(other),
    };
    let (colour, depth, motion, output) =
        (&first.colour, &first.depth, &first.motion, &first.output);
    let rounded = |a: u64, b: u64| a.abs_diff(b) <= ROUNDING;
    if !(rounded(motion.width, depth.width) && rounded(motion.height, depth.height)) {
        return Err(unfit(Input::Motion, motion, Input::Depth, depth));
    }
    let input = (
        depth.width.min(motion.width),
        depth.height.min(motion.height),
    );
    if input.0 > colour.width || input.1 > colour.height {
        return Err(unfit(Input::Depth, depth, Input::Colour, colour));
    }
    if output.width < colour.width || output.height < colour.height {
        return Err(unfit(Input::Output, output, Input::Colour, colour));
    }
    match &first.ui {
        Some(ui) if size(ui) != size(output) => Err(unfit(Input::Ui, ui, Input::Output, output)),
        _ => Ok(input),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mfg::UiStep;
    use crate::mfg::format::*;

    /// A plan with or without a chained frame before, and the HUD finder's
    /// turn.
    fn plan(chained: bool, hud_turn: u32) -> Generate {
        Generate {
            passes: None,
            chained,
            finds_hud: true,
            hud_turn,
            ui_step: UiStep::Afresh,
            again: None,
        }
    }

    fn texture(format: u64) -> Texture {
        Texture {
            plain: true,
            width: 1920,
            height: 1080,
            format,
        }
    }

    /// A GPU that filters 32-bit float, as every one the tests run on.
    const GPU: Gpu = Gpu {
        filters_float32: true,
        reads_writes_r8: true,
    };

    fn inputs() -> Inputs {
        Inputs {
            colour: texture(RGBA8_UNORM),
            depth: texture(R32_FLOAT),
            motion: texture(RG16_FLOAT),
            ui: None,
            output: texture(RGBA8_UNORM),
        }
    }

    #[test]
    fn a_shape_takes_the_first_frames_size_and_formats() {
        let shape = Shape::new(&inputs(), GPU).unwrap();
        assert_eq!(
            shape,
            Shape {
                width: 1920,
                height: 1080,
                output_width: 1920,
                output_height: 1080,
                input_width: 1920,
                input_height: 1080,
                depth_size: (1920, 1080),
                motion_size: (1920, 1080),
                colour: RGBA8_UNORM,
                depth: R32_FLOAT,
                motion: RG16_FLOAT,
                output: RGBA8_UNORM,
            }
        );
        assert_eq!(shape.check(&inputs()), Ok(()));
        assert!(!shape.resamples());
        assert!(!shape.scales());
        assert!(!shape.writes_first_output(true));
    }

    /// Inputs as a game that upscales gives them: depth and vectors at the
    /// size it renders, the colour at the size it shows.
    fn rendered(width: u64, height: u64) -> Inputs {
        let mut i = inputs();
        for t in [&mut i.depth, &mut i.motion] {
            t.width = width;
            t.height = height;
        }
        i
    }

    #[test]
    fn depth_and_vectors_below_the_colour_are_taken() -> Result<(), Refusal> {
        let shape = Shape::new(&rendered(1280, 720), GPU)?;
        assert_eq!((shape.width, shape.height), (1920, 1080));
        assert_eq!((shape.input_width, shape.input_height), (1280, 720));
        assert!(shape.resamples());
        assert_eq!(shape.check(&rendered(1280, 720)), Ok(()));
        // Smaller in one direction only still resamples.
        assert!(Shape::new(&rendered(1920, 720), GPU)?.resamples());
        assert!(Shape::new(&rendered(1280, 1080), GPU)?.resamples());
        Ok(())
    }

    #[test]
    fn a_frame_at_another_render_size_needs_another_generator() -> Result<(), Refusal> {
        let shape = Shape::new(&rendered(1280, 720), GPU)?;
        assert_eq!(shape.check(&rendered(960, 540)), Err(Refusal::Mismatch));
        assert_eq!(shape.check(&inputs()), Err(Refusal::Mismatch));
        let native = Shape::new(&inputs(), GPU)?;
        assert_eq!(native.check(&rendered(1280, 720)), Err(Refusal::Mismatch));
        Ok(())
    }

    #[test]
    fn only_a_depth_format_is_read_first() -> Result<(), Refusal> {
        let mut i = inputs();
        assert!(!Shape::new(&i, GPU)?.reads_depth());
        i.depth.format = format::DEPTH32_FLOAT_STENCIL8;
        let shape = Shape::new(&i, GPU)?;
        assert!(shape.reads_depth());
        assert_eq!(shape.depth, format::DEPTH32_FLOAT_STENCIL8);
        Ok(())
    }

    #[test]
    fn unsupported_inputs_are_refused_naming_what() {
        let refused = |change: fn(&mut Inputs)| {
            let mut i = inputs();
            change(&mut i);
            Shape::new(&i, GPU)
        };
        let format =
            |input, format| Err(Refusal::Unsupported(Unsupported::Format { input, format }));
        let not_plain = |input| Err(Refusal::Unsupported(Unsupported::NotPlain(input)));
        assert_eq!(
            refused(|i| i.colour.format = RGBA8_UNORM_SRGB),
            format(Input::Colour, RGBA8_UNORM_SRGB)
        );
        assert_eq!(
            refused(|i| i.depth.format = DEPTH24_UNORM_STENCIL8),
            format(Input::Depth, DEPTH24_UNORM_STENCIL8)
        );
        assert_eq!(
            refused(|i| i.motion.format = RG16_SNORM),
            format(Input::Motion, RG16_SNORM)
        );
        assert_eq!(
            refused(|i| i.output.format = RGBA8_UNORM_SRGB),
            format(Input::Output, RGBA8_UNORM_SRGB)
        );
        assert_eq!(
            refused(|i| i.ui = Some(texture(R32_FLOAT))),
            format(Input::Ui, R32_FLOAT)
        );
        assert_eq!(
            refused(|i| i.colour.plain = false),
            not_plain(Input::Colour)
        );
        assert_eq!(refused(|i| i.depth.plain = false), not_plain(Input::Depth));
        assert_eq!(
            refused(|i| i.motion.plain = false),
            not_plain(Input::Motion)
        );
        assert_eq!(
            refused(|i| i.output.plain = false),
            not_plain(Input::Output)
        );
        assert_eq!(
            refused(|i| i.ui = Some(Texture {
                plain: false,
                ..texture(RGBA8_UNORM)
            })),
            not_plain(Input::Ui)
        );
        let too_large = Err(Refusal::Unsupported(Unsupported::TooLarge));
        assert_eq!(
            refused(|i| i.colour.width = u64::from(u32::MAX) + 1),
            too_large
        );
        assert_eq!(
            refused(|i| i.colour.height = u64::from(u32::MAX) + 1),
            too_large
        );
    }

    #[test]
    fn float_colour_needs_a_gpu_that_filters_it() {
        let mut i = inputs();
        i.colour.format = RGBA32_FLOAT;
        i.output.format = RGBA32_FLOAT;
        let unfiltered = Gpu {
            filters_float32: false,
            ..GPU
        };
        assert_eq!(
            Shape::new(&i, unfiltered),
            Err(Refusal::Unsupported(Unsupported::Unfilterable {
                input: Input::Colour,
                format: RGBA32_FLOAT
            }))
        );
        assert!(Shape::new(&i, GPU).is_ok());
        // Half floats filter everywhere; only 32-bit colour needs it.
        i.colour.format = RGBA16_FLOAT;
        i.output.format = RGBA16_FLOAT;
        assert!(Shape::new(&i, unfiltered).is_ok());
    }

    #[test]
    fn a_gpu_that_cannot_run_the_hud_finder_is_refused() {
        let no_read_write = Gpu {
            reads_writes_r8: false,
            ..GPU
        };
        let refused = Err(Refusal::Unsupported(Unsupported::NoReadWrite));
        assert_eq!(Shape::new(&inputs(), no_read_write), refused);
        // A game that gives a UI layer may still send a frame without one.
        let mut i = inputs();
        i.ui = Some(texture(RGBA8_UNORM));
        assert_eq!(Shape::new(&i, no_read_write), refused);
    }

    #[test]
    fn the_first_input_refused_is_named() {
        let mut i = inputs();
        i.depth.format = RG16_FLOAT;
        i.motion.format = R32_FLOAT;
        assert_eq!(
            Shape::new(&i, GPU),
            Err(Refusal::Unsupported(Unsupported::Format {
                input: Input::Depth,
                format: RG16_FLOAT
            }))
        );
    }

    #[test]
    fn sizes_that_do_not_fit_are_refused_naming_what() {
        let refused = |change: fn(&mut Inputs)| {
            let mut i = rendered(1280, 720);
            change(&mut i);
            Shape::new(&i, GPU)
        };
        let unfit = |input, size, against, against_size| {
            Err(Refusal::Unsupported(Unsupported::Size {
                input,
                size,
                against,
                against_size,
            }))
        };
        let colour = (1920, 1080);
        assert_eq!(
            refused(|i| i.depth.width = 1921),
            unfit(Input::Motion, (1280, 720), Input::Depth, (1921, 720))
        );
        assert_eq!(
            refused(|i| i.depth.height = 1081),
            unfit(Input::Motion, (1280, 720), Input::Depth, (1280, 1081))
        );
        assert_eq!(
            refused(|i| i.motion.width = 1920),
            unfit(Input::Motion, (1920, 720), Input::Depth, (1280, 720))
        );
        assert_eq!(
            refused(|i| i.motion.height = 1080),
            unfit(Input::Motion, (1280, 1080), Input::Depth, (1280, 720))
        );
        assert_eq!(
            refused(|i| i.output.width = 1280),
            unfit(Input::Output, (1280, 1080), Input::Colour, colour)
        );
        assert_eq!(
            refused(|i| i.output.height = 720),
            unfit(Input::Output, (1920, 720), Input::Colour, colour)
        );
        assert_eq!(
            refused(|i| i.ui = Some(Texture {
                width: 1280,
                ..texture(RGBA8_UNORM)
            })),
            unfit(Input::Ui, (1280, 1080), Input::Output, colour)
        );
        assert_eq!(
            refused(|i| i.ui = Some(Texture {
                height: 720,
                ..texture(RGBA8_UNORM)
            })),
            unfit(Input::Ui, (1920, 720), Input::Output, colour)
        );
        assert!(refused(|i| i.ui = Some(texture(RGBA8_UNORM))).is_ok());
        // Vectors more than a rounding off the depth.
        assert_eq!(
            refused(|i| i.motion.width = 1278),
            unfit(Input::Motion, (1278, 720), Input::Depth, (1280, 720))
        );
        assert_eq!(
            refused(|i| i.motion.height = 722),
            unfit(Input::Motion, (1280, 722), Input::Depth, (1280, 720))
        );
        // Depth and vectors that share a size larger than the colour.
        let both_wide = |i: &mut Inputs| {
            i.depth.width = 1921;
            i.motion.width = 1921;
        };
        assert_eq!(
            refused(both_wide),
            unfit(Input::Depth, (1921, 720), Input::Colour, colour)
        );
        // The UI at the colour's size under a larger output.
        let mut i = rendered(1280, 720);
        i.colour.width = 1728;
        i.colour.height = 972;
        i.ui = Some(Texture {
            width: 1728,
            height: 972,
            ..texture(RGBA8_UNORM)
        });
        assert_eq!(
            Shape::new(&i, GPU),
            unfit(Input::Ui, (1728, 972), Input::Output, colour)
        );
    }

    /// The inputs a game handed D3DMetal's interpolator: rendered at
    /// 1003x564 into vectors of that size and depth one texel wider,
    /// upscaled to 1728x972, then scaled to a 1920x1080 output with the UI
    /// composited over it.
    fn scaled_game() -> Inputs {
        let at = |width, height, format| Texture {
            plain: true,
            width,
            height,
            format,
        };
        Inputs {
            colour: at(1728, 972, RGB10A2_UNORM),
            depth: at(1004, 564, DEPTH32_FLOAT_STENCIL8),
            motion: at(1003, 564, RG16_FLOAT),
            ui: Some(at(1920, 1080, RGB10A2_UNORM)),
            output: at(1920, 1080, RGB10A2_UNORM),
        }
    }

    #[test]
    fn a_game_s_rounded_depth_and_larger_output_are_taken() -> Result<(), Refusal> {
        let shape = Shape::new(&scaled_game(), GPU)?;
        assert_eq!((shape.width, shape.height), (1728, 972));
        assert_eq!((shape.output_width, shape.output_height), (1920, 1080));
        // Both read over the size they share: the vectors'.
        assert_eq!((shape.input_width, shape.input_height), (1003, 564));
        assert_eq!(shape.depth_size, (1004, 564));
        assert_eq!(shape.motion_size, (1003, 564));
        assert!(shape.resamples());
        assert!(shape.scales());
        assert!(shape.writes_first_output(true));
        assert!(!shape.writes_first_output(false));
        assert_eq!(shape.check(&scaled_game()), Ok(()));
        // The phases are made at the colour's size, scaled at the output's.
        assert_eq!(shape.threads(), (1728, 976));
        assert_eq!(shape.output_threads(), (1920, 1080));
        // A tile for each group, the last row of groups part outside.
        assert_eq!(shape.hud_tiles(), (216, 122));
        // The kept UI's tiles cover the output's groups.
        assert_eq!(shape.ui_tiles(), (240, 135));
        // The arguments' 8 words, then 216 * 122 tiles twice.
        assert_eq!(shape.hud_lists_size(), 4 * (8 + 2 * 216 * 122));
        // Render pixels grow to the colour's over the shared size.
        let args = shape.args(&[0.5], (1.0, 1.0), (0.0, 0.0), true, true, &plan(false, 0));
        assert_eq!(args[8], (1728.0f32 / 1003.0).to_bits());
        assert_eq!(args[12..14], [1003, 564]);
        assert_eq!(args[16..18], [1920, 1080]);
        Ok(())
    }

    #[test]
    fn either_of_depth_and_vectors_may_be_the_rounded_up_one() -> Result<(), Refusal> {
        let mut i = scaled_game();
        (i.depth.width, i.motion.width, i.motion.height) = (1003, 1004, 565);
        let shape = Shape::new(&i, GPU)?;
        assert_eq!((shape.input_width, shape.input_height), (1003, 564));
        // At the colour's own size, a padded depth is read over the colour.
        let mut native = inputs();
        native.depth.width = 1921;
        native.depth.height = 1081;
        let shape = Shape::new(&native, GPU)?;
        assert_eq!((shape.input_width, shape.input_height), (1920, 1080));
        assert!(!shape.resamples());
        Ok(())
    }

    #[test]
    fn a_later_frame_must_keep_each_texture_s_own_size() -> Result<(), Refusal> {
        let shape = Shape::new(&scaled_game(), GPU)?;
        let check = |change: fn(&mut Inputs)| {
            let mut i = scaled_game();
            change(&mut i);
            shape.check(&i)
        };
        assert_eq!(check(|i| i.depth.width = 1003), Err(Refusal::Mismatch));
        assert_eq!(check(|i| i.motion.width = 1004), Err(Refusal::Mismatch));
        assert_eq!(check(|i| i.output.width = 1728), Err(Refusal::Mismatch));
        assert_eq!(check(|i| i.output.height = 972), Err(Refusal::Mismatch));
        let ui_at_colour = |i: &mut Inputs| {
            i.ui = Some(Texture {
                width: 1728,
                height: 972,
                ..i.colour
            });
        };
        assert_eq!(check(ui_at_colour), Err(Refusal::Mismatch));
        assert_eq!(check(|i| i.ui = None), Ok(()));
        Ok(())
    }

    #[test]
    fn a_later_frame_must_fit() {
        let shape = Shape::new(&inputs(), GPU).unwrap();
        let check = |change: fn(&mut Inputs)| {
            let mut i = inputs();
            change(&mut i);
            shape.check(&i)
        };
        assert_eq!(
            check(|i| i.colour.format = RGBA16_FLOAT),
            Err(Refusal::Mismatch)
        );
        assert_eq!(check(|i| i.depth.width = 1280), Err(Refusal::Mismatch));
        assert_eq!(check(|i| i.depth.height = 720), Err(Refusal::Mismatch));
        assert_eq!(check(|i| i.motion.width = 1280), Err(Refusal::Mismatch));
        assert_eq!(check(|i| i.colour.width = 1280), Err(Refusal::Mismatch));
        assert_eq!(check(|i| i.colour.height = 720), Err(Refusal::Mismatch));
        assert_eq!(check(|i| i.output.width = 1280), Err(Refusal::Mismatch));
        assert_eq!(check(|i| i.output.height = 720), Err(Refusal::Mismatch));
        assert_eq!(check(|i| i.motion.height = 720), Err(Refusal::Mismatch));
        assert_eq!(
            check(|i| i.motion.format = RG32_FLOAT),
            Err(Refusal::Mismatch)
        );
        assert_eq!(
            check(|i| i.output.format = BGRA8_UNORM),
            Err(Refusal::Mismatch)
        );
        assert_eq!(check(|i| i.colour.plain = false), Err(Refusal::Mismatch));
        assert_eq!(
            check(|i| i.ui = Some(texture(R32_FLOAT))),
            Err(Refusal::Mismatch)
        );
        assert_eq!(
            check(|i| i.ui = Some(Texture {
                width: 1280,
                ..texture(RGBA8_UNORM)
            })),
            Err(Refusal::Mismatch)
        );
        // A UI layer may come, go and change format.
        assert_eq!(
            check(|i| i.ui = Some(texture(RGBA8_UNORM_SRGB))),
            Err(Refusal::Mismatch)
        );
        assert_eq!(check(|i| i.ui = Some(texture(BGRA8_UNORM))), Ok(()));
        assert_eq!(check(|i| i.ui = Some(texture(RGBA16_FLOAT))), Ok(()));
    }

    #[test]
    fn planes_hold_every_phase() {
        let shape = Shape::new(&inputs(), GPU).unwrap();
        let plane = 1920 * 1080 * 4;
        assert_eq!(
            shape.plane_sizes(),
            [7 * plane, 7 * plane, 3 * plane, 2 * plane]
        );
    }

    #[test]
    fn threads_cover_every_pixel_in_whole_groups() {
        let mut i = inputs();
        for t in [&mut i.colour, &mut i.depth, &mut i.motion, &mut i.output] {
            t.width = 646;
            t.height = 363;
        }
        assert_eq!(Shape::new(&i, GPU).unwrap().threads(), (648, 368));
        assert_eq!(Shape::new(&inputs(), GPU).unwrap().threads(), (1920, 1080));
    }

    #[test]
    fn args_are_laid_out_as_the_kernels_read_them() {
        let shape = Shape::new(&inputs(), GPU).unwrap();
        let args = shape.args(
            &[0.25, 0.5],
            (2.0, -1.0),
            (0.25, -0.5),
            true,
            true,
            &plan(true, 1),
        );
        assert_eq!(
            args,
            [
                0.25f32.to_bits(),
                0.5f32.to_bits(),
                0,
                2,
                1920,
                1080,
                DEPTH_TOLERANCE.to_bits(),
                1.0f32.to_bits(),
                2.0f32.to_bits(),
                (-1.0f32).to_bits(),
                1,
                1,
                1920,
                1080,
                (-0.25f32).to_bits(),
                0.5f32.to_bits(),
                1920,
                1080,
                1,
                0
            ]
        );
        let plain = shape.args(
            &[0.5; 4],
            (1.0, 1.0),
            (0.0, 0.0),
            false,
            false,
            &plan(false, 0),
        );
        assert_eq!(plain[3], 3);
        assert_eq!(plain[10..12], [0, 0]);
        assert_eq!(plain[19], 0);
        let step = |ui_step| {
            let plan = Generate {
                ui_step,
                ..plan(false, 0)
            };
            shape.args(&[0.5], (1.0, 1.0), (0.0, 0.0), false, true, &plan)[19]
        };
        assert_eq!(
            [UiStep::Afresh, UiStep::Follows, UiStep::Again].map(step),
            [0, 1, 2]
        );
        let small = Shape::new(&rendered(1280, 720), GPU).unwrap();
        let args = small.args(
            &[0.5],
            (2.0, -1.0),
            (0.0, 0.0),
            false,
            false,
            &plan(false, 0),
        );
        assert_eq!(args[4..6], [1920, 1080]);
        assert_eq!(args[12..14], [1280, 720]);
        // Vectors in render pixels grow to the colour's: 1920 / 1280 = 1.5.
        assert_eq!(args[8..10], [3.0f32.to_bits(), (-1.5f32).to_bits()]);
        let wide = Shape::new(&rendered(1280, 540), GPU).unwrap();
        let args = wide.args(
            &[0.5],
            (1.0, 1.0),
            (0.0, 0.0),
            false,
            false,
            &plan(false, 0),
        );
        assert_eq!(args[8..10], [1.5f32.to_bits(), 2.0f32.to_bits()]);
    }

    #[test]
    fn the_kernels_read_where_the_samples_were_taken() {
        let shape = Shape::new(&rendered(1280, 720), GPU).unwrap();
        let jitter = |offset| {
            let args = shape.args(&[0.5], (1.0, 1.0), offset, false, false, &plan(false, 0));
            (f32::from_bits(args[14]), f32::from_bits(args[15]))
        };
        // MetalFX's offset for a frame whose samples sit right of and above
        // their pixels' centres, as D3DMetal sets it.
        assert_eq!(jitter((-0.0625, 0.1875)), (0.0625, -0.1875));
        // Held within a render pixel either way, after the sign.
        assert_eq!(jitter((2.0, -3.0)), (-MAX_JITTER, MAX_JITTER));
        assert_eq!(jitter((f32::NAN, -f32::NAN)), (0.0, 0.0));
    }
}

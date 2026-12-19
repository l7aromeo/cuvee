//! What a generator is made for: its inputs' size and formats.

use super::{ARGS_WORDS, DEPTH_TOLERANCE, GROUP, Input, MAX_PHASES, Refusal, Unsupported, format};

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
}

/// The size and formats a generator is made for, from its first frame.
/// Its own textures have the same formats, since a copy needs them equal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub width: u32,
    pub height: u32,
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
        let too_large = |_| Refusal::Unsupported(Unsupported::TooLarge);
        let shape = Self {
            width: u32::try_from(first.colour.width).map_err(too_large)?,
            height: u32::try_from(first.colour.height).map_err(too_large)?,
            colour: first.colour.format,
            depth: first.depth.format,
            motion: first.motion.format,
            output: first.output.format,
        };
        shape.check(first)?;
        Ok(shape)
    }

    /// Whether a frame's inputs fit this shape: every texture the same size
    /// and the inputs and output the same formats. A UI layer may come and
    /// go and change format: the kernels only read it.
    pub fn check(&self, inputs: &Inputs) -> Result<(), Refusal> {
        let fits = |texture: &Texture, format: Option<u64>| {
            texture.plain
                && texture.width == u64::from(self.width)
                && texture.height == u64::from(self.height)
                && format.is_none_or(|f| texture.format == f)
        };
        let ui = inputs
            .ui
            .as_ref()
            .is_none_or(|ui| fits(ui, None) && format::ui(ui.format));
        if fits(&inputs.colour, Some(self.colour))
            && fits(&inputs.depth, Some(self.depth))
            && fits(&inputs.motion, Some(self.motion))
            && fits(&inputs.output, Some(self.output))
            && ui
        {
            Ok(())
        } else {
            Err(Refusal::Mismatch)
        }
    }

    /// Whether the game's depth is a depth format, which the `read_depth`
    /// pass reads into the generator's own R32Float texture before the
    /// others; R32Float depth they read where it is.
    pub fn reads_depth(&self) -> bool {
        format::depth_format(self.depth)
    }

    /// Bytes of each plane buffer: the nearest depth landing on each pixel
    /// (two planes per phase), the source index that won (as many), and the
    /// resolved depth (one plane per phase).
    pub fn plane_sizes(&self) -> [u64; 3] {
        /// Bytes per pixel of one plane of 32-bit values.
        const PLANE: u64 = 4;
        let plane = u64::from(self.width) * u64::from(self.height) * PLANE;
        let phases = MAX_PHASES as u64;
        [2 * phases * plane, 2 * phases * plane, phases * plane]
    }

    /// Threads each kernel is dispatched with, in x and y: one per pixel,
    /// rounded up to whole groups, which the kernels' bounds check trims.
    pub fn threads(&self) -> (u32, u32) {
        (
            self.width.div_ceil(GROUP) * GROUP,
            self.height.div_ceil(GROUP) * GROUP,
        )
    }

    /// The kernels' `Args` for one generate: the phases, how many there are,
    /// the size, the depth tolerance, the motion vector scale and whether
    /// depth is inverted. The rest is padding.
    pub fn args(
        &self,
        t: &[f32],
        motion_scale: (f32, f32),
        depth_inverted: bool,
        ui_composited: bool,
    ) -> [u32; ARGS_WORDS] {
        let phase = |i: usize| t.get(i).copied().unwrap_or(0.0).to_bits();
        // A schedule takes at most MAX_PHASES, so the count fits.
        let count = u32::try_from(t.len().min(MAX_PHASES)).unwrap_or(0);
        [
            phase(0),
            phase(1),
            phase(2),
            count,
            self.width,
            self.height,
            DEPTH_TOLERANCE.to_bits(),
            0,
            motion_scale.0.to_bits(),
            motion_scale.1.to_bits(),
            u32::from(depth_inverted),
            u32::from(ui_composited),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mfg::format::*;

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
                colour: RGBA8_UNORM,
                depth: R32_FLOAT,
                motion: RG16_FLOAT,
                output: RGBA8_UNORM,
            }
        );
        assert_eq!(shape.check(&inputs()), Ok(()));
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
    fn a_first_frame_of_mixed_sizes_is_a_mismatch() {
        let mut i = inputs();
        i.depth.width = 960;
        assert_eq!(Shape::new(&i, GPU), Err(Refusal::Mismatch));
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
        assert_eq!(shape.plane_sizes(), [6 * plane, 6 * plane, 3 * plane]);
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
        let args = shape.args(&[0.25, 0.5], (2.0, -1.0), true, true);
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
                0,
                2.0f32.to_bits(),
                (-1.0f32).to_bits(),
                1,
                1
            ]
        );
        let plain = shape.args(&[0.5; 4], (1.0, 1.0), false, false);
        assert_eq!(plain[3], 3);
        assert_eq!(plain[10..], [0, 0]);
    }
}

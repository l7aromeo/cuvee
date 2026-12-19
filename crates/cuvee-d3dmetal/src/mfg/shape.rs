//! What a generator is made for: its inputs' size and formats.

use super::{ARGS_WORDS, DEPTH_TOLERANCE, GROUP, MAX_PHASES, Refusal, format};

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
    /// The shape of a generator for `first`, or why there can be none.
    pub fn new(first: &Inputs) -> Result<Self, Refusal> {
        let takes = |texture: &Texture, of: fn(u64) -> bool| texture.plain && of(texture.format);
        let ui = first.ui.as_ref().is_none_or(|ui| takes(ui, format::ui));
        if !(takes(&first.colour, format::colour)
            && takes(&first.depth, format::depth)
            && takes(&first.motion, format::motion)
            && takes(&first.output, format::colour)
            && ui)
        {
            return Err(Refusal::Unsupported);
        }
        let shape = Self {
            width: u32::try_from(first.colour.width).map_err(|_| Refusal::Unsupported)?,
            height: u32::try_from(first.colour.height).map_err(|_| Refusal::Unsupported)?,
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
        let shape = Shape::new(&inputs()).unwrap();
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
        assert!(!Shape::new(&i)?.reads_depth());
        i.depth.format = format::DEPTH32_FLOAT_STENCIL8;
        let shape = Shape::new(&i)?;
        assert!(shape.reads_depth());
        assert_eq!(shape.depth, format::DEPTH32_FLOAT_STENCIL8);
        Ok(())
    }

    #[test]
    fn unsupported_inputs_are_refused_for_good() {
        let refused = |change: fn(&mut Inputs)| {
            let mut i = inputs();
            change(&mut i);
            Shape::new(&i)
        };
        assert_eq!(
            refused(|i| i.colour.format = RGBA8_UNORM_SRGB),
            Err(Refusal::Unsupported)
        );
        assert_eq!(
            refused(|i| i.depth.format = RG16_FLOAT),
            Err(Refusal::Unsupported)
        );
        assert_eq!(
            refused(|i| i.motion.format = R32_FLOAT),
            Err(Refusal::Unsupported)
        );
        assert_eq!(
            refused(|i| i.output.format = RGBA8_UNORM_SRGB),
            Err(Refusal::Unsupported)
        );
        assert_eq!(
            refused(|i| i.ui = Some(texture(R32_FLOAT))),
            Err(Refusal::Unsupported)
        );
        assert_eq!(
            refused(|i| i.colour.plain = false),
            Err(Refusal::Unsupported)
        );
        assert_eq!(
            refused(|i| i.depth.plain = false),
            Err(Refusal::Unsupported)
        );
        assert_eq!(
            refused(|i| i.motion.plain = false),
            Err(Refusal::Unsupported)
        );
        assert_eq!(
            refused(|i| i.output.plain = false),
            Err(Refusal::Unsupported)
        );
        assert_eq!(
            refused(|i| i.ui = Some(Texture {
                plain: false,
                ..texture(RGBA8_UNORM)
            })),
            Err(Refusal::Unsupported)
        );
        assert_eq!(
            refused(|i| i.colour.width = u64::from(u32::MAX) + 1),
            Err(Refusal::Unsupported)
        );
        assert_eq!(
            refused(|i| i.colour.height = u64::from(u32::MAX) + 1),
            Err(Refusal::Unsupported)
        );
    }

    #[test]
    fn a_first_frame_of_mixed_sizes_is_a_mismatch() {
        let mut i = inputs();
        i.depth.width = 960;
        assert_eq!(Shape::new(&i), Err(Refusal::Mismatch));
    }

    #[test]
    fn a_later_frame_must_fit() {
        let shape = Shape::new(&inputs()).unwrap();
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
        assert_eq!(check(|i| i.ui = Some(texture(RGBA8_UNORM_SRGB))), Ok(()));
        assert_eq!(check(|i| i.ui = Some(texture(RGBA16_FLOAT))), Ok(()));
    }

    #[test]
    fn planes_hold_every_phase() {
        let shape = Shape::new(&inputs()).unwrap();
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
        assert_eq!(Shape::new(&i).unwrap().threads(), (648, 368));
        assert_eq!(Shape::new(&inputs()).unwrap().threads(), (1920, 1080));
    }

    #[test]
    fn args_are_laid_out_as_the_kernels_read_them() {
        let shape = Shape::new(&inputs()).unwrap();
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

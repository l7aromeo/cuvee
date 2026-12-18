//! What Cuvee's frame generator records, decided before any D3D12 call.
//!
//! The generator makes every generated phase between two real frames in
//! one set of passes ([`crate::dxil::Pass`]). It records into the game's
//! command list and never submits, waits or creates a queue. It reads the
//! game's textures only by copying them into textures of its own, which
//! alternate between two slots: one holds the newest real frame, the other
//! the previous one.
//!
//! [`Schedule`] keeps that state. `cuvee-ngx-shim` asks it what to record
//! and records exactly that.

use crate::dxgi::{self, Family};
use crate::dxil::Pass;

/// Most phases one generate makes: 4x's 1/4, 1/2 and 3/4.
pub const MAX_PHASES: usize = 3;
/// Threads per group in each direction (`numthreads` in `interp.hlsl`).
pub const GROUP: u32 = 8;
/// Relative depth gap under which two candidates are the same surface:
/// smaller splits one surface where its depth is noisy, larger merges a
/// near object into what is behind it.
pub const DEPTH_TOLERANCE: f32 = 0.002;
/// Descriptors per set: the SRVs t0 to t7, then the UAVs u0 to u2.
pub const SET_SIZE: u32 = 11;
/// Descriptor sets: set s reads slot s as the newest frame.
pub const SETS: u32 = 2;
/// Root parameter of the first root UAV, u3: 0 is the constants, 1 the table.
pub const FIRST_ROOT_UAV: u32 = 2;
/// Root UAVs u3 to u10, in order.
pub const ROOT_UAVS: usize = 8;
/// 32-bit root constants `interp.hlsl`'s `Args` holds.
pub const ROOT_CONSTANTS: usize = 12;
/// Timestamps per generate: before its work and after it.
pub const STAMPS_PER_FRAME: u32 = 2;
/// How many generates back [`gpu_ms`] reads: two, so that one has normally
/// finished on the GPU without the caller waiting.
pub const GPU_LAG: u64 = 2;
/// Generates' timestamps kept. A slot is written again this many generates
/// later, so fewer than this many may be in flight.
pub const GPU_RING: u64 = 4;

/// What a texture is, as far as the generator cares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Texture {
    /// One 2D texture with one mip and one sample, which a copy needs on both sides.
    pub plain: bool,
    pub width: u64,
    pub height: u32,
    pub format: i32,
}

/// Why the generator refuses a call. Nothing is recorded when it does, so
/// the caller can hand that frame to another generator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Inputs the generator cannot handle at all: a format, several mips or
    /// samples. The caller should not try again with the same inputs.
    Unsupported,
    /// Inputs that do not match what the generator was made for, or a call
    /// out of order.
    InvalidArgument,
}

/// One real frame's inputs, described.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inputs {
    pub colour: Texture,
    pub depth: Texture,
    pub motion: Texture,
    /// A UI layer laid over every phase, if the game gives one.
    pub ui: Option<Texture>,
}

/// The size and families a generator is made for, from its first frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub width: u32,
    pub height: u32,
    pub colour: Family,
    pub depth: Family,
    pub motion: Family,
    pub ui: Option<Family>,
}

impl Shape {
    /// The shape of a generator for `first`, or why there can be none.
    pub fn new(first: &Inputs) -> Result<Self, Refusal> {
        let family = |texture: &Texture, of: fn(i32) -> Option<Family>| {
            if texture.plain {
                of(texture.format)
            } else {
                None
            }
        };
        let colour = family(&first.colour, dxgi::colour).ok_or(Refusal::Unsupported)?;
        let depth = family(&first.depth, dxgi::depth).ok_or(Refusal::Unsupported)?;
        let motion = family(&first.motion, dxgi::motion).ok_or(Refusal::Unsupported)?;
        let ui = match &first.ui {
            Some(ui) => Some(family(ui, dxgi::colour).ok_or(Refusal::Unsupported)?),
            None => None,
        };
        let width = u32::try_from(first.colour.width).map_err(|_| Refusal::Unsupported)?;
        let shape = Self {
            width,
            height: first.colour.height,
            colour,
            depth,
            motion,
            ui,
        };
        shape.check(first)?;
        Ok(shape)
    }

    /// Whether a frame's inputs fit this shape: the same size, and formats
    /// of the same families. A generator made without a UI layer takes none.
    pub fn check(&self, inputs: &Inputs) -> Result<(), Refusal> {
        let fits = |texture: &Texture, family: &Family, of: fn(i32) -> Option<Family>| {
            texture.plain
                && texture.width == u64::from(self.width)
                && texture.height == self.height
                && of(texture.format).is_some_and(|f| f.typeless == family.typeless)
        };
        let ui = match (&inputs.ui, &self.ui) {
            (None, _) => true,
            (Some(ui), Some(family)) => fits(ui, family, dxgi::colour),
            (Some(_), None) => false,
        };
        if fits(&inputs.colour, &self.colour, dxgi::colour)
            && fits(&inputs.depth, &self.depth, dxgi::depth)
            && fits(&inputs.motion, &self.motion, dxgi::motion)
            && ui
        {
            Ok(())
        } else {
            Err(Refusal::InvalidArgument)
        }
    }

    /// Whether `output` can take a phase: the colour's size and family.
    pub fn check_output(&self, output: &Texture) -> Result<(), Refusal> {
        let fits = output.plain
            && output.width == u64::from(self.width)
            && output.height == self.height
            && dxgi::colour(output.format).is_some_and(|f| f.typeless == self.colour.typeless);
        if fits {
            Ok(())
        } else {
            Err(Refusal::InvalidArgument)
        }
    }

    /// Bytes of each root UAV, u3 to u10: the nearest depth landing on each
    /// pixel (two planes per phase), the source index that won (as many),
    /// the resolved depth (one plane per phase), a confidence plane, a
    /// colour gap per phase, 16 bytes per 8x8 tile, a counter, and two
    /// quarter-resolution luma planes.
    pub fn root_uav_sizes(&self) -> [u64; ROOT_UAVS] {
        /// Bytes per pixel of one plane of 32-bit values.
        const PLANE: u64 = 4;
        /// Bytes per 8x8 tile's record.
        const TILE_RECORD: u64 = 16;
        /// Bytes of the counter buffer.
        const COUNTER: u64 = 256;
        /// Downscale of the luma planes.
        const QUARTER: u64 = 4;
        let (w, h) = (u64::from(self.width), u64::from(self.height));
        let plane = w * h * PLANE;
        let tiles = w.div_ceil(u64::from(GROUP)) * h.div_ceil(u64::from(GROUP)) * TILE_RECORD;
        let luma = 2 * w.div_ceil(QUARTER) * h.div_ceil(QUARTER) * PLANE;
        let phases = MAX_PHASES as u64;
        [
            2 * phases * plane,
            2 * phases * plane,
            phases * plane,
            plane,
            phases * plane,
            tiles,
            COUNTER,
            luma,
        ]
    }

    /// Thread groups each pass dispatches, in x and y.
    pub fn groups(&self) -> (u32, u32) {
        (self.width.div_ceil(GROUP), self.height.div_ceil(GROUP))
    }

    /// `interp.hlsl`'s `Args` for one generate: the phases, how many there
    /// are, the size, the depth tolerance, no confidence phase, the motion
    /// vector scale and whether depth is inverted.
    pub fn constants(
        &self,
        t: &[f32],
        motion_scale: (f32, f32),
        depth_inverted: bool,
    ) -> [u32; ROOT_CONSTANTS] {
        let phase = |i: usize| t.get(i).copied().unwrap_or(0.0).to_bits();
        // u32::try_from cannot fail: a schedule takes at most MAX_PHASES.
        let count = u32::try_from(t.len()).unwrap_or(0);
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
            0,
        ]
    }
}

/// What one generate records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Generate {
    /// The slot this frame's copies go to; the other holds the previous frame.
    pub slot: usize,
    /// The first of this generate's two timestamp queries.
    pub stamp: u32,
    /// Whether to copy the UI layer.
    pub ui: bool,
    /// The passes to run, in order. None when there is no previous real
    /// frame: every phase is then a copy of this one.
    pub passes: Option<Vec<Pass>>,
}

/// The generator's state between calls.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schedule {
    has_inputs: bool,
    /// The slot the next frame's copies go to.
    slot: usize,
    has_previous: bool,
    /// Whether the depth and index planes have been emptied once.
    cleared: bool,
    /// Phases the last generate made.
    last_count: usize,
    /// Generates so far.
    generated: u64,
}

impl Schedule {
    /// Notes that a frame's inputs were taken.
    pub fn set_inputs(&mut self) {
        self.has_inputs = true;
    }

    /// What to record for `count` phases, given whether this frame has a UI
    /// layer, and the state after it.
    pub fn generate(&mut self, count: usize, ui: bool) -> Result<Generate, Refusal> {
        if !self.has_inputs || count == 0 || count > MAX_PHASES {
            return Err(Refusal::InvalidArgument);
        }
        let passes = self.has_previous.then(|| {
            let first = if self.cleared { 1 } else { 0 };
            let last = if ui {
                Pass::ALL.len()
            } else {
                Pass::ALL.len() - 1
            };
            Pass::ALL[first..last].to_vec()
        });
        let generate = Generate {
            slot: self.slot,
            stamp: stamp_slot(self.generated),
            ui,
            passes,
        };
        self.cleared |= generate.passes.is_some();
        self.generated += 1;
        self.has_previous = true;
        self.last_count = count;
        self.slot ^= 1;
        Ok(generate)
    }

    /// Whether the last generate made phase `phase`.
    pub fn check_phase(&self, phase: usize) -> Result<(), Refusal> {
        if phase < self.last_count {
            Ok(())
        } else {
            Err(Refusal::InvalidArgument)
        }
    }

    /// Forgets the previous real frame (`DLSSG.Reset`): the next generate
    /// starts over.
    pub fn reset(&mut self) {
        self.has_previous = false;
    }

    /// The first timestamp query of the generate [`GPU_LAG`] calls back, or
    /// None when there has been none.
    pub fn lagged_stamp(&self) -> Option<u32> {
        self.generated.checked_sub(GPU_LAG + 1).map(stamp_slot)
    }
}

/// The first of the two timestamp queries of generate number `n`.
fn stamp_slot(n: u64) -> u32 {
    // The ring is GPU_RING frames, so the remainder fits.
    u32::try_from(n % GPU_RING).unwrap_or(0) * STAMPS_PER_FRAME
}

/// Milliseconds between two GPU timestamps at `frequency` ticks a second,
/// or None while that work has not run: the readback holds zeros until it
/// has, and only the first stamp while it runs.
pub fn gpu_ms(start: u64, end: u64, frequency: u64) -> Option<f32> {
    /// Milliseconds a second.
    const MS: f64 = 1000.0;
    if start == 0 || end <= start || frequency == 0 {
        return None;
    }
    // Rounded to f32 last, as the time is reported.
    #[allow(clippy::cast_precision_loss)]
    let ms = (end - start) as f64 * MS / frequency as f64;
    #[allow(clippy::cast_possible_truncation)]
    Some(ms as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dxgi::format::*;

    const W: u32 = 1920;
    const H: u32 = 1080;

    fn texture(format: i32) -> Texture {
        Texture {
            plain: true,
            width: u64::from(W),
            height: H,
            format,
        }
    }

    fn inputs() -> Inputs {
        Inputs {
            colour: texture(R8G8B8A8_UNORM),
            depth: texture(R32_FLOAT),
            motion: texture(R16G16_FLOAT),
            ui: Some(texture(R8G8B8A8_UNORM)),
        }
    }

    fn shape() -> Shape {
        Shape::new(&inputs()).unwrap()
    }

    #[test]
    fn a_shape_takes_its_first_frame() {
        let s = shape();
        assert_eq!((s.width, s.height), (W, H));
        assert_eq!(s.colour, dxgi::colour(R8G8B8A8_UNORM).unwrap());
        assert_eq!(s.depth, dxgi::depth(R32_FLOAT).unwrap());
        assert_eq!(s.motion, dxgi::motion(R16G16_FLOAT).unwrap());
        assert_eq!(s.ui, dxgi::colour(R8G8B8A8_UNORM));
        let without = Shape::new(&Inputs {
            ui: None,
            ..inputs()
        })
        .unwrap();
        assert_eq!(without.ui, None);
    }

    #[test]
    fn an_unknown_format_is_unsupported() {
        let bad = texture(R32_FLOAT);
        for first in [
            Inputs {
                colour: bad,
                ..inputs()
            },
            Inputs {
                depth: texture(R16G16_FLOAT),
                ..inputs()
            },
            Inputs {
                motion: bad,
                ..inputs()
            },
            Inputs {
                ui: Some(bad),
                ..inputs()
            },
        ] {
            assert_eq!(Shape::new(&first), Err(Refusal::Unsupported), "{first:?}");
        }
    }

    #[test]
    fn a_texture_that_is_not_plain_is_unsupported() {
        let layered = Texture {
            plain: false,
            ..texture(R8G8B8A8_UNORM)
        };
        for first in [
            Inputs {
                colour: layered,
                ..inputs()
            },
            Inputs {
                depth: Texture {
                    plain: false,
                    ..texture(R32_FLOAT)
                },
                ..inputs()
            },
            Inputs {
                motion: Texture {
                    plain: false,
                    ..texture(R16G16_FLOAT)
                },
                ..inputs()
            },
            Inputs {
                ui: Some(layered),
                ..inputs()
            },
        ] {
            assert_eq!(Shape::new(&first), Err(Refusal::Unsupported), "{first:?}");
        }
    }

    #[test]
    fn a_first_frame_of_mixed_sizes_is_refused() {
        let small = Texture {
            height: H / 2,
            ..texture(R32_FLOAT)
        };
        assert_eq!(
            Shape::new(&Inputs {
                depth: small,
                ..inputs()
            }),
            Err(Refusal::InvalidArgument)
        );
    }

    #[test]
    fn a_width_past_u32_is_unsupported() {
        let wide = |format| Texture {
            width: u64::from(u32::MAX) + 1,
            ..texture(format)
        };
        let first = Inputs {
            colour: wide(R8G8B8A8_UNORM),
            depth: wide(R32_FLOAT),
            motion: wide(R16G16_FLOAT),
            ui: None,
        };
        assert_eq!(Shape::new(&first), Err(Refusal::Unsupported));
    }

    #[test]
    fn later_frames_must_fit_the_shape() {
        let s = shape();
        assert_eq!(s.check(&inputs()), Ok(()));
        // Another member of a family fits; the copy is between typeless textures.
        assert_eq!(
            s.check(&Inputs {
                colour: texture(R8G8B8A8_UNORM_SRGB),
                ..inputs()
            }),
            Ok(())
        );
        assert_eq!(
            s.check(&Inputs {
                ui: None,
                ..inputs()
            }),
            Ok(())
        );
        let refused = [
            Inputs {
                colour: texture(B8G8R8A8_UNORM),
                ..inputs()
            },
            Inputs {
                depth: texture(D24_UNORM_S8_UINT),
                ..inputs()
            },
            Inputs {
                motion: texture(R32G32_FLOAT),
                ..inputs()
            },
            Inputs {
                ui: Some(texture(R16G16B16A16_FLOAT)),
                ..inputs()
            },
            Inputs {
                colour: Texture {
                    width: u64::from(W) + 1,
                    ..texture(R8G8B8A8_UNORM)
                },
                ..inputs()
            },
            Inputs {
                depth: Texture {
                    height: H + 1,
                    ..texture(R32_FLOAT)
                },
                ..inputs()
            },
            Inputs {
                motion: Texture {
                    plain: false,
                    ..texture(R16G16_FLOAT)
                },
                ..inputs()
            },
            Inputs {
                colour: texture(R32_FLOAT),
                ..inputs()
            },
        ];
        for later in refused {
            assert_eq!(s.check(&later), Err(Refusal::InvalidArgument), "{later:?}");
        }
        // Made without a UI layer, it takes none later.
        let without = Shape::new(&Inputs {
            ui: None,
            ..inputs()
        })
        .unwrap();
        assert_eq!(without.check(&inputs()), Err(Refusal::InvalidArgument));
    }

    #[test]
    fn an_output_must_be_the_colour_size_and_family() {
        let s = shape();
        assert_eq!(s.check_output(&texture(R8G8B8A8_UNORM_SRGB)), Ok(()));
        for output in [
            texture(B8G8R8A8_UNORM),
            texture(R32_FLOAT),
            Texture {
                width: 1,
                ..texture(R8G8B8A8_UNORM)
            },
            Texture {
                height: 1,
                ..texture(R8G8B8A8_UNORM)
            },
            Texture {
                plain: false,
                ..texture(R8G8B8A8_UNORM)
            },
        ] {
            assert_eq!(
                s.check_output(&output),
                Err(Refusal::InvalidArgument),
                "{output:?}"
            );
        }
    }

    #[test]
    fn root_uav_sizes_at_1080p() {
        let plane = 1920 * 1080 * 4;
        // 240 x 135 tiles of 16 bytes; 480 x 270 quarter pixels, two planes.
        assert_eq!(
            shape().root_uav_sizes(),
            [
                6 * plane,
                6 * plane,
                3 * plane,
                plane,
                3 * plane,
                240 * 135 * 16,
                256,
                2 * 480 * 270 * 4
            ]
        );
    }

    #[test]
    fn sizes_round_partial_tiles_up() {
        let odd = Shape {
            width: 9,
            height: 5,
            ..shape()
        };
        assert_eq!(odd.groups(), (2, 1));
        let sizes = odd.root_uav_sizes();
        assert_eq!(sizes[5], 2 * 16);
        assert_eq!(sizes[7], 2 * 3 * 2 * 4);
        assert_eq!(shape().groups(), (240, 135));
    }

    #[test]
    fn constants_are_interp_args() {
        let c = shape().constants(&[0.25, 0.5, 0.75], (1.5, -2.0), true);
        assert_eq!(
            c,
            [
                0.25f32.to_bits(),
                0.5f32.to_bits(),
                0.75f32.to_bits(),
                3,
                W,
                H,
                0.002f32.to_bits(),
                0,
                1.5f32.to_bits(),
                (-2.0f32).to_bits(),
                1,
                0
            ]
        );
        let one = shape().constants(&[0.5], (1.0, 1.0), false);
        assert_eq!(&one[..4], &[0.5f32.to_bits(), 0, 0, 1]);
        assert_eq!(one[10], 0);
    }

    fn ready() -> Schedule {
        let mut s = Schedule::default();
        s.set_inputs();
        s
    }

    #[test]
    fn a_generate_needs_inputs_and_one_to_three_phases() {
        assert_eq!(
            Schedule::default().generate(1, false),
            Err(Refusal::InvalidArgument)
        );
        assert_eq!(ready().generate(0, false), Err(Refusal::InvalidArgument));
        assert_eq!(ready().generate(4, false), Err(Refusal::InvalidArgument));
        assert!(ready().generate(3, false).is_ok());
    }

    #[test]
    fn a_refused_generate_changes_nothing() {
        let mut s = ready();
        let before = s.clone();
        assert!(s.generate(4, true).is_err());
        assert_eq!(s, before);
    }

    #[test]
    fn the_first_frame_copies_then_passes_run() {
        let mut s = ready();
        let first = s.generate(3, true).unwrap();
        assert_eq!(
            first,
            Generate {
                slot: 0,
                stamp: 0,
                ui: true,
                passes: None
            }
        );
        // The second runs every pass, clear included.
        let second = s.generate(3, true).unwrap();
        assert_eq!(second.slot, 1);
        assert_eq!(second.stamp, 2);
        assert_eq!(second.passes, Some(Pass::ALL.to_vec()));
        // After it, the resolve keeps the planes empty: no clear.
        let third = s.generate(3, true).unwrap();
        assert_eq!(third.slot, 0);
        assert_eq!(third.passes, Some(Pass::ALL[1..].to_vec()));
    }

    #[test]
    fn without_a_ui_layer_composite_is_skipped() {
        let mut s = ready();
        s.generate(2, false).unwrap();
        let g = s.generate(2, false).unwrap();
        assert!(!g.ui);
        assert_eq!(g.passes, Some(Pass::ALL[..5].to_vec()));
    }

    #[test]
    fn a_reset_starts_over_but_keeps_the_planes_clear() {
        let mut s = ready();
        s.generate(3, false).unwrap();
        s.generate(3, false).unwrap();
        s.reset();
        assert_eq!(s.generate(3, false).unwrap().passes, None);
        assert_eq!(
            s.generate(3, false).unwrap().passes,
            Some(Pass::ALL[1..5].to_vec())
        );
    }

    #[test]
    fn copy_out_takes_only_phases_the_last_generate_made() {
        let mut s = ready();
        assert_eq!(s.check_phase(0), Err(Refusal::InvalidArgument));
        s.generate(2, false).unwrap();
        assert_eq!(s.check_phase(1), Ok(()));
        assert_eq!(s.check_phase(2), Err(Refusal::InvalidArgument));
        s.generate(3, false).unwrap();
        assert_eq!(s.check_phase(2), Ok(()));
    }

    #[test]
    fn stamps_cycle_through_the_ring() {
        let mut s = ready();
        let stamps: Vec<u32> = (0..6)
            .map(|_| s.generate(1, false).unwrap().stamp)
            .collect();
        assert_eq!(stamps, [0, 2, 4, 6, 0, 2]);
    }

    #[test]
    fn the_lagged_stamp_is_two_generates_back() {
        let mut s = ready();
        for _ in 0..GPU_LAG {
            s.generate(1, false).unwrap();
        }
        assert_eq!(s.lagged_stamp(), None);
        s.generate(1, false).unwrap();
        assert_eq!(s.lagged_stamp(), Some(0));
        for _ in 0..4 {
            s.generate(1, false).unwrap();
        }
        // Seven generates: the fifth (number 4) wraps to slot 0.
        assert_eq!(s.lagged_stamp(), Some(0));
        s.generate(1, false).unwrap();
        assert_eq!(s.lagged_stamp(), Some(2));
    }

    #[test]
    fn gpu_time_waits_for_both_stamps() {
        assert_eq!(gpu_ms(0, 0, 24_000_000), None);
        assert_eq!(gpu_ms(1000, 0, 24_000_000), None);
        assert_eq!(gpu_ms(1000, 1000, 24_000_000), None);
        assert_eq!(gpu_ms(1000, 1000 + 24_000, 24_000_000), Some(1.0));
        assert_eq!(gpu_ms(0, 24_000, 24_000_000), None);
    }

    #[test]
    fn gpu_time_needs_a_frequency() {
        assert_eq!(gpu_ms(1000, 2000, 0), None);
    }
}

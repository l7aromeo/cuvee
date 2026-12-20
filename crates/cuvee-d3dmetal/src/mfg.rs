//! Multi frame generation: the frames between two real ones that D3DMetal
//! cannot make.
//!
//! D3DMetal makes DLSS frame generation's frames with MetalFX's frame
//! interpolator, one encode per generated frame, and presents what the
//! interpolator writes. MetalFX makes only the midpoint, so 3x and 4x come
//! out as the midpoint and near-copies of the real frame. In their place
//! the library runs Cuvee's own generator, Metal compute kernels
//! (`shaders/interp.metal`), on the same inputs and writes the
//! interpolator's output; 2x stays MetalFX's.
//!
//! The generator makes every phase between two real frames in one set of
//! kernels ([`Pass`]), from copies of the previous frame's inputs it keeps
//! and the newest frame's. [`Shape`] says what inputs it takes and
//! [`Schedule`] what each call encodes; [`layer`] routes each of D3DMetal's
//! encodes and keeps the generators' lifetimes. Everything here is safe
//! code on values; `cuvee-d3dmetal-shim` makes the Metal calls.

pub mod format;
pub mod layer;
#[cfg(any(test, feature = "testing"))]
pub mod model;
pub mod ngx;
#[cfg(any(test, feature = "testing"))]
pub mod scenes;
mod schedule;
mod shape;
pub mod trace;

pub use schedule::{Generate, Schedule, UiStep};
pub use shape::{Gpu, Inputs, Shape, Texture};

/// The generator's kernels, built from `shaders/interp.metal` by `just
/// mfg-shaders` and checked against it by `just check-mfg-shaders`, so that
/// no game waits for a compile.
pub const KERNELS: &[u8] = include_bytes!("../shaders/interp.metallib");

/// Most phases the kernels make in one run: 4x's 1/4, 1/2 and 3/4.
pub const MAX_PHASES: usize = 3;
/// Most phases one generate makes: a refilled 4x batch's fifths, the
/// fourth in a run of its own ([`Generate::again`]).
pub const MOST_PHASES: usize = MAX_PHASES + 1;
/// Most runs of the kernels one generate takes.
pub const MOST_RUNS: usize = MOST_PHASES.div_ceil(MAX_PHASES);
/// Threads per group in each direction the kernels are dispatched with; the
/// footprint pass lists a group's bare pixels over this square (`kTile`).
pub const GROUP: u32 = 8;
/// Relative depth gap under which two candidates are the same surface:
/// smaller splits one surface where its depth is noisy, larger merges a
/// near object into what is behind it.
pub const DEPTH_TOLERANCE: f32 = 0.002;
/// 32-bit words of the kernels' `Args`.
pub const ARGS_WORDS: usize = 20;

/// Why the generator refuses a frame. Nothing is encoded when it does, so
/// the caller can hand the frame to MetalFX instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Inputs the generator cannot take at all. The same inputs will be
    /// refused again.
    Unsupported(Unsupported),
    /// Inputs that do not match what the generator was made for, or a call
    /// out of order.
    Mismatch,
}

/// What the generator cannot take, so that a refusal can say so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsupported {
    /// The input's texture has a format the generator does not take.
    Format { input: Input, format: u64 },
    /// The input's texture is not a plain 2D texture of one sample.
    NotPlain(Input),
    /// The frame is wider or taller than the kernels' 32-bit sizes.
    TooLarge,
    /// This GPU cannot read and write an 8-bit texture in one kernel,
    /// which the HUD finder's count needs (`hud_evidence`).
    NoReadWrite,
    /// The input's format is 32-bit float, which this GPU cannot filter,
    /// and the resolve samples it through a linear filter.
    Unfilterable { input: Input, format: u64 },
    /// The input's size does not fit `against`'s: depth wider or taller
    /// than the colour, motion vectors not the depth's size to within a
    /// rounding, the output smaller than the colour, or the UI not the
    /// output's size. Depth smaller than the colour, and an output larger,
    /// are taken at any ratio, each direction apart.
    Size {
        input: Input,
        size: (u64, u64),
        against: Input,
        against_size: (u64, u64),
    },
}

/// One of the frame's textures, as a refusal names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Colour,
    Depth,
    Motion,
    Ui,
    Output,
}

/// One of the generator's kernels, in the order a generate runs them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// Empties the HUD finder's counts and the kept frame's HUD: on its
    /// first generate after a reset or after frames with a UI layer, when
    /// what they hold is from before.
    HudClear,
    /// Without a UI layer: counts, per pixel, the frames in a row it stayed
    /// put while the scene's vectors moved it and the colour they point at
    /// Without a UI layer: lists the tiles `HudEvidence` looks at, and
    /// empties `HudMask`'s list.
    HudLook,
    /// Without a UI layer: counts, per pixel, the frames in a row it stayed
    /// put while the scene's vectors moved it and the colour they point at
    /// disagrees (the HUD finder's evidence, `model::hud`), in the tiles
    /// `HudLook` listed.
    HudEvidence,
    /// Without a UI layer: lists the tiles `HudMask` runs on, those near a
    /// seed or with HUD left to empty, and empties `HudLook`'s list.
    HudNear,
    /// Without a UI layer: the pixels found as HUD, those counts grown into
    /// their own colour; they are not splatted and take the newest colour.
    HudMask,
    /// Empties the depth and index planes, once; the resolve and the depth
    /// splat keep them empty afterwards.
    Clear,
    /// Writes each real frame's nearest depth along each row, within the
    /// miss test's reach, so that the splats' miss test reads one column of
    /// these instead of the whole square.
    NearRows,
    /// With a frame before the kept one: lands the newest frame's pixels
    /// where their vectors point in the kept frame, nearest depth wins, so
    /// that each kept pixel learns where it is in the newest frame. Also
    /// empties the index plane the frame before's fill read.
    InvertDepth,
    /// The same landings: the winning pixel writes its index.
    InvertIndex,
    /// Lands both frames' pixels in every phase: nearest depth wins. Also
    /// empties the index planes the frame before's fill read, and keeps
    /// each pixel's miss tests and HUD for the passes up to the resolve.
    SplatDepth,
    /// The same landings: the winning source pixel writes its index.
    SplatIndex,
    /// Gives each pixel no sample landed on in a plane the surface its
    /// neighbouring samples stretched over it, found through the real
    /// winners around it.
    Footprint,
    /// Blends or picks per phase and writes the phase's colour, each
    /// candidate's read where its vector lands it exactly.
    Resolve,
    /// Fills the holes with the candidates of the nearest ring's farthest
    /// valid pixel, read at the hole's own place.
    Fill,
    /// Lays the UI over every phase at the colour's size; with a larger
    /// output `ScaleUi` does instead. Without a UI the fill lays the HUD
    /// found.
    Composite,
    /// Scales every phase from the colour's size to the output's, as the
    /// game scales its own frames; in place of `Composite` when the output
    /// is larger and the game gives no UI.
    Scale,
    /// `Scale`, laying the UI over every phase at the output's size.
    ScaleUi,
    /// Reads the game's depth, when a depth format, into the generator's own
    /// R32Float texture; the generator runs it before the others.
    ReadDepth,
    /// Brings the game's depth and vectors from their render size up to the
    /// colour's, into the generator's own textures; in place of `ReadDepth`
    /// when they are smaller than the colour. The depth is R32Float here.
    Upsample,
    /// `Upsample` for depth in a depth format.
    UpsampleDepth,
}

impl Pass {
    /// Every pass, in order.
    pub const ALL: [Self; 20] = [
        Self::ReadDepth,
        Self::Upsample,
        Self::UpsampleDepth,
        Self::HudClear,
        Self::HudLook,
        Self::HudEvidence,
        Self::HudNear,
        Self::HudMask,
        Self::Clear,
        Self::NearRows,
        Self::InvertDepth,
        Self::InvertIndex,
        Self::SplatDepth,
        Self::SplatIndex,
        Self::Footprint,
        Self::Resolve,
        Self::Fill,
        Self::Composite,
        Self::Scale,
        Self::ScaleUi,
    ];

    /// The passes that make the phases with a UI layer, in order, the
    /// planes' first emptying included; the schedule drops it afterwards.
    pub const WITH_UI: [Self; 10] = [
        Self::Clear,
        Self::NearRows,
        Self::InvertDepth,
        Self::InvertIndex,
        Self::SplatDepth,
        Self::SplatIndex,
        Self::Footprint,
        Self::Resolve,
        Self::Fill,
        Self::Composite,
    ];

    /// The same without one: the HUD finder first, its first emptying
    /// included, then as `WITH_UI` without the composite: the fill lays the
    /// HUD found.
    pub const FINDING_HUD: [Self; 14] = [
        Self::HudClear,
        Self::HudLook,
        Self::HudEvidence,
        Self::HudNear,
        Self::HudMask,
        Self::Clear,
        Self::NearRows,
        Self::InvertDepth,
        Self::InvertIndex,
        Self::SplatDepth,
        Self::SplatIndex,
        Self::Footprint,
        Self::Resolve,
        Self::Fill,
    ];

    /// Whether the pass works on the frame, not on a phase: the planes'
    /// emptying, the HUD finder's, the miss test's rows and the chain's. A pass list starts with
    /// these, so a later run of phases in the same generate runs the rest
    /// only: the HUD finder's evidence counts each frame once, and the chain
    /// invert_index left stands for the later run.
    pub fn once_a_frame(self) -> bool {
        matches!(
            self,
            Self::HudClear
                | Self::HudLook
                | Self::HudEvidence
                | Self::HudNear
                | Self::HudMask
                | Self::Clear
                | Self::NearRows
                | Self::InvertDepth
                | Self::InvertIndex
        )
    }

    /// The kernel's name in `interp.metal`.
    pub fn name(self) -> &'static str {
        match self {
            Self::HudClear => "hud_clear",
            Self::HudLook => "hud_look",
            Self::HudEvidence => "hud_evidence",
            Self::HudNear => "hud_near",
            Self::HudMask => "hud_mask",
            Self::Clear => "clear",
            Self::NearRows => "near_rows",
            Self::InvertDepth => "invert_depth",
            Self::InvertIndex => "invert_index",
            Self::SplatDepth => "splat_depth",
            Self::SplatIndex => "splat_index",
            Self::Footprint => "footprint",
            Self::Resolve => "resolve",
            Self::Fill => "fill",
            Self::Composite => "composite",
            Self::Scale => "scale",
            Self::ScaleUi => "scale_ui",
            Self::ReadDepth => "read_depth",
            Self::Upsample => "upsample",
            Self::UpsampleDepth => "upsample_depth",
        }
    }

    /// What the generator dispatches the kernel over.
    pub fn dispatch(self) -> Dispatch {
        match self {
            Self::Scale | Self::ScaleUi => Dispatch::Output,
            Self::HudLook | Self::HudNear => Dispatch::Tiles,
            Self::HudEvidence => Dispatch::Listed(hud_lists::LOOK_ARGS),
            Self::HudMask => Dispatch::Listed(hud_lists::MASK_ARGS),
            _ => Dispatch::Pixels,
        }
    }
}

/// What a pass is dispatched over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dispatch {
    /// A thread per pixel of the colour, in whole groups.
    Pixels,
    /// A thread per pixel of the output, in whole groups.
    Output,
    /// A thread per HUD tile ([`Shape::hud_tiles`]).
    Tiles,
    /// A group per tile of a list in `buffer::HUD_LISTS`, as many as the
    /// dispatch arguments at this byte offset say.
    Listed(u64),
}

/// The layout of `buffer::HUD_LISTS` (`kHudLists` in `interp.metal`): each
/// list's dispatch arguments (groups across, down and deep, the first its
/// length), then `HudEvidence`'s tiles, then `HudMask`'s, a 32-bit word each.
pub mod hud_lists {
    /// Bytes of one word.
    pub const WORD: u64 = 4;
    /// `HudEvidence`'s dispatch arguments, in bytes (`kLookArgs`).
    pub const LOOK_ARGS: u64 = 0;
    /// `HudMask`'s (`kMaskArgs`).
    pub const MASK_ARGS: u64 = 4 * WORD;
    /// The first list's first tile (`kLists`).
    pub const LISTS: u64 = 8 * WORD;
}

/// Where a kernel finds each texture (`[[texture(n)]]` in `interp.metal`).
pub mod texture {
    pub const PREVIOUS_COLOUR: usize = 0;
    pub const COLOUR: usize = 1;
    pub const PREVIOUS_DEPTH: usize = 2;
    pub const DEPTH: usize = 3;
    pub const PREVIOUS_MOTION: usize = 4;
    pub const MOTION: usize = 5;
    pub const UI: usize = 6;
    /// The first phase's output; the others follow.
    pub const FIRST_PHASE: usize = 7;
    /// The game's depth, which only `read_depth` and the upsample read; the
    /// others read the generator's own copy at `DEPTH` when there is one.
    pub const GAME_DEPTH: usize = FIRST_PHASE + super::MAX_PHASES;
    /// The game's vectors, which only the upsample reads.
    pub const GAME_MOTION: usize = GAME_DEPTH + 1;
    /// The HUD finder's per-pixel count (R8Uint), kept across frames.
    pub const HUD_COUNT: usize = GAME_MOTION + 1;
    /// The HUD found in the newest frame (R8Unorm).
    pub const HUD: usize = HUD_COUNT + 1;
    /// The HUD found in the previous frame, kept from its generate.
    pub const PREVIOUS_HUD: usize = HUD + 1;
    /// The tiles of the HUD found in the newest frame (R8Unorm, one texel
    /// per `GROUP` x `GROUP` pixels): 1 where any of the tile's pixels is.
    pub const HUD_TILES: usize = PREVIOUS_HUD + 1;
    /// The previous frame's, kept with its HUD.
    pub const PREVIOUS_HUD_TILES: usize = HUD_TILES + 1;
    /// The tiles of the HUD finder's counts (R8Uint, as `HUD_TILES`): 2
    /// where any of the tile's counts reaches the persistence, else 1 where
    /// any is above 0, else 0. Kept across frames, as the counts.
    pub const HUD_COUNT_TILES: usize = PREVIOUS_HUD_TILES + 1;
    /// Whether the newest frame has any HUD found (R8Unorm, one texel).
    pub const HUD_ANY: usize = HUD_COUNT_TILES + 1;
    /// The previous frame's, kept with its HUD.
    pub const PREVIOUS_HUD_ANY: usize = HUD_ANY + 1;
    /// A composited UI as `composite` or `scale_ui` keeps it for the next
    /// frame (R32Uint at the output's size): 10 bits a channel. Written in
    /// place, in the tiles with any UI.
    pub const UI_KEPT: usize = PREVIOUS_HUD_ANY + 1;
    /// The k fit to it (R16Uint at the output's size): 10 bits, and the
    /// code of the weight it was fit with; 0 for none. Written with it.
    pub const UI_ESTIMATES: usize = UI_KEPT + 1;
    /// The tiles of `UI_KEPT` (R32Uint, one texel per `GROUP` x `GROUP`
    /// pixels of the output): 1 where any of the tile's pixels is UI, so
    /// that the tile's kept UI was written.
    pub const UI_TILES: usize = UI_ESTIMATES + 1;
    /// The first phase at the output's size, which only the scale passes
    /// write; the others follow. They read the phases at `FIRST_PHASE`.
    pub const FIRST_OUTPUT: usize = UI_TILES + 1;
    /// Textures a generate binds.
    pub const COUNT: usize = FIRST_OUTPUT + super::MAX_PHASES;
}

/// Where a kernel finds each buffer (`[[buffer(n)]]` in `interp.metal`).
pub mod buffer {
    pub const ARGS: usize = 0;
    /// The nearest depth landing on each pixel, two planes per phase.
    pub const BEST: usize = 1;
    /// Which source pixel won, the same planes.
    pub const INDEX: usize = 2;
    /// The resolved depth, one plane per phase. Until the resolve writes
    /// it, the first plane holds what `SplatDepth` keeps of each source
    /// pixel for `SplatIndex` and `Footprint`.
    pub const OUT_DEPTH: usize = 3;
    /// The HUD finder's tile lists (`super::hud_lists`).
    pub const HUD_LISTS: usize = 4;
    /// The miss test's rows: each real frame's nearest depth along a row,
    /// two planes.
    pub const NEAR: usize = 5;
    /// Buffers a generate binds.
    pub const COUNT: usize = 6;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kernels' source, which the bindings here must follow.
    const SOURCE: &str = include_str!("../shaders/interp.metal");

    #[test]
    fn the_kernels_are_a_metallib() {
        // A metallib starts with "MTLB".
        assert_eq!(&KERNELS[..4], b"MTLB");
    }

    #[test]
    fn each_pass_is_dispatched_over_what_its_kernel_reads() {
        let over = |pass: Pass| pass.dispatch();
        assert_eq!(over(Pass::Fill), Dispatch::Pixels);
        assert_eq!(over(Pass::Scale), Dispatch::Output);
        assert_eq!(over(Pass::ScaleUi), Dispatch::Output);
        assert_eq!(over(Pass::HudLook), Dispatch::Tiles);
        assert_eq!(over(Pass::HudNear), Dispatch::Tiles);
        assert_eq!(
            over(Pass::HudEvidence),
            Dispatch::Listed(hud_lists::LOOK_ARGS)
        );
        assert_eq!(over(Pass::HudMask), Dispatch::Listed(hud_lists::MASK_ARGS));
    }

    #[test]
    fn passes_are_named_as_the_kernels() {
        let names = Pass::ALL.map(Pass::name);
        assert_eq!(
            names,
            [
                "read_depth",
                "upsample",
                "upsample_depth",
                "hud_clear",
                "hud_look",
                "hud_evidence",
                "hud_near",
                "hud_mask",
                "clear",
                "near_rows",
                "invert_depth",
                "invert_index",
                "splat_depth",
                "splat_index",
                "footprint",
                "resolve",
                "fill",
                "composite",
                "scale",
                "scale_ui"
            ]
        );
        for name in names {
            assert!(SOURCE.contains(&format!("kernel void {name}(")), "{name}");
        }
    }

    #[test]
    fn bindings_match_the_kernels() {
        assert!(SOURCE.contains(
            "enum : uint { kPrevColor, kCurColor, kPrevDepth, kCurDepth, kPrevMotion, kCurMotion, kUi, kOut0, kGameDepth = kOut0 + 3, kGameMotion, kHudCount, kHud, kPrevHud, kHudTiles, kPrevHudTiles, kHudCountTiles, kHudAny, kPrevHudAny, kUiKept, kUiEstimates, kUiTiles, kScaled0 };"
        ));
        assert!(
            SOURCE.contains("enum : uint { kArgs, kBest, kIndex, kOutDepth, kHudLists, kNear };")
        );
        assert_eq!(
            [
                texture::PREVIOUS_COLOUR,
                texture::COLOUR,
                texture::PREVIOUS_DEPTH,
                texture::DEPTH,
                texture::PREVIOUS_MOTION,
                texture::MOTION,
                texture::UI,
                texture::FIRST_PHASE,
                texture::GAME_DEPTH,
                texture::GAME_MOTION,
                texture::HUD_COUNT,
                texture::HUD,
                texture::PREVIOUS_HUD,
                texture::HUD_TILES,
                texture::PREVIOUS_HUD_TILES,
                texture::HUD_COUNT_TILES,
                texture::HUD_ANY,
                texture::PREVIOUS_HUD_ANY,
                texture::UI_KEPT,
                texture::UI_ESTIMATES,
                texture::UI_TILES,
                texture::FIRST_OUTPUT,
                texture::COUNT,
            ],
            [
                0, 1, 2, 3, 4, 5, 6, 7, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 26
            ]
        );
        assert_eq!(
            [
                buffer::ARGS,
                buffer::BEST,
                buffer::INDEX,
                buffer::OUT_DEPTH,
                buffer::HUD_LISTS,
                buffer::NEAR,
                buffer::COUNT
            ],
            [0, 1, 2, 3, 4, 5, 6]
        );
        assert!(SOURCE.contains(&format!(
            "constant uint kLookArgs = {}, kMaskArgs = {}, kLists = {};",
            hud_lists::LOOK_ARGS / hud_lists::WORD,
            hud_lists::MASK_ARGS / hud_lists::WORD,
            hud_lists::LISTS / hud_lists::WORD
        )));
        assert!(SOURCE.contains(&format!("constant int kGroup = {GROUP};")));
        assert!(SOURCE.contains("struct Args {\n    float t0, t1, t2;"));
        assert!(SOURCE.contains(&format!("static_assert(sizeof(Args) == {ARGS_WORDS} * 4,")));
    }

    #[test]
    fn the_footprint_tile_is_the_dispatch_group() {
        assert!(SOURCE.contains(&format!("constant uint kTile = {GROUP};")));
        assert!(SOURCE.contains(&format!("constant uint kMaxPhases = {MAX_PHASES};")));
    }
}

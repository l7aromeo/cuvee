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
use std::time::Duration;

use cuvee_d3dmetal::mfg::model::MISS_SHARE;
use cuvee_d3dmetal::mfg::model::hud::Hud;
use cuvee_d3dmetal::mfg::model::{self, Args, Frame as SceneFrame, KeptUi, Phase, Ui};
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

// The layer's 3x and 4x phases, and a refilled 4x batch's fifths. No
// landing in the scenes falls near a half pixel at these, so a GPU that
// fuses multiply and add lands every sample where the CPU does.
use cuvee_d3dmetal::mfg::layer::{
    self, Backend, Call, DRAINED_FOUR_X, FOUR_X, IDLE_RETIRE, Layer, REFILLED_FOUR_X, THREE_X,
};
use cuvee_d3dmetal::mfg::trace::Event;
use cuvee_d3dmetal::pacing::drain::Ask;
use cuvee_d3dmetal::pacing::reflex::Seen;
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

/// What a case draws: one of the shared scenes, [`rules`] or [`stretch`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Picture {
    Scene(Scene),
    Rules,
    /// [`reveal`]: the fill's reads where a winner's surface was covered.
    Reveal,
    Hud,
    /// The HUD picture until its HUD is found, then the camera stops and the
    /// HUD stays a little, then it goes while the camera is still.
    HudGone,
    /// The HUD picture with its HUD shown, hidden for one frame, then shown
    /// again: HUD_BLINK.
    HudBlink,
    /// The plain scene's pan under a composited UI icon with a soft, dark
    /// shadow, faded out and in again by SHADOW_FADE.
    SoftShadow,
    /// The same UI over a still camera: every frame the plain scene's first.
    SoftShadowStill,
    /// A block that speeds up and turns over a still background, so that
    /// its samples curve through the frame before (`turn`).
    Turn,
    /// A surface stretching by the footprint's vector limit (`stretch`).
    Stretch,
}

impl Picture {
    fn name(self) -> &'static str {
        match self {
            Self::Scene(scene) => scene.name(),
            Self::Rules => "rules",
            Self::Reveal => "reveal",
            Self::Hud => "HUD in the colour",
            Self::HudGone => "HUD that goes under a still camera",
            Self::HudBlink => "HUD that blinks",
            Self::SoftShadow => "soft-shadowed UI over a pan, fading",
            Self::SoftShadowStill => "soft-shadowed UI over a still camera",
            Self::Turn => "turning block",
            Self::Stretch => "stretch",
        }
    }

    fn frame(self, width: u32, height: u32, k: u32) -> SceneFrame {
        match self {
            Self::Scene(scene) => scene.frame(width, height, k),
            Self::Rules => rules(width, height, k),
            Self::Reveal => reveal(width, height, k),
            Self::Hud => hud(width, height, k),
            Self::HudGone => hud_gone(width, height, k),
            Self::HudBlink => hud_blink(width, height, k),
            Self::SoftShadow => Scene::Plain.frame(width, height, k),
            Self::SoftShadowStill => {
                let mut frame = Scene::Plain.frame(width, height, 0);
                frame.motion.fill([0.0, 0.0]);
                frame
            }
            Self::Turn => turn(width, height, k),
            Self::Stretch => stretch(width, height),
        }
    }

    /// The UI layer of real frame k, if any.
    fn ui(self, width: u32, height: u32, k: u32) -> Option<Vec<[u8; 4]>> {
        match self {
            Self::Scene(scene) => scene.ui(width, height),
            Self::Rules => Some(rules_ui(width, height)),
            Self::Reveal | Self::Hud | Self::HudGone | Self::HudBlink | Self::Turn => None,
            Self::SoftShadow => Some(soft_shadow(width, height, SHADOW_FADE[k as usize])),
            Self::SoftShadowStill => Some(soft_shadow(width, height, 1.0)),
            Self::Stretch => None,
        }
    }
}

/// Side of the rules picture's hole: its centre is RULES_HOLE / 2 + 1
/// pixels from the nearest pixel that lands, as far as the fill reaches.
const RULES_HOLE: u32 = 7;
/// Where the hole's top left corner is, in x and y.
const RULES_HOLE_AT: u32 = 20;
/// Columns and rows of the rules picture's gap, a square leaving the screen like the hole but
/// wider than the fill's rings and rays reach across: pixels near its sides
/// fill along their rays, and its middle, more than FILL_RADIUS + FILL_REACH
/// (68) from every side, takes the newest colour.
const RULES_GAP_COLUMNS: std::ops::Range<u32> = 200..350;
const RULES_GAP_ROWS: std::ops::Range<u32> = 100..250;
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
/// in both frames, so the fill reaches its full radius at the centre; a
/// larger one, past the fill's reach (RULES_GAP_*); and (in [`rules_ui`]) a
/// faint UI patch.
fn rules(width: u32, height: u32, k: u32) -> SceneFrame {
    /// Relative depth jitter: under DEPTH_TOLERANCE, over nothing.
    const JITTER: f32 = 0.0005;
    const { assert!(JITTER < DEPTH_TOLERANCE && JITTER < MISS_SHARE) };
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
            let away = (hole.contains(&x) && hole.contains(&y))
                || (RULES_GAP_COLUMNS.contains(&x) && RULES_GAP_ROWS.contains(&y));
            // The newest frame's vector leaves the screen at every phase
            // short of 1; so does the previous frame's, reversed.
            frame
                .motion
                .push(if away { [AWAY, 0.0] } else { [0.0, 0.0] });
        }
    }
    frame
}

/// How far the reveal picture's background pans left each frame, in pixels.
const REVEAL_PAN: u32 = 4;
/// Depth of the reveal picture's background.
const REVEAL_GROUND: f32 = 0.5;
/// Depth of the reveal picture's step: the background's surface by the
/// model's 5 % share of distance, another by the gather's DEPTH_TOLERANCE.
const REVEAL_STEP: f32 = 0.51;
/// The reveal picture's patches that leave the screen in every frame, each
/// as columns, rows and depth: one on the left edge and farther than the
/// background, where a hole's reads find it (kept) or leave the frame; the
/// step beside it, where a hole's previous-frame read is the winner's
/// surface and its newest-frame read the farther patch; and one inside and
/// nearer, where the reads find it and are refused.
const REVEAL_PATCHES: [(std::ops::Range<u32>, std::ops::Range<u32>, f32); 3] = [
    (0..40, 40..120, 0.9),
    (40..80, 40..120, REVEAL_STEP),
    (200..260, 150..230, 0.2),
];

/// A picture for the fill's revealed reads: a background panning left by
/// REVEAL_PAN, its vectors saying so and its colour moving with it, and
/// REVEAL_PATCHES whose pixels leave the screen in both frames. The holes
/// they leave take winners of the panning background, whose surface is
/// covered at their own reads, so the fill reads each frame where the pan
/// carries the hole.
fn reveal(width: u32, height: u32, k: u32) -> SceneFrame {
    let mut frame = SceneFrame::default();
    for y in 0..height {
        for x in 0..width {
            let patch = REVEAL_PATCHES
                .iter()
                .find(|(columns, rows, _)| columns.contains(&x) && rows.contains(&y));
            let (colour, depth, motion) = match patch {
                Some((_, _, depth)) => {
                    let shade = (60 + 40 * k + y % 32) as u8;
                    ([shade, 30, 255 - shade, 255], *depth, [AWAY, 0.0])
                }
                None => {
                    let u = x + k * REVEAL_PAN;
                    let shade = (u % 64 * 3 + y % 7) as u8;
                    (
                        [shade, (y % 128) as u8 + 64, 255 - shade, 255],
                        REVEAL_GROUND,
                        [REVEAL_PAN as f32, 0.0],
                    )
                }
            };
            frame.colour.push(colour);
            frame.depth.push(depth);
            frame.motion.push(motion);
        }
    }
    frame
}

/// The turning block's size and depth; the background is at FAR.
const TURN_BLOCK: (u32, u32) = (24, 16);
const TURN_DEPTH: f32 = 0.3;
const TURN_FAR: f32 = 0.9;

/// Where the turning block's top left corner is in frame `k`: it speeds up
/// to the right and starts falling, so that its places in three frames in a
/// row lie on a curve, never a line.
fn turn_at(k: i32) -> (i32, i32) {
    (16 + 3 * k + k * k, 12 + k * k)
}

/// A textured block on the path `turn_at` over a still textured background,
/// each pixel's vector pointing to where it was in the frame before.
fn turn(width: u32, height: u32, k: u32) -> SceneFrame {
    let k = k as i32;
    let (x0, y0) = turn_at(k);
    let (px, py) = turn_at(k - 1);
    let mut frame = SceneFrame::default();
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let (bx, by) = (x - x0, y - y0);
            let inside =
                (0..TURN_BLOCK.0 as i32).contains(&bx) && (0..TURN_BLOCK.1 as i32).contains(&by);
            if inside {
                frame.depth.push(TURN_DEPTH);
                frame
                    .colour
                    .push([(bx * 9) as u8, (by * 13) as u8, 200, 255]);
                frame.motion.push([(px - x0) as f32, (py - y0) as f32]);
            } else {
                frame.depth.push(TURN_FAR);
                frame
                    .colour
                    .push([(x % 32 * 6) as u8, (y % 24 * 8) as u8, 40, 255]);
                frame.motion.push([0.0, 0.0]);
            }
        }
    }
    frame
}

/// How far the HUD picture's background pans each frame, in pixels.
const HUD_PAN: u32 = 2;
/// The HUD picture's HUD elements, drawn into the colour, each as columns,
/// rows and colour: one inside the frame, one on its top left corner, so
/// that the gathers' clamped reads meet it, one whose middle columns fill a
/// whole tile (x 120 to 127) between its side columns' tiles, and one low
/// on the left, in tiles further down than across. The pan
/// is sideways, so the evidence fires on their side columns only and the
/// mask grows GROW from there: each is narrow enough to be found whole, the
/// third's middle tile only from the tiles beside it.
const HUD_ELEMENTS: [(std::ops::Range<u32>, std::ops::Range<u32>, [u8; 4]); 4] = [
    (100..112, 50..56, [255, 255, 255, 255]),
    (0..6, 0..8, [20, 220, 40, 255]),
    (118..130, 40..46, [200, 40, 200, 255]),
    (8..20, 200..206, [240, 150, 20, 255]),
];

/// A picture for the HUD finder: a background that pans left by HUD_PAN
/// every frame, its vectors saying so, its colour changing at every pixel
/// with each step (never static), and HUD elements drawn over it at the same
/// place in every frame, which the vectors know nothing of.
fn hud(width: u32, height: u32, k: u32) -> SceneFrame {
    let mut frame = SceneFrame::default();
    for y in 0..height {
        for x in 0..width {
            let element = HUD_ELEMENTS
                .iter()
                .find(|(xs, ys, _)| xs.contains(&x) && ys.contains(&y));
            frame.colour.push(match element {
                Some((_, _, colour)) => *colour,
                None => hud_background(x, y, k),
            });
            frame.depth.push(0.5);
            frame.motion.push([HUD_PAN as f32, 0.0]);
        }
    }
    frame
}

/// The icon's columns and rows (hard, alpha 1) and colour, then how far its
/// soft shadow reaches past it, its alpha next to the icon, and its colour:
/// a dark, smoky shadow fading into the scene, as a game's weapon icons cast.
const ICON_COLUMNS: std::ops::Range<u32> = 200..232;
const ICON_ROWS: std::ops::Range<u32> = 100..124;
const ICON_COLOUR: [u8; 3] = [220, 210, 190];
const SHADOW_REACH: u32 = 16;
const SHADOW_ALPHA: f32 = 0.6;
const SHADOW_COLOUR: [u8; 3] = [10, 8, 6];
/// SoftShadow's UI alpha by frame: whole for nine pairs, faded out over
/// two frames, gone for a pair, faded in over two frames, then whole again
/// for seven pairs.
const SHADOW_FADE: [f32; 22] = [
    1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.5, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0, 1.0,
    1.0, 1.0, 1.0,
];

/// A hard icon and its soft shadow, whose alpha falls smoothly to nothing
/// over SHADOW_REACH pixels past it, at `fade` of their alpha.
fn soft_shadow(width: u32, height: u32, fade: f32) -> Vec<[u8; 4]> {
    let mut ui = vec![[0; 4]; (width * height) as usize];
    let reach = |p: u32, r: &std::ops::Range<u32>| {
        if p < r.start {
            r.start - p
        } else if p >= r.end {
            p + 1 - r.end
        } else {
            0
        }
    };
    for y in ICON_ROWS.start - SHADOW_REACH..ICON_ROWS.end + SHADOW_REACH {
        for x in ICON_COLUMNS.start - SHADOW_REACH..ICON_COLUMNS.end + SHADOW_REACH {
            let d = reach(x, &ICON_COLUMNS).max(reach(y, &ICON_ROWS));
            let ([r, g, b], alpha) = if d == 0 {
                (ICON_COLOUR, 1.0)
            } else {
                let f = 1.0 - d as f32 / SHADOW_REACH as f32;
                (SHADOW_COLOUR, SHADOW_ALPHA * f * f * (3.0 - 2.0 * f))
            };
            ui[(y * width + x) as usize] = [r, g, b, (alpha * fade * 255.0).round() as u8];
        }
    }
    ui
}

/// Checks the model's phases of SoftShadow's frame k against the truth: the
/// UI layer over the scene the model makes without it. No pixel the UI
/// covers is further from it than the UI laid whole, as before, unless by
/// rounding. Once the UI has held still over SETTLED pairs, its soft shadow
/// shows that scene through it: all but a few pixels lie within rounding of
/// the truth, where the UI laid whole does not.
fn soft_shadow_is_unmixed(
    case: &Case,
    k: u32,
    (previous, current): (&SceneFrame, &SceneFrame),
    args: &Args<'_>,
    whole: &[[u8; 4]],
    expected: &[Phase],
) {
    /// Most a channel of the unmixed UI strays from the truth: the
    /// composited UI's rounding, read back through p and k.
    const UNMIXED: u8 = 2;
    /// Pairs the UI held still over for its k to settle, the first frame's
    /// counted though no UI was kept before it: the first pair only tells
    /// k, the next confirms it, and the frames' roundings average down over
    /// the rest.
    const SETTLED: usize = 6;
    /// Most pixels in a hundred past UNMIXED once settled: those where the
    /// scene behind never changed by more than kSceneChange since, or the
    /// generated scene there came from the fill, about one in a hundred.
    const SETTLED_PAST: usize = 2;
    /// Least a channel of the UI laid whole strays from the truth somewhere
    /// in the shadow, for the check to tell the two apart.
    const HELD: u8 = 8;
    let (width, height) = case.output_size();
    let mut scene = model::generate(previous, current, None, args);
    if let Some(output) = case.output {
        scene = model::scale::scale(&scene, case.size, output, None, &[], &[]);
    }
    let now = SHADOW_FADE[k as usize];
    let still = SHADOW_FADE[..=k as usize]
        .iter()
        .rev()
        .take_while(|&&f| f == now)
        .count()
        - 1;
    let layer = soft_shadow(width, height, now);
    let off = |a: [u8; 4], b: [u8; 4]| (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0);
    let (mut covered, mut past, mut held_off) = (0, 0, 0);
    for (phase, made) in expected.iter().zip(&scene) {
        for (at, u) in layer.iter().enumerate() {
            // Where the newest frame does not tell the UI from the colour,
            // within kUiDifference, the generated scene is laid, as before.
            if u[3] == 0 || u[3] == 255 || !phase.under_ui[at] {
                continue;
            }
            let a = f32::from(u[3]) / 255.0;
            let c = made.texels[at];
            let over = |i: usize| {
                (f32::from(c[i]) + a * (f32::from(u[i]) - f32::from(c[i]))).round() as u8
            };
            let truth = [over(0), over(1), over(2), 255];
            let (laid, held) = (off(phase.texels[at], truth), off(whole[at], truth));
            assert!(
                laid <= held.max(UNMIXED),
                "{}: frame {k}, pixel {at}: {:?}, whole {:?}, truth {truth:?}",
                case.name(),
                phase.texels[at],
                whole[at]
            );
            covered += 1;
            past += usize::from(laid > UNMIXED);
            held_off = held_off.max(held);
        }
    }
    if now == 1.0 && still >= SETTLED {
        assert!(
            past * 100 <= covered * SETTLED_PAST,
            "{}: frame {k}: {past} of {covered} pixels past ±{UNMIXED}",
            case.name()
        );
        assert!(
            held_off >= HELD,
            "{}: frame {k}: the shadow tells nothing",
            case.name()
        );
    }
}

/// HudBlink's frames that show the HUD: the right columns' count reaches 1
/// (their tiles' turn comes first), the frame without it starts it over
/// (their look back along the vector meets the background, and agrees), and
/// shown again they wait for their turn and fall short of PERSISTENCE. The
/// left columns' count holds or starts later, and reaches it.
const HUD_BLINK: [bool; 9] = [false, true, true, false, true, true, true, true, true];

/// HudBlink's frame k: the HUD picture, its HUD drawn where HUD_BLINK says.
fn hud_blink(width: u32, height: u32, k: u32) -> SceneFrame {
    let mut frame = hud(width, height, k);
    if !HUD_BLINK[k as usize] {
        frame.colour = (0..height)
            .flat_map(|y| (0..width).map(move |x| hud_background(x, y, k)))
            .collect();
    }
    frame
}

/// HudGone's frame the camera stops at: one past the persistence, so the
/// HUD is found before.
const HUD_STOP: u32 = model::hud::PERSISTENCE as u32 + 1;
/// HudGone's frames after HUD_STOP that still show the HUD.
const HUD_HELD: u32 = 2;
/// How far HudGone's picture brightens per frame once the HUD is gone, in
/// 8-bit steps: a change in place, past the finder's STATIC_STEPS, and
/// large enough that laying the newest colour there differs from the blend.
const HUD_GONE_FADE: u8 = 12;
/// HudGone's HUD element that stays after the others go.
const HUD_STAYS: usize = 1;
/// The Hud case's cut: two frames after its HUD is found.
const HUD_CUT: u32 = model::hud::PERSISTENCE as u32 + 3;

/// HudGone's frame k: the HUD picture panning up to HUD_STOP, then that
/// frame held still (vectors none), with the HUD for HUD_HELD more frames
/// and without it after, all but HUD_STAYS, brightening by HUD_GONE_FADE a
/// frame: a HUD still counted or left in the mask there would lay the
/// newest colour over the change, while HUD_STAYS keeps a HUD found.
fn hud_gone(width: u32, height: u32, k: u32) -> SceneFrame {
    let mut frame = hud(width, height, k.min(HUD_STOP));
    if k > HUD_STOP {
        frame.motion.iter_mut().for_each(|v| *v = [0.0, 0.0]);
    }
    if k > HUD_STOP + HUD_HELD {
        let fade = HUD_GONE_FADE * (k - HUD_STOP - HUD_HELD) as u8;
        frame.colour = (0..height)
            .flat_map(|y| (0..width).map(move |x| hud_background(x, y, HUD_STOP)))
            .map(|[r, g, b, a]| {
                [
                    r.saturating_add(fade),
                    g.saturating_add(fade),
                    b.saturating_add(fade),
                    a,
                ]
            })
            .collect();
        let (xs, ys, colour) = &HUD_ELEMENTS[HUD_STAYS];
        for y in ys.clone() {
            for x in xs.clone() {
                frame.colour[(y * width + x) as usize] = *colour;
            }
        }
    }
    frame
}

/// Columns of the stretch picture's band that stretches to the right, and
/// its rows.
const STRETCH_COLUMNS: std::ops::Range<u32> = 20..52;
const STRETCH_ROWS: std::ops::Range<u32> = 30..40;
/// Columns and rows of its band that stretches downwards.
const TALL_COLUMNS: std::ops::Range<u32> = 70..80;
const TALL_ROWS: std::ops::Range<u32> = 30..62;
/// A still post nearer than the bands across each, the wide band's columns
/// and the tall band's rows: it covers some band samples' landings, so that
/// some pairs keep only one end that won, and some none.
const POST_COLUMNS: std::ops::Range<u32> = 36..39;
const POST_ROWS: std::ops::Range<u32> = 46..49;
/// How much more each column of the band moves than the one before, in
/// pixels: the footprint's vector limit exactly, which it still spans.
const STRETCH_STEP: f32 = 0.5;

/// A picture for the footprint's vector limit: two near bands before a
/// still background, one stretching to the right, each column's vector
/// STRETCH_STEP longer than its left neighbour's, the other downwards, row by
/// row, so neighbouring landings drift 2 px apart between rounded pixels in
/// some phases along either axis. A post stands across each band.
fn stretch(width: u32, height: u32) -> SceneFrame {
    let mut frame = SceneFrame::default();
    for y in 0..height {
        for x in 0..width {
            let mut wide = STRETCH_COLUMNS.contains(&x) && STRETCH_ROWS.contains(&y);
            let mut tall = TALL_COLUMNS.contains(&x) && TALL_ROWS.contains(&y);
            let post = (wide && POST_COLUMNS.contains(&x)) || (tall && POST_ROWS.contains(&y));
            (wide, tall) = (wide && !post, tall && !post);
            let band = wide || tall;
            frame.depth.push(if post {
                0.1
            } else if band {
                0.3
            } else {
                0.9
            });
            frame.colour.push([
                (x * 7 % 256) as u8,
                (y * 5 % 256) as u8,
                if band { 200 } else { 40 },
                255,
            ]);
            frame.motion.push(if wide {
                [STRETCH_STEP * (x - STRETCH_COLUMNS.start) as f32, 0.0]
            } else if tall {
                [0.0, STRETCH_STEP * (y - TALL_ROWS.start) as f32]
            } else {
                [0.0, 0.0]
            });
        }
    }
    frame
}

/// The HUD picture's background at (x, y) in frame k, under any HUD.
fn hud_background(x: u32, y: u32, k: u32) -> [u8; 4] {
    // The background's own column: the same content is HUD_PAN further
    // right in the frame before.
    let at = x + HUD_PAN * k;
    let shade = ((at * 37 + y * 11) % 200) as u8;
    [shade, 60 + shade / 2, ((at * 7) % 128) as u8, 255]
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
    /// The colour, UI and output textures' format: RGBA8, or another the
    /// generator takes (D3DMetal's is BGRA8).
    colour_format: u64,
    /// Hands the depth and vectors at a smaller size, each texel sampled
    /// with this jitter, as a game that upscales only its colour does.
    render: Option<Render>,
    /// Hands the depth one texel wider than the vectors, its last column
    /// far off, as a game that pads one target and not the other does.
    padded_depth: bool,
    /// Writes the phases to an output of this size, larger than the
    /// colour, with the UI at that size: a game that scales its upscaled
    /// colour once more before its UI goes over it.
    output: Option<(u32, u32)>,
    /// Hands outputs that kernels can write, as the scale pass then writes
    /// the first phase into the generating call's own.
    writable_output: bool,
    /// Real frames handed over: FRAMES, or more for the HUD finder.
    frames: u32,
    /// The frame the generator is reset at, as after a cut: it makes no
    /// phases there and its HUD finder starts afresh.
    cut: Option<u32>,
    /// Frames generated with other phases than `phases`, and those phases:
    /// a refilled or drained batch among plain ones.
    other: (&'static [u32], &'static [f32]),
}

/// The depth in the padding column of a padded depth: none of the scenes'.
const PADDING_DEPTH: f32 = 0.123;

/// Depth and vectors at `size`, each texel i sampling the scene at
/// i + 0.5 + `jitter` of its own pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Render {
    size: (u32, u32),
    jitter: [f32; 2],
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
        for f in [self.colour_format, self.depth_format] {
            if f != format::RGBA8_UNORM && f != format::R32_FLOAT {
                let _ = write!(name, " {}", format::name(f).unwrap_or("?"));
            }
        }
        if let Some(Render {
            size: (w, h),
            jitter: [x, y],
        }) = self.render
        {
            let _ = write!(name, " rendered at {w}x{h} jitter {x} {y}");
        }
        if self.padded_depth {
            name.push_str(" depth a texel wider");
        }
        if let Some((w, h)) = self.output {
            let _ = write!(name, " output {w}x{h}");
        }
        if self.writable_output {
            name.push_str(" written by kernels");
        }
        if self.frames != FRAMES {
            let _ = write!(name, " over {} frames", self.frames);
        }
        if let Some(k) = self.cut {
            let _ = write!(name, " cut at frame {k}");
        }
        name
    }

    /// The output's and the UI's size.
    fn output_size(&self) -> (u32, u32) {
        self.output.unwrap_or(self.size)
    }

    /// The depth texture's size: the vectors', or a texel wider.
    fn depth_size(&self) -> (u32, u32) {
        let (w, h) = self.input_size();
        (w + u32::from(self.padded_depth), h)
    }

    /// `depth` at the vectors' size, as the depth texture holds it.
    fn padded(&self, depth: &[f32]) -> Vec<f32> {
        if !self.padded_depth {
            return depth.to_vec();
        }
        let w = self.input_size().0 as usize;
        depth
            .chunks(w)
            .flat_map(|row| row.iter().copied().chain([PADDING_DEPTH]))
            .collect()
    }

    /// `texels` at the colour's size scaled to the output's, as the game
    /// scales its frames: through the model's scale pass.
    fn scaled(&self, texels: Vec<[u8; 4]>) -> Vec<[u8; 4]> {
        let Some(output) = self.output else {
            return texels;
        };
        let n = texels.len();
        let phase = Phase {
            texels,
            source: vec![model::Source::Blend; n],
            under_ui: vec![false; n],
        };
        model::scale::scale(&[phase], self.size, output, None, &[], &[])
            .remove(0)
            .texels
    }

    /// The depth's and vectors' size.
    fn input_size(&self) -> (u32, u32) {
        self.render.map_or(self.size, |r| r.size)
    }

    /// Real frame k as the game hands it over: [`Case::frame`], with the
    /// depth and vectors at the render size when there is one, the vectors
    /// in its pixels.
    fn handed(&self, k: u32) -> SceneFrame {
        let mut frame = self.frame(k);
        let Some(Render {
            size: (w, h),
            jitter,
        }) = self.render
        else {
            return frame;
        };
        let (width, height) = self.size;
        let pick = |i: u32, n: u32, big: u32, j: f32| {
            let at = ((f64::from(i) + 0.5 + f64::from(j)) * f64::from(big) / f64::from(n)).floor();
            at.clamp(0.0, f64::from(big - 1)) as usize
        };
        let shrink = [w as f32 / width as f32, h as f32 / height as f32];
        // Shrunk vectors are no longer whole halves: the model takes what a
        // half-float texture holds.
        let held = |v: f32| {
            if self.half_motion {
                from_half(rounded_half(v))
            } else {
                v
            }
        };
        let mut depth = Vec::new();
        let mut motion = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let at =
                    pick(y, h, height, jitter[1]) * width as usize + pick(x, w, width, jitter[0]);
                depth.push(frame.depth[at]);
                let [x, y] = frame.motion[at];
                motion.push([held(x * shrink[0]), held(y * shrink[1])]);
            }
        }
        frame.depth = depth;
        frame.motion = motion;
        frame
    }

    /// Real frame k as the model takes it: [`Case::handed`], brought up to
    /// the colour's size by the model's upsample.
    fn model_frame(&self, k: u32) -> SceneFrame {
        let mut frame = self.handed(k);
        if let Some(render) = self.render {
            (frame.depth, frame.motion) = model::upsample::upsample(
                &frame.depth,
                &frame.motion,
                render.size,
                self.size,
                render.jitter,
                self.inverted,
            );
        }
        frame
    }

    /// The UI texture for real frame k: the picture's UI layer, or that
    /// layer composited over the frame's colour.
    fn ui(&self, k: u32) -> Option<Vec<[u8; 4]>> {
        let (width, height) = self.output_size();
        let layer = self.scene.ui(width, height, k)?;
        if !self.composited_ui {
            return Some(layer);
        }
        let over = |c: u8, u: u8, a: u8| {
            let a = f32::from(a) / 255.0;
            (f32::from(c) + a * (f32::from(u) - f32::from(c))).round() as u8
        };
        let colour = self.scaled(self.frame(k).colour);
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
            let at = (NUDGED_ROW * width + x) as usize;
            let step = if x % 2 == 0 { 1 } else { 2 };
            let c = &mut ui[at][1];
            *c = if *c < 128 { *c + step } else { *c - step };
        }
        Some(ui)
    }

    /// What the model is given for the UI texture `texels`, and the last
    /// frame's with the k fit to it when the generator kept them.
    fn model_ui<'a>(&self, texels: &'a [[u8; 4]], previous: Option<KeptUi<'a>>) -> Ui<'a> {
        if self.composited_ui {
            // The UI's texture is the colour's format; the 10-bit ones
            // hold a byte at the nearest of their levels.
            let levels = match self.colour_format {
                format::RGB10A2_UNORM | format::BGR10A2_UNORM => TEN_BITS as u16,
                _ => BYTE as u16,
            };
            Ui::Composited {
                current: texels,
                previous,
                levels,
            }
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

    /// The phases frame k is generated with.
    fn phases_at(&self, k: u32) -> &'static [f32] {
        let (frames, phases) = self.other;
        if frames.contains(&k) {
            phases
        } else {
            self.phases
        }
    }

    /// What the generator tells the kernels for the phases up to frame k.
    /// Its schedule curves the kept frame's samples once that frame came
    /// after another, from the third frame on, at equal steps.
    fn args(&self, k: u32) -> Args<'static> {
        Args {
            width: self.size.0,
            height: self.size.1,
            t: self.phases_at(k),
            depth_tolerance: DEPTH_TOLERANCE,
            motion_scale: self.motion_scale(),
            depth_inverted: self.inverted,
            prev_step: if k >= 2 { 1.0 } else { 0.0 },
        }
    }

    /// The vector scale the kernels use: the case's, grown from the render
    /// size to the colour's, as `Shape::args` grows it.
    fn motion_scale(&self) -> [f32; 2] {
        let (w, h) = self.input_size();
        [
            self.motion_scale * (self.size.0 as f32 / w as f32),
            self.motion_scale * (self.size.1 as f32 / h as f32),
        ]
    }
}

/// `scene` at `size` at 4x, its inputs as plain as the generator takes them.
fn plain(scene: Picture, size: (u32, u32)) -> Case {
    Case {
        scene,
        size,
        phases: &FOUR_X,
        inverted: false,
        motion_scale: 1.0,
        half_motion: false,
        composited_ui: false,
        depth_format: format::R32_FLOAT,
        colour_format: format::RGBA8_UNORM,
        render: None,
        padded_depth: false,
        output: None,
        writable_output: false,
        frames: FRAMES,
        cut: None,
        other: (&[], &[]),
    }
}

/// Every scene at every size at 4x, then the other phase counts, inverted
/// depth, scaled vectors and half-float vectors on one scene each, and the
/// rules the scenes leave alone.
fn cases() -> Vec<Case> {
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
        inverted: true,
        ..plain(Picture::Scene(Scene::Plain), SIZES[0])
    });
    // Every frame as D3DMetal hands it: BGRA8, the UI composited, depth with
    // stencil.
    cases.push(Case {
        colour_format: format::BGRA8_UNORM,
        composited_ui: true,
        depth_format: format::DEPTH32_FLOAT_STENCIL8,
        ..plain(Picture::Scene(Scene::Banner), SIZES[1])
    });
    // The other colour formats. A 2-bit alpha holds no translucent UI layer,
    // so the 10-bit ones have the UI composited.
    for (colour_format, composited_ui, scene) in [
        (format::RGB10A2_UNORM, true, Scene::Hard),
        (format::BGR10A2_UNORM, true, Scene::Plain),
        (format::RGBA16_UNORM, false, Scene::Hard),
        (format::RGBA16_FLOAT, false, Scene::Foliage),
        (format::RGBA32_FLOAT, false, Scene::Smoke),
    ] {
        cases.push(Case {
            colour_format,
            composited_ui,
            ..plain(Picture::Scene(scene), SIZES[0])
        });
    }
    // Depth and vectors at a render size: 2/3 with jitter that puts no
    // centre on a texel line, 1/2 with none (half the centres on one),
    // and as D3DMetal hands them, half-float with depth and stencil.
    let render = |size, jitter| Some(Render { size, jitter });
    cases.push(Case {
        render: render((431, 242), [0.3, -0.2]),
        ..plain(Picture::Scene(Scene::Hard), SIZES[1])
    });
    cases.push(Case {
        render: render((320, 180), [0.0, 0.0]),
        inverted: true,
        ..plain(Picture::Scene(Scene::Plain), SIZES[0])
    });
    cases.push(Case {
        render: render((427, 240), [-0.35, 0.15]),
        half_motion: true,
        composited_ui: true,
        colour_format: format::BGRA8_UNORM,
        depth_format: format::DEPTH32_FLOAT_STENCIL8,
        ..plain(Picture::Scene(Scene::Banner), SIZES[0])
    });
    // A game's own shape: rendered at 1003/1728 of the colour into vectors
    // a texel narrower than the depth, the colour scaled by 1920/1728 to
    // the output with the UI composited there, 10-bit as it hands them.
    cases.push(Case {
        render: render((372, 209), [-0.125, -0.28]),
        padded_depth: true,
        output: Some((711, 400)),
        writable_output: true,
        half_motion: true,
        inverted: true,
        composited_ui: true,
        colour_format: format::RGB10A2_UNORM,
        depth_format: format::DEPTH32_FLOAT_STENCIL8,
        ..plain(Picture::Scene(Scene::Banner), SIZES[0])
    });
    // A larger output with no UI, and with a UI layer of its own, depth
    // padded at the colour's own size.
    cases.push(Case {
        padded_depth: true,
        output: Some((800, 451)),
        ..plain(Picture::Scene(Scene::Rain), SIZES[1])
    });
    cases.push(Case {
        output: Some((800, 450)),
        ..plain(Picture::Rules, SIZES[0])
    });
    // A HUD in the colour, found after PERSISTENCE frames and then kept for
    // two more: at 4x, at 2x, and with depth and vectors at a render size.
    let found = Case {
        frames: u32::from(model::hud::PERSISTENCE) + 4,
        ..plain(Picture::Hud, SIZES[1])
    };
    cases.push(Case {
        phases: &TWO_X,
        ..found
    });
    cases.push(Case {
        render: render((320, 180), [0.0, 0.0]),
        ..found
    });
    // Found, then a cut: the finder starts afresh, and finds it again.
    cases.push(Case {
        frames: HUD_CUT + u32::from(model::hud::PERSISTENCE) + 3,
        cut: Some(HUD_CUT),
        ..found
    });
    cases.push(found);
    // Shown, hidden for a frame, shown again: found only where the hidden
    // frame did not start the count over.
    cases.push(Case {
        frames: HUD_BLINK.len() as u32,
        ..plain(Picture::HudBlink, SIZES[1])
    });
    // A soft-shadowed composited UI over a pan, at the colour's size and
    // scaled to a larger output as a game's shape is, and over a still
    // camera.
    cases.push(Case {
        frames: SHADOW_FADE.len() as u32,
        composited_ui: true,
        ..plain(Picture::SoftShadow, SIZES[1])
    });
    cases.push(Case {
        frames: SHADOW_FADE.len() as u32,
        composited_ui: true,
        output: Some((711, 400)),
        colour_format: format::RGB10A2_UNORM,
        ..plain(Picture::SoftShadow, SIZES[0])
    });
    cases.push(Case {
        composited_ui: true,
        ..plain(Picture::SoftShadowStill, SIZES[0])
    });
    // Found while the camera pans, held while it is still, then gone while
    // what was under it changes in place.
    cases.push(Case {
        frames: HUD_STOP + HUD_HELD + 5,
        ..plain(Picture::HudGone, SIZES[1])
    });
    cases.push(plain(Picture::Reveal, SIZES[0]));
    // Four phases: the fourth made in a run of its own.
    cases.push(Case {
        phases: &REFILLED_FOUR_X,
        ..plain(Picture::Scene(Scene::Hard), SIZES[1])
    });
    cases.push(Case {
        phases: &REFILLED_FOUR_X,
        composited_ui: true,
        ..plain(Picture::Scene(Scene::Banner), SIZES[1])
    });
    // The HUD found laid over the fourth phase too.
    cases.push(Case {
        phases: &REFILLED_FOUR_X,
        frames: u32::from(model::hud::PERSISTENCE) + 4,
        ..plain(Picture::Hud, SIZES[1])
    });
    // A kept UI laid over the fourth phase as fit in the first run.
    cases.push(Case {
        phases: &REFILLED_FOUR_X,
        frames: SHADOW_FADE.len() as u32,
        composited_ui: true,
        ..plain(Picture::SoftShadow, SIZES[1])
    });
    // A surface stretching by the footprint's vector limit.
    cases.push(plain(Picture::Stretch, SIZES[1]));
    cases
}

/// Bytes per texel of a colour format the generator takes.
fn colour_bytes(f: u64) -> usize {
    match f {
        format::RGBA16_UNORM | format::RGBA16_FLOAT => EIGHT,
        format::RGBA32_FLOAT => 16,
        _ => FOUR,
    }
}

/// Largest values of 10-bit and 2-bit unsigned normalised channels.
const TEN_BITS: f32 = 1023.0;
const TWO_BITS: f32 = 3.0;
/// Largest value of an 8-bit channel, which the scenes and the model use.
const BYTE: f32 = 255.0;

/// `v` in [0, max] of `bits`-bit unsigned normalised, from a byte.
fn unorm(v: u8, max: f32) -> u32 {
    (f32::from(v) * max / BYTE).round() as u32
}

/// A byte from `v`, an unsigned normalised value up to `max`.
fn byte(v: u32, max: f32) -> u8 {
    (v as f32 * BYTE / max).round() as u8
}

/// A byte from a float channel, clamped to [0, 1].
fn float_byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * BYTE).round() as u8
}

/// RGBA bytes as `f` stores them.
fn encode(f: u64, texels: &[[u8; 4]]) -> Vec<u8> {
    let packed = |[r, g, b, a]: [u8; 4], swap: bool| {
        let (r, b) = if swap { (b, r) } else { (r, b) };
        let word = unorm(r, TEN_BITS)
            | unorm(g, TEN_BITS) << 10
            | unorm(b, TEN_BITS) << 20
            | unorm(a, TWO_BITS) << 30;
        word.to_le_bytes()
    };
    texels
        .iter()
        .flat_map(|&[r, g, b, a]| -> Vec<u8> {
            match f {
                format::BGRA8_UNORM => vec![b, g, r, a],
                format::RGB10A2_UNORM => packed([r, g, b, a], false).to_vec(),
                format::BGR10A2_UNORM => packed([r, g, b, a], true).to_vec(),
                format::RGBA16_UNORM => [r, g, b, a]
                    .iter()
                    .flat_map(|&c| (u16::from(c) * 257).to_le_bytes())
                    .collect(),
                format::RGBA16_FLOAT => [r, g, b, a]
                    .iter()
                    .flat_map(|&c| rounded_half(f32::from(c) / BYTE).to_le_bytes())
                    .collect(),
                format::RGBA32_FLOAT => floats([r, g, b, a].iter().map(|&c| f32::from(c) / BYTE)),
                _ => vec![r, g, b, a],
            }
        })
        .collect()
}

/// RGBA bytes from texels `f` stores.
fn decode(f: u64, bytes: &[u8]) -> Vec<u8> {
    bytes
        .chunks_exact(colour_bytes(f))
        .flat_map(|t| -> [u8; 4] {
            let word = |i: usize| u32::from_le_bytes([t[i], t[i + 1], t[i + 2], t[i + 3]]);
            let short = |i: usize| u16::from_le_bytes([t[2 * i], t[2 * i + 1]]);
            let ten = |w: u32, at: u32| byte((w >> at) & 0x3ff, TEN_BITS);
            match f {
                format::BGRA8_UNORM => [t[2], t[1], t[0], t[3]],
                format::RGB10A2_UNORM => {
                    let w = word(0);
                    [ten(w, 0), ten(w, 10), ten(w, 20), byte(w >> 30, TWO_BITS)]
                }
                format::BGR10A2_UNORM => {
                    let w = word(0);
                    [ten(w, 20), ten(w, 10), ten(w, 0), byte(w >> 30, TWO_BITS)]
                }
                format::RGBA16_UNORM => [0, 1, 2, 3].map(|i| byte(u32::from(short(i)), 65535.0)),
                format::RGBA16_FLOAT => [0, 1, 2, 3].map(|i| float_byte(from_half(short(i)))),
                format::RGBA32_FLOAT => {
                    [0, 1, 2, 3].map(|i| float_byte(f32::from_bits(word(4 * i))))
                }
                _ => [t[0], t[1], t[2], t[3]],
            }
        })
        .collect()
}

/// `v`, from 0 to 1, as the nearest IEEE half (ties to even). The colours
/// are 0 or at least 1/255, so every half is normal or zero.
fn rounded_half(v: f32) -> u16 {
    /// A half's exponent bias, less a float's.
    const REBIAS: i32 = 127 - 15;
    /// Mantissa bits a half drops, and half of what they weigh.
    const DROPPED: u32 = 13;
    const TIE: u32 = 1 << (DROPPED - 1);
    if v == 0.0 {
        return 0;
    }
    let bits = v.to_bits();
    let exponent = ((bits >> 23) & 0xff) as i32 - REBIAS;
    assert!((1..31).contains(&exponent), "{v} is no normal half");
    let mantissa = bits & 0x7f_ffff;
    let mut half = ((exponent as u32) << 10) | (mantissa >> DROPPED);
    let rest = mantissa & ((1 << DROPPED) - 1);
    if rest > TIE || (rest == TIE && half & 1 == 1) {
        half += 1;
    }
    half as u16
}

/// The float a normal or zero half stands for.
fn from_half(h: u16) -> f32 {
    /// A half's exponent bias, less a float's.
    const REBIAS: u32 = 127 - 15;
    let exponent = u32::from(h >> 10) & 0x1f;
    let mantissa = u32::from(h) & 0x3ff;
    if exponent == 0 {
        return mantissa as f32 / (1 << 24) as f32;
    }
    f32::from_bits(((exponent + REBIAS) << 23) | (mantissa << 13))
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
    fn texture(&self, size: (u32, u32), format: u64) -> Result<Object<dyn MTLTexture>> {
        self.texture_for(size, format, MTLTextureUsage::ShaderRead)
    }

    /// [`Gpu::texture`] with this usage.
    fn texture_for(
        &self,
        (w, h): (u32, u32),
        format: u64,
        usage: MTLTextureUsage,
    ) -> Result<Object<dyn MTLTexture>> {
        // SAFETY: a plain 2D descriptor of a nonzero size.
        let descriptor = unsafe {
            MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                MTLPixelFormat(format as usize),
                w as usize,
                h as usize,
                false,
            )
        };
        descriptor.setUsage(usage);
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

/// The texture's texels as RGBA bytes.
fn download(texture: &ProtocolObject<dyn MTLTexture>, size: (u32, u32)) -> Vec<u8> {
    let f = texture.pixelFormat().0 as u64;
    let texel = colour_bytes(f);
    let mut bytes = vec![0u8; size.0 as usize * size.1 as usize * texel];
    // SAFETY: the texture is shared, 2D, of `size` and of `texel`-byte
    // texels, and no GPU work on it is in flight; `bytes` holds all of it.
    unsafe {
        texture.getBytes_bytesPerRow_fromRegion_mipmapLevel(
            NonNull::new_unchecked(bytes.as_mut_ptr()).cast(),
            size.0 as usize * texel,
            region(size),
            0,
        );
    }
    decode(f, &bytes)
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
    let colours = case.colour_format;
    let colour = gpu.texture(size, colours)?;
    let input = case.input_size();
    let depth_size = case.depth_size();
    let depth = gpu.texture(depth_size, case.depth_format)?;
    let staging = gpu.buffer(depth_size.0 as usize * depth_size.1 as usize * FOUR)?;
    let motion = gpu.texture(input, motion_format)?;
    let out = case.output_size();
    let usage = if case.writable_output {
        MTLTextureUsage::ShaderRead | MTLTextureUsage::ShaderWrite
    } else {
        MTLTextureUsage::ShaderRead
    };
    let outputs = [
        gpu.texture_for(out, colours, usage)?,
        gpu.texture_for(out, colours, usage)?,
        gpu.texture_for(out, colours, usage)?,
        gpu.texture_for(out, colours, usage)?,
    ];
    // The first phase copied out once more, into another output.
    let again = gpu.texture(out, colours)?;
    let ui = match case.ui(0) {
        Some(_) => Some(gpu.texture(out, colours)?),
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
        .chain([&again])
    {
        own.addAllocation(ProtocolObject::from_ref(&**texture));
    }
    own.addAllocation(ProtocolObject::from_ref(&*staging));
    own.commit();

    let kernels = Kernels::new(&gpu.device).map_err(|e| format!("{e:?}"))?;
    let mut kernels = Some(kernels);
    let mut generator: Option<Generator> = None;
    let mut made = Vec::new();
    for k in 0..case.frames {
        let scene = case.handed(k);
        let texel = colour_bytes(colours);
        upload(&colour, size, &encode(colours, &scene.colour), texel);
        if let (Some(ui), Some(texels)) = (&ui, case.ui(k)) {
            upload(ui, out, &encode(colours, &texels), texel);
        }
        let depths = case.padded(&scene.depth);
        if format::depth_format(case.depth_format) {
            gpu.upload_depth(&depth, &staging, &own, depth_size, &depths)?;
        } else {
            upload(&depth, depth_size, &floats(depths.iter().copied()), FOUR);
        }
        if case.half_motion {
            let halves: Vec<u8> = scene
                .motion
                .iter()
                .flatten()
                .flat_map(|v| half(*v).to_le_bytes())
                .collect();
            upload(&motion, input, &halves, FOUR);
        } else {
            upload(
                &motion,
                input,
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
            // As D3DMetal hands it: MetalFX's offset, the negative of
            // where the samples were taken.
            jitter: case
                .render
                .map_or((0.0, 0.0), |r| (-r.jitter[0], -r.jitter[1])),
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
        if case.cut == Some(k) {
            g.reset();
        }
        let encoder = gpu.begin(&[g.residency(), &own])?;
        let mut encode = || -> Result<bool> {
            let generated = g
                .generate(&encoder, &frame, case.phases_at(k))
                .map_err(|e| format!("{e:?}"))?;
            if generated {
                for (i, output) in outputs.iter().take(case.phases_at(k).len()).enumerate() {
                    g.copy_out(&encoder, i, output)
                        .map_err(|e| format!("{e:?}"))?;
                }
                g.copy_out(&encoder, 0, &again)
                    .map_err(|e| format!("{e:?}"))?;
            }
            Ok(generated)
        };
        let encoded = encode();
        let generated = *encoded.as_ref().unwrap_or(&false);
        gpu.finish(&encoder, encoded.map(|_| ()))?;
        assert_eq!(
            generated,
            k > 0 && case.cut != Some(k),
            "{}: frame {k}",
            case.name()
        );
        if generated && case.ui(k).is_none() {
            // Each frame's lists start afresh: the evidence's emptied after
            // it ran, the mask's holding each tile once.
            let (look, mut mask) = g.hud_lists();
            let listed = mask.len();
            mask.sort_unstable();
            mask.dedup();
            assert_eq!(look, 0, "{}: frame {k}: the evidence's list", case.name());
            assert_eq!(
                mask.len(),
                listed,
                "{}: frame {k}: the mask's list",
                case.name()
            );
        }
        if generated {
            assert!(
                download(&again, out) == download(&outputs[0], out),
                "{}: frame {k}: the first phase copied out again differs",
                case.name()
            );
            made.push(
                outputs
                    .iter()
                    .take(case.phases_at(k).len())
                    .map(|o| download(o, out))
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
        let cuts = usize::from(case.cut.is_some());
        assert_eq!(
            made.len(),
            case.frames as usize - 1 - cuts,
            "{}",
            case.name()
        );
        // Without a UI layer the generator finds the HUD, frame after frame.
        let (width, height) = case.size;
        let mut hud = Hud::with_render_size(width, height, case.input_size());
        let mut kept = vec![false; width as usize * height as usize];
        let mut ever_found = false;
        // The k the generator keeps for a composited UI, as the model fits it.
        let mut estimates = Vec::new();
        let mut made = made.iter();
        for k in 1..case.frames {
            // A cut makes nothing, and the finder starts afresh there.
            if case.cut == Some(k) {
                hud.reset();
                kept.fill(false);
                continue;
            }
            let phases = made.next().expect("a generate per frame but the cut");
            let ui = case.ui(k);
            // The generator keeps the UI it laid in the last generate: none
            // on the first frame or just after a cut.
            let previous_ui = (k >= 2 && case.cut != Some(k - 1))
                .then(|| case.ui(k - 1))
                .flatten();
            let (previous, current) = (case.model_frame(k - 1), case.model_frame(k));
            let found = ui
                .is_none()
                .then(|| hud.update(&previous, &current, case.motion_scale()));
            let model_ui = match (&ui, &found) {
                (Some(texels), _) => Some(case.model_ui(
                    texels,
                    previous_ui.as_deref().map(|ui| KeptUi {
                        ui,
                        estimates: &estimates,
                    }),
                )),
                (None, Some(found)) => Some(Ui::Found {
                    current: found,
                    previous: &kept,
                }),
                (None, None) => None,
            };
            let args = case.args(k);
            let expected = match case.output {
                None => model::generate(&previous, &current, model_ui, &args),
                Some(output) => {
                    // The HUD found is laid at the colour's size, a UI
                    // layer at the output's.
                    let (made, scaled) = match model_ui {
                        found @ Some(Ui::Found { .. }) => (found, None),
                        given => (None, given),
                    };
                    model::scale::scale(
                        &model::generate(&previous, &current, made, &args),
                        case.size,
                        output,
                        scaled,
                        &current.colour,
                        &previous.colour,
                    )
                }
            };
            if let (Picture::SoftShadow, Some(whole)) = (case.scene, &ui) {
                soft_shadow_is_unmixed(&case, k, (&previous, &current), &args, whole, &expected);
            }
            let next = model_ui.map(|ui| {
                model::scale::estimates(
                    ui,
                    case.size,
                    case.output_size(),
                    &current.colour,
                    &previous.colour,
                )
            });
            estimates = next.unwrap_or_default();
            if let Some(found) = found {
                ever_found |= found.contains(&true);
                kept = found;
            }
            assert_eq!(phases.len(), expected.len(), "{}", case.name());
            for (i, (phase, want)) in phases.iter().zip(&expected).enumerate() {
                let (count, named) = compare(phase, want, case.output_size().0);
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
        // The HUD picture's elements were found, so its phases checked the
        // finder's work, not only an empty mask.
        if case.scene == Picture::HudGone {
            assert!(ever_found, "{}: the HUD was never found", case.name());
            let (xs, ys, _) = &HUD_ELEMENTS[HUD_STAYS];
            let stays =
                |i: usize| xs.contains(&(i as u32 % width)) && ys.contains(&(i as u32 / width));
            assert!(
                kept.iter().enumerate().all(|(i, &k)| k == stays(i)),
                "{}: a ghost of the HUD held, or the HUD that stays went",
                case.name()
            );
        }
        // The elements' right columns started over at the hidden frame, and
        // their left ones did not or started later.
        if case.scene == Picture::HudBlink {
            for (xs, ys, _) in [&HUD_ELEMENTS[0], &HUD_ELEMENTS[2]] {
                let at = |x: u32| (ys.start * width + x) as usize;
                assert!(kept[at(xs.start)], "{}: left not found", case.name());
                assert!(!kept[at(xs.end - 1)], "{}: right found", case.name());
            }
        }
        if case.scene == Picture::Hud {
            for (xs, ys, _) in &HUD_ELEMENTS {
                for y in ys.clone() {
                    for x in xs.clone() {
                        let at = (y * width + x) as usize;
                        assert!(kept[at], "{}: ({x}, {y}) not found", case.name());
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
fn a_first_phase_written_into_the_output_is_the_one_copied() {
    let Some(mut gpu) = Gpu::open() else {
        eprintln!("skipped: this Mac's GPU has no Metal 4");
        return;
    };
    for case in cases().into_iter().filter(|c| c.output.is_some()) {
        let copied = Case {
            writable_output: false,
            ..case
        };
        let written = Case {
            writable_output: true,
            ..case
        };
        let (a, b) = (
            generate(&mut gpu, &copied).unwrap(),
            generate(&mut gpu, &written).unwrap(),
        );
        assert!(a == b, "{}: every phase, bit for bit", written.name());
    }
}

/// The sizes a game hands the generator: its output, its colour, its depth
/// and vectors, and whether it composites a UI over the output.
#[derive(Clone, Copy, Debug)]
struct Sizes {
    output: (u32, u32),
    colour: (u32, u32),
    render: (u32, u32),
    ui: bool,
}

/// The textures a game hands for some [`Sizes`], in D3DMetal's formats, and
/// a residency set for them.
struct Handed {
    colour: Object<dyn MTLTexture>,
    depth: Object<dyn MTLTexture>,
    motion: Object<dyn MTLTexture>,
    ui: Option<Object<dyn MTLTexture>>,
    output: Object<dyn MTLTexture>,
    residency: Retained<ProtocolObject<dyn MTLResidencySet>>,
}

impl Handed {
    fn new(gpu: &Gpu, sizes: Sizes) -> Result<Self> {
        let colours = format::RGB10A2_UNORM;
        let writable = MTLTextureUsage::ShaderRead | MTLTextureUsage::ShaderWrite;
        let handed = Self {
            colour: gpu.texture(sizes.colour, colours)?,
            depth: gpu.texture(sizes.render, format::DEPTH32_FLOAT_STENCIL8)?,
            motion: gpu.texture(sizes.render, format::RG16_FLOAT)?,
            ui: sizes
                .ui
                .then(|| gpu.texture(sizes.output, colours))
                .transpose()?,
            output: gpu.texture_for(sizes.output, colours, writable)?,
            residency: gpu
                .device
                .newResidencySetWithDescriptor_error(&MTLResidencySetDescriptor::new())
                .map_err(|e| e.to_string())?,
        };
        for texture in [
            &handed.colour,
            &handed.depth,
            &handed.motion,
            &handed.output,
        ]
        .into_iter()
        .chain(&handed.ui)
        {
            handed
                .residency
                .addAllocation(ProtocolObject::from_ref(&**texture));
        }
        handed.residency.commit();
        Ok(handed)
    }

    fn frame(&self) -> Frame<'_> {
        Frame {
            colour: &self.colour,
            depth: &self.depth,
            motion: &self.motion,
            ui: self.ui.as_deref(),
            output: &self.output,
            motion_scale: (1.0, 1.0),
            jitter: (0.0, 0.0),
            depth_inverted: true,
            ui_composited: true,
        }
    }
}

/// A generator for what `handed` holds, past its first frame, which makes
/// the kept UI where there is one.
fn first_frame(gpu: &mut Gpu, kernels: Kernels, handed: &Handed) -> Result<Generator> {
    let frame = handed.frame();
    let mut generator =
        Generator::new(&gpu.device, kernels, &frame).map_err(|e| format!("{e:?}"))?;
    let encoder = gpu.begin(&[generator.residency(), &handed.residency])?;
    let encoded = generator
        .generate(&encoder, &frame, &TWO_X)
        .map(|_| ())
        .map_err(|e| format!("{e:?}").into());
    gpu.finish(&encoder, encoded)?;
    Ok(generator)
}

#[test]
fn a_replaced_generator_frees_its_memory() {
    /// Times the shapes are gone through: memory a generator kept would
    /// grow with each.
    const ROUNDS: usize = 3;
    /// Least share in a hundred of what the generator says it owns that the
    /// device must count as held: the device packs its smallest textures
    /// into pages they would each round up to alone.
    const COUNTED: usize = 99;
    let Some(mut gpu) = Gpu::open() else {
        eprintln!("skipped: this Mac's GPU has no Metal 4");
        return;
    };
    let kernels = Kernels::new(&gpu.device).unwrap();
    // As a game changes resolution or scaling: the colour at the output's
    // size, then scaled to it with a UI, at two sizes.
    let shapes = [
        Sizes {
            output: (640, 360),
            colour: (640, 360),
            render: (640, 360),
            ui: false,
        },
        Sizes {
            output: (711, 400),
            colour: (640, 360),
            render: (372, 209),
            ui: true,
        },
        Sizes {
            output: (1280, 720),
            colour: (1152, 648),
            render: (669, 376),
            ui: true,
        },
    ];
    let handed: Vec<Handed> = shapes
        .iter()
        .map(|s| Handed::new(&gpu, *s).unwrap())
        .collect();
    // Once first, so that what the queue keeps for itself is counted in
    // the start.
    drop(first_frame(&mut gpu, kernels.clone(), &handed[0]).unwrap());
    let start = gpu.device.currentAllocatedSize();
    for _ in 0..ROUNDS {
        for (sizes, handed) in shapes.iter().zip(&handed) {
            let generator = first_frame(&mut gpu, kernels.clone(), handed).unwrap();
            let held = gpu.device.currentAllocatedSize() - start;
            let owns = generator.allocated();
            assert!(
                owns > 0 && held * 100 >= owns * COUNTED && held <= owns,
                "{sizes:?}: owns {owns} bytes, the device holds {held}"
            );
            drop(generator);
            assert_eq!(
                gpu.device.currentAllocatedSize(),
                start,
                "{sizes:?}: memory left after the generator went"
            );
        }
    }
}

/// A refilled 4x batch's first three phases, and its last.
const REFILLED_FIRST: [f32; 3] = [REFILLED_FOUR_X[0], REFILLED_FOUR_X[1], REFILLED_FOUR_X[2]];
const REFILLED_LAST: [f32; 1] = [REFILLED_FOUR_X[3]];

#[test]
fn a_refills_fourth_phase_is_that_phase_made_alone() {
    let Some(mut gpu) = Gpu::open() else {
        let required = std::env::var_os(REQUIRE_METAL4).is_some_and(|v| v == "1");
        assert!(
            !required,
            "this Mac's GPU has no Metal 4, and {REQUIRE_METAL4}=1 says it has"
        );
        eprintln!("skipped: this Mac's GPU has no Metal 4");
        return;
    };
    // The fourth phase is made in a run of its own, after the first three:
    // it must come out as it does from a generate of that phase alone, its
    // samples curved through the frame before as there, and the first three
    // as a generate of those three.
    let case = |phases: &'static [f32]| Case {
        phases,
        ..plain(Picture::Turn, SIZES[1])
    };
    let four = generate(&mut gpu, &case(&REFILLED_FOUR_X)).unwrap();
    let first = generate(&mut gpu, &case(&REFILLED_FIRST)).unwrap();
    let last = generate(&mut gpu, &case(&REFILLED_LAST)).unwrap();
    for (k, ((four, first), last)) in (1..).zip(four.iter().zip(&first).zip(&last)) {
        assert!(
            four[..3] == first[..],
            "frames {} to {k}: the first three phases",
            k - 1
        );
        assert!(
            four[3] == last[0],
            "frames {} to {k}: the fourth phase",
            k - 1
        );
    }
}

/// Frames of a sequence that are refilled or drained batches, among plain
/// 4x ones: the frame after each is a plain batch, made with whatever the
/// one before left in the generator.
const OTHER_AT: [u32; 2] = [1, 3];
/// Frames of the HUD's sequence that are refilled or drained batches: one
/// while it is found, one while it is held, one after it is gone.
const OTHER_AT_HUD: [u32; 3] = [2, HUD_STOP + 1, HUD_STOP + HUD_HELD + 2];
/// The frame a sequence is cut at, right after a refilled batch.
const CUT_AFTER: u32 = 2;

/// Each generated frame's number in `case`, in the order generate returns
/// them: from the second, but the cut.
fn generated(case: &Case) -> Vec<u32> {
    (1..case.frames).filter(|k| case.cut != Some(*k)).collect()
}

#[test]
fn a_refill_among_plain_batches_is_its_phases_made_alone_and_leaves_nothing_behind() {
    let Some(mut gpu) = Gpu::open() else {
        let required = std::env::var_os(REQUIRE_METAL4).is_some_and(|v| v == "1");
        assert!(
            !required,
            "this Mac's GPU has no Metal 4, and {REQUIRE_METAL4}=1 says it has"
        );
        eprintln!("skipped: this Mac's GPU has no Metal 4");
        return;
    };
    // Plain 4x batches with refilled ones among them: across frames (the
    // planes are cleared once, before the first), with the UI composited
    // and the HUD finder's state kept, and with a cut right after one.
    let sequences = [
        Case {
            other: (&OTHER_AT, &[]),
            ..plain(Picture::Turn, SIZES[1])
        },
        Case {
            other: (&OTHER_AT, &[]),
            composited_ui: true,
            ..plain(Picture::Scene(Scene::Banner), SIZES[1])
        },
        Case {
            other: (&OTHER_AT_HUD, &[]),
            frames: HUD_STOP + HUD_HELD + 5,
            ..plain(Picture::HudGone, SIZES[1])
        },
        Case {
            other: (&OTHER_AT, &[]),
            cut: Some(CUT_AFTER),
            ..plain(Picture::Turn, SIZES[1])
        },
    ];
    for sequence in sequences {
        let with = |phases: &'static [f32]| Case {
            other: (sequence.other.0, phases),
            ..sequence
        };
        let name = with(&REFILLED_FOUR_X).name();
        let four = generate(&mut gpu, &with(&REFILLED_FOUR_X)).unwrap();
        let first = generate(&mut gpu, &with(&REFILLED_FIRST)).unwrap();
        let last = generate(&mut gpu, &with(&REFILLED_LAST)).unwrap();
        let frames = generated(&sequence);
        assert_eq!(four.len(), frames.len(), "{name}");
        for (k, ((four, first), last)) in frames.iter().zip(four.iter().zip(&first).zip(&last)) {
            if sequence.other.0.contains(k) {
                assert!(
                    four[..3] == first[..],
                    "{name}: frame {k}: the first three phases"
                );
                assert!(four[3] == last[0], "{name}: frame {k}: the fourth phase");
            } else {
                assert!(
                    four == first,
                    "{name}: frame {k}: a plain batch after a refill"
                );
            }
        }
    }
}

#[test]
fn a_drained_batch_leaves_nothing_behind_for_the_plain_ones_after() {
    let Some(mut gpu) = Gpu::open() else {
        let required = std::env::var_os(REQUIRE_METAL4).is_some_and(|v| v == "1");
        assert!(
            !required,
            "this Mac's GPU has no Metal 4, and {REQUIRE_METAL4}=1 says it has"
        );
        eprintln!("skipped: this Mac's GPU has no Metal 4");
        return;
    };
    // A drained batch is one run of three phases, its last at the real
    // frame itself; the plain batches after it come out as after a plain
    // one. Plain's edges move at different depths, so what a drain left in
    // the planes would win a landing the next frame; Banner composites a
    // UI, so what it left of the UI would show.
    let sequences = [
        Case {
            other: (&OTHER_AT, &DRAINED_FOUR_X),
            ..plain(Picture::Scene(Scene::Plain), SIZES[1])
        },
        Case {
            other: (&OTHER_AT, &DRAINED_FOUR_X),
            composited_ui: true,
            ..plain(Picture::Scene(Scene::Banner), SIZES[1])
        },
    ];
    for sequence in sequences {
        let name = sequence.name();
        let drained = generate(&mut gpu, &sequence).unwrap();
        let plain_only = generate(
            &mut gpu,
            &Case {
                other: (&[], &[]),
                ..sequence
            },
        )
        .unwrap();
        for (k, (drained, plain_only)) in generated(&sequence)
            .iter()
            .zip(drained.iter().zip(&plain_only))
        {
            if !sequence.other.0.contains(k) {
                assert!(
                    drained == plain_only,
                    "{name}: frame {k}: a plain batch after a drained one"
                );
            }
        }
    }
}

/// The layer's Metal work in a test: the encode at hand, if any, and a
/// marker the GPU is past once the test has waited for the work that wrote
/// it.
struct OnGpu<'a> {
    gpu: &'a Gpu,
    kernels: &'a Kernels,
    frame: Frame<'a>,
    encoder: Option<&'a ProtocolObject<dyn MTL4ComputeCommandEncoder>>,
    /// The last value signalled, and the last the GPU is known past.
    marker: &'a mut (u64, u64),
    clock: Duration,
}

impl OnGpu<'_> {
    fn encoder(
        &self,
    ) -> std::result::Result<&ProtocolObject<dyn MTL4ComputeCommandEncoder>, layer::Failure> {
        self.encoder.ok_or(layer::Failure::Failed)
    }
}

impl Backend for OnGpu<'_> {
    type Generator = Generator;
    type Key = ();

    fn key(&mut self) {}
    fn create(&mut self) -> std::result::Result<Generator, layer::Failure> {
        Generator::new(&self.gpu.device, self.kernels.clone(), &self.frame)
            .map_err(|_| layer::Failure::Failed)
    }
    fn set_inputs(&mut self, generator: &mut Generator) -> std::result::Result<(), layer::Failure> {
        if generator.fits(&self.frame) {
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
    ) -> std::result::Result<bool, layer::Failure> {
        let encoder = self.encoder()?;
        self.gpu
            .command_buffer
            .useResidencySet(generator.residency());
        generator
            .generate(encoder, &self.frame, phases)
            .map_err(|_| layer::Failure::Failed)
    }
    fn copy_out(
        &mut self,
        generator: &mut Generator,
        phase: usize,
    ) -> std::result::Result<(), layer::Failure> {
        let encoder = self.encoder()?;
        generator
            .copy_out(encoder, phase, self.frame.output)
            .map_err(|_| layer::Failure::Failed)
    }
    fn copy_extra(
        &mut self,
        _: &mut Generator,
        _: usize,
    ) -> std::result::Result<(), layer::Failure> {
        unreachable!("the test asks for no refill")
    }
    fn signal(&mut self, value: u64) -> bool {
        self.marker.0 = value;
        self.encoder.is_some()
    }
    fn completed(&mut self) -> Option<u64> {
        Some(self.marker.1)
    }
    fn wait(&mut self, _value: u64, _timeout: Duration) -> bool {
        false
    }
    fn note(&mut self, _event: Event) {}
    fn clock(&mut self) -> Duration {
        self.clock
    }
}

#[test]
fn a_generator_idle_for_its_time_frees_its_memory() {
    /// Real 4x frames before frame generation goes off: the first is kept,
    /// the second generates.
    const FRAMES: usize = 2;
    let Some(mut gpu) = Gpu::open() else {
        eprintln!("skipped: this Mac's GPU has no Metal 4");
        return;
    };
    let kernels = Kernels::new(&gpu.device).unwrap();
    let handed = Handed::new(
        &gpu,
        Sizes {
            output: (711, 400),
            colour: (640, 360),
            render: (372, 209),
            ui: true,
        },
    )
    .unwrap();
    drop(first_frame(&mut gpu, kernels.clone(), &handed).unwrap());
    let start = gpu.device.currentAllocatedSize();
    let mut layer = Layer::default();
    let mut marker = (0, 0);
    for _ in 0..FRAMES {
        for index in 1..=FOUR_X.len() as u32 {
            let encoder = gpu.begin(&[&handed.residency]).unwrap();
            let call = Call {
                count: Some(FOUR_X.len() as u32),
                index: Some(index),
                mvec_jittered: None,
                reset: false,
                seen: Seen::default(),
                ask: Ask::Nothing,
            };
            let mut backend = OnGpu {
                gpu: &gpu,
                kernels: &kernels,
                frame: handed.frame(),
                encoder: Some(&encoder),
                marker: &mut marker,
                clock: Duration::ZERO,
            };
            layer.evaluate(&mut backend, call);
            gpu.finish(&encoder, Ok(())).unwrap();
            marker.1 = marker.0;
        }
    }
    assert!(layer.has_generator());
    assert!(gpu.device.currentAllocatedSize() > start);
    // Frame generation off: no call comes, only the game's frames.
    let mut backend = OnGpu {
        gpu: &gpu,
        kernels: &kernels,
        frame: handed.frame(),
        encoder: None,
        marker: &mut marker,
        clock: IDLE_RETIRE,
    };
    layer.idle(&mut backend);
    assert_eq!((layer.has_generator(), layer.retired()), (false, 0));
    assert_eq!(
        gpu.device.currentAllocatedSize(),
        start,
        "memory left after the idle generator went"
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
    assert!(cases.iter().any(|c| c.scene == Picture::Reveal));
    assert!(cases.iter().any(|c| c.composited_ui));
    for depth in [
        format::DEPTH16_UNORM,
        format::DEPTH32_FLOAT,
        format::DEPTH32_FLOAT_STENCIL8,
    ] {
        assert!(cases.iter().any(|c| c.depth_format == depth), "{depth}");
    }
    for count in 1..=4 {
        assert!(cases.iter().any(|c| c.phases.len() == count), "{count}");
    }
    let finds = |c: &&Case| c.scene == Picture::Hud;
    assert!(cases.iter().filter(finds).any(|c| c.phases.len() == 1));
    assert!(cases.iter().filter(finds).any(|c| c.render.is_some()));
    assert!(cases.iter().any(|c| c.scene == Picture::HudGone));
    assert!(cases.iter().any(|c| c.scene == Picture::HudBlink));
    assert!(cases.iter().filter(finds).any(|c| c.cut.is_some()));
    let rendered = |c: &&Case| c.render.is_some();
    assert!(
        cases
            .iter()
            .filter(rendered)
            .any(|c| c.depth_format == format::R32_FLOAT)
    );
    assert!(
        cases
            .iter()
            .filter(rendered)
            .any(|c| format::depth_format(c.depth_format))
    );
    assert!(cases.iter().filter(rendered).any(|c| c.inverted));
    // A larger output: under no UI, a UI layer and a composited UI, and
    // the game's own shape, depth a texel wider than its vectors.
    let scaled = |c: &&Case| c.output.is_some();
    assert!(cases.iter().filter(scaled).any(|c| c.writable_output));
    assert!(
        cases
            .iter()
            .filter(scaled)
            .any(|c| c.scene.ui(1, 1, 0).is_none())
    );
    assert!(
        cases
            .iter()
            .filter(scaled)
            .any(|c| c.scene.ui(1, 1, 0).is_some() && !c.composited_ui)
    );
    assert!(
        cases
            .iter()
            .filter(scaled)
            .any(|c| c.composited_ui && c.padded_depth && c.render.is_some())
    );
    assert!(
        cases
            .iter()
            .filter(scaled)
            .any(|c| c.padded_depth && c.render.is_none())
    );
    assert!(cases.iter().filter(rendered).any(|c| c.half_motion));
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
    assert_eq!(
        cases[21].name(),
        "banner 646x363 4x composited UI BGRA8Unorm Depth32Float_Stencil8"
    );
    for colour in [
        format::BGRA8_UNORM,
        format::RGB10A2_UNORM,
        format::BGR10A2_UNORM,
        format::RGBA16_UNORM,
        format::RGBA16_FLOAT,
        format::RGBA32_FLOAT,
    ] {
        assert!(cases.iter().any(|c| c.colour_format == colour), "{colour}");
    }
    assert!(
        cases
            .iter()
            .any(|c| c.inverted && c.depth_format == format::DEPTH16_UNORM)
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

    // At a render size: each texel samples the pixel under its jittered
    // centre, with its vector in render pixels.
    let case = cases()
        .into_iter()
        .find(|c| c.render.is_some_and(|r| r.jitter[0] > 0.0) && !c.half_motion)
        .unwrap();
    let render = case.render.unwrap();
    let (w, h) = render.size;
    let scene = case.frame(2);
    let handed = case.handed(2);
    assert_eq!(
        (handed.depth.len(), handed.motion.len()),
        ((w * h) as usize, (w * h) as usize)
    );
    assert_eq!(handed.colour, scene.colour);
    let (x, y) = (100u32, 50u32);
    let under = |i: u32, n: u32, big: u32, j: f32| {
        ((f64::from(i) + 0.5 + f64::from(j)) * f64::from(big) / f64::from(n)).floor() as usize
    };
    let at = under(y, h, case.size.1, render.jitter[1]) * case.size.0 as usize
        + under(x, w, case.size.0, render.jitter[0]);
    let i = (y * w + x) as usize;
    assert_eq!(handed.depth[i], scene.depth[at]);
    assert_eq!(
        handed.motion[i][0],
        scene.motion[at][0] * (w as f32 / case.size.0 as f32)
    );
    // The model's frame is back at the colour's size.
    let model = case.model_frame(2);
    assert_eq!(model.depth.len(), (case.size.0 * case.size.1) as usize);
}

#[test]
fn every_colour_format_round_trips_bytes() {
    let texels: Vec<[u8; 4]> = (0..=255u8).map(|v| [v, 255 - v, v / 2, 255]).collect();
    for f in [
        format::RGBA8_UNORM,
        format::BGRA8_UNORM,
        format::RGB10A2_UNORM,
        format::BGR10A2_UNORM,
        format::RGBA16_UNORM,
        format::RGBA16_FLOAT,
        format::RGBA32_FLOAT,
    ] {
        let bytes = encode(f, &texels);
        assert_eq!(bytes.len(), texels.len() * colour_bytes(f), "{f}");
        assert_eq!(decode(f, &bytes), texels.concat(), "{f}");
    }
    // The channels land where the format keeps them.
    assert_eq!(encode(format::BGRA8_UNORM, &[[1, 2, 3, 4]]), [3, 2, 1, 4]);
    let word = |f| u32::from_le_bytes(encode(f, &[[255, 0, 0, 255]]).try_into().unwrap());
    assert_eq!(word(format::RGB10A2_UNORM), 0x3ff | 3 << 30);
    assert_eq!(word(format::BGR10A2_UNORM), 0x3ff << 20 | 3 << 30);
}

#[test]
fn rounded_halves_are_the_nearest() {
    assert_eq!(rounded_half(1.0), 0x3c00);
    assert_eq!(rounded_half(0.5), 0x3800);
    // 1/3 lies between 0x3555 and 0x3556, nearer the first.
    assert_eq!(rounded_half(1.0 / 3.0), 0x3555);
    // 2/3 rounds up.
    assert_eq!(rounded_half(2.0 / 3.0), 0x3955);
    assert_eq!(from_half(0x3555), 0.333_251_95);
    assert_eq!(from_half(0), 0.0);
}

#[test]
fn halves_are_exact() {
    assert_eq!(half(0.0), 0);
    assert_eq!(half(1.0), 0x3c00);
    assert_eq!(half(-2.5), 0xc100);
    assert_eq!(half(32.0), 0x5000);
    assert_eq!(half(0.5), 0x3800);
}

//! Finding a HUD drawn into the colour, for games that give no HUD-less
//! image (`hud_evidence` and `hud_mask` in `interp.metal`).
//!
//! Without a HUD-less image the colour holds the HUD, and the splat would
//! carry it with the scene's vectors: a HUD element smears across the scene
//! it sits over. The frames say where it is: a HUD pixel keeps its colour at
//! its place from one frame to the next while the scene's vector there says
//! the content moved, and the colour that vector points at is not the same.
//! A pixel is called HUD only after that evidence held for
//! [`PERSISTENCE`] frames in a row, then grown into the uniform inside of a
//! glyph or icon, where the vector lands on more of the same colour and the
//! evidence cannot fire.
//!
//! The evidence is taken in tiles of [`GROUP`] pixels a side, the kernels'
//! groups: every frame in a tile with a count above 0, and every other frame
//! in the rest, half of them each frame in a checkerboard. A count there
//! could only start, so a HUD is found at most one frame later than with
//! every tile every frame. It is released as fast: each pixel found is a
//! seed or grown from one, whose tile has a count.

use super::Frame;
use crate::mfg::GROUP;

/// Frames in a row the evidence must hold before a pixel is HUD: on the
/// HUD-free Sponza and Bistro recordings, 3 left 0.004–0.011 % of pixels
/// called HUD and 4 left 0–0.003 %.
pub const PERSISTENCE: u8 = 4;
/// Largest 8-bit step a channel may change at the same place for the pixel
/// to count as static: a HUD is drawn the same each frame, give or take
/// rounding.
const STATIC_STEPS: u8 = 2;
/// Smallest 8-bit step between the colour and the colour its vector points
/// at for the vector to disagree: well past the rounding and filtering a
/// scene pixel shows when its vector is right.
const WARP_STEPS: u8 = 8;
/// Shortest vector, in pixels, that counts as the scene moving there: with
/// less, a HUD and the scene under it look the same and nothing smears.
const MIN_MOTION: f32 = 1.0;
/// How far, in pixels, the mask grows from a pixel with evidence into the
/// static pixels of its own colour: the inside of the HUD's glyphs and
/// icons, at most this far from an edge where the evidence fires.
pub const GROW: i32 = 4;
/// Largest 8-bit step between a grown pixel and the evidence pixel it grows
/// from: the same flat colour.
const GROW_STEPS: u8 = 2;

/// The evidence a pixel kept across frames: how many frames in a row it
/// looked like HUD. Reset with the generator, a reset frame or a new size.
#[derive(Clone, Debug, PartialEq)]
pub struct Hud {
    width: u32,
    height: u32,
    counter: Vec<u8>,
    /// How far, in pixels, the vector field must be smooth around a pixel
    /// for its evidence to count (`reach`).
    reach: i32,
    /// Frames taken since the evidence started afresh: which half of the
    /// tiles' checkerboard it looks at where they hold nothing
    /// ([`Generate::hud_turn`](crate::mfg::Generate::hud_turn)).
    frames: u32,
}

impl Hud {
    /// For depth and vectors at the colour's own size.
    pub fn new(width: u32, height: u32) -> Self {
        Self::with_render_size(width, height, (width, height))
    }

    /// For depth and vectors the game renders at `render` and the upsample
    /// brings to the colour's size.
    pub fn with_render_size(width: u32, height: u32, render: (u32, u32)) -> Self {
        Self {
            width,
            height,
            counter: vec![0; width as usize * height as usize],
            reach: reach((width, height), render),
            frames: 0,
        }
    }

    /// Forgets every pixel's evidence.
    pub fn reset(&mut self) {
        self.counter.fill(0);
        self.frames = 0;
    }

    /// The tile pixel i lies in, row by row.
    fn tile(&self, i: usize) -> usize {
        let (x, y) = (i % self.width as usize, i / self.width as usize);
        (y / GROUP as usize) * tiles(self.width) + x / GROUP as usize
    }

    /// Each pixel's count of frames in a row with evidence.
    pub fn counter(&self) -> &[u8] {
        &self.counter
    }

    /// `hud_evidence` then `hud_mask`: takes the evidence the newest frame
    /// gives against the previous one, and returns where the newest frame's
    /// HUD is. `motion_scale` turns the newest frame's vectors to pixels.
    pub fn update(
        &mut self,
        previous: &Frame,
        current: &Frame,
        motion_scale: [f32; 2],
    ) -> Vec<bool> {
        let tiles_of: Vec<usize> = (0..self.counter.len()).map(|i| self.tile(i)).collect();
        let across = tiles(self.width);
        let turn = (self.frames % 2) as usize;
        let mut looks: Vec<bool> = (0..across * tiles(self.height))
            .map(|t| (t % across + t / across) % 2 == turn)
            .collect();
        for (&count, &t) in self.counter.iter().zip(&tiles_of) {
            looks[t] |= count > 0;
        }
        for (i, count) in self.counter.iter_mut().enumerate() {
            if !looks[tiles_of[i]] {
                continue;
            }
            *count = evidence(
                *count,
                self.reach,
                self.width,
                self.height,
                previous,
                current,
                motion_scale,
                i,
            );
        }
        self.frames = self.frames.wrapping_add(1);
        (0..self.counter.len())
            .map(|i| self.masked(previous, current, i))
            .collect()
    }

    /// `hud_mask`: a pixel with the evidence long enough, or a static one
    /// within [`GROW`] of such a pixel and of its colour.
    fn masked(&self, previous: &Frame, current: &Frame, i: usize) -> bool {
        if self.counter[i] >= PERSISTENCE {
            return true;
        }
        if difference(current.colour[i], previous.colour[i]) > STATIC_STEPS {
            return false;
        }
        let (w, h) = (self.width as i32, self.height as i32);
        let (x, y) = (
            (i % self.width as usize) as i32,
            (i / self.width as usize) as i32,
        );
        for j in (y - GROW).max(0)..=(y + GROW).min(h - 1) {
            for k in (x - GROW).max(0)..=(x + GROW).min(w - 1) {
                let n = j as usize * self.width as usize + k as usize;
                if self.counter[n] >= PERSISTENCE
                    && difference(current.colour[i], current.colour[n]) <= GROW_STEPS
                {
                    return true;
                }
            }
        }
        false
    }
}

/// Tiles of [`GROUP`] pixels across `pixels`, the last one part outside.
fn tiles(pixels: u32) -> usize {
    pixels.div_ceil(GROUP) as usize
}

/// `hud_evidence` for pixel i: its count after the newest frame.
/// - Static, moving, and the vector's colour disagrees: one more frame.
/// - Changed in place to the colour the vector brings: the scene arrived
///   (the HUD element left), so none.
/// - Changed in place to anything else: an animated HUD element, a number
///   that changed, or the scene showing where a HUD element left and the
///   vector lands on more of the old element. Never HUD this frame, so a
///   vanished element leaves no ghost, but one frame short, so that a HUD
///   element that holds again is back after one static frame.
/// - Otherwise (static and agreeing, not moving, or with nothing along the
///   vector to compare): kept.
#[allow(clippy::too_many_arguments)]
fn evidence(
    count: u8,
    reach: i32,
    width: u32,
    height: u32,
    previous: &Frame,
    current: &Frame,
    motion_scale: [f32; 2],
    i: usize,
) -> u8 {
    let (x, y) = ((i % width as usize) as f32, (i / width as usize) as f32);
    let m = current.motion[i];
    let v = [m[0] * motion_scale[0], m[1] * motion_scale[1]];
    let c = current.colour[i];
    let still = difference(c, previous.colour[i]);
    // Both ways along the vector: the newest colour against where the
    // vector says it was, and the previous colour against where the same
    // motion takes it. A HUD's edge the scene moves away from fails the
    // first; the edge the scene moves towards fails the second, since there
    // the first lands on more of the HUD. Each is the closest of the texels
    // the exact place lies between (floor and ceiling on each axis, one
    // texel where it is whole), so an edge the place falls just short of is
    // no disagreement; and of those, only texels whose own vector is this
    // one, so a surface that covered the place (a disocclusion) or moves
    // differently is no evidence either way.
    let closest = |frame: &Frame, s: f32, to: [u8; 4]| {
        let (px, py) = (x + s * v[0], y + s * v[1]);
        let (xs, ys) = ([px.floor(), px.ceil()], [py.floor(), py.ceil()]);
        [(0, 0), (1, 0), (0, 1), (1, 1)]
            .into_iter()
            .map(|(dx, dy)| (xs[dx] as i64, ys[dy] as i64))
            .filter(|&(tx, ty)| {
                tx >= 0 && ty >= 0 && tx < i64::from(width) && ty < i64::from(height)
            })
            .map(|(tx, ty)| ty as usize * width as usize + tx as usize)
            .filter(|&n| {
                let u = frame.motion[n];
                let d = [u[0] * motion_scale[0] - v[0], u[1] * motion_scale[1] - v[1]];
                // Squared, as the kernel's dot.
                d[0] * d[0] + d[1] * d[1] <= SAME_MOTION.powi(2)
            })
            .map(|n| difference(to, frame.colour[n]))
            .min()
    };
    let back = closest(previous, 1.0, c);
    let forth = closest(current, -1.0, previous.colour[i]);
    if still <= STATIC_STEPS {
        let disagrees =
            back.is_some_and(|d| d > WARP_STEPS) || forth.is_some_and(|d| d > WARP_STEPS);
        let moving = v[0] * v[0] + v[1] * v[1] >= MIN_MOTION.powi(2);
        let smooth = || {
            smooth(
                current,
                motion_scale,
                width,
                height,
                (x as i32, y as i32),
                v,
                reach,
            )
        };
        if moving && disagrees && smooth() {
            count.saturating_add(1)
        } else {
            count
        }
    } else if back.is_some_and(|d| d <= WARP_STEPS) {
        0
    } else {
        count.min(PERSISTENCE - 1)
    }
}

/// The largest gap, in pixels, between two vectors of one surface: a
/// texel whose vector differs more belongs to another.
const SAME_MOTION: f32 = 1.0;

/// How far the upsample can carry one surface's vector past its edge: the
/// colour's pixels per render pixel, rounded up, on the wider axis; 1 at
/// the colour's own size.
fn reach(colour: (u32, u32), render: (u32, u32)) -> i32 {
    let up = |c: u32, r: u32| c.div_ceil(r.max(1)) as i32;
    up(colour.0, render.0).max(up(colour.1, render.1)).max(1)
}

/// Whether every pixel up to `reach` away along both axes carries the same
/// vector as p (within SAME_MOTION). Where the vector field has an edge,
/// the pixel's own vector may be the other surface's (the upsample picks
/// the nearest depth of the render texels around it), and its looks along
/// that vector say nothing about it.
fn smooth(
    frame: &Frame,
    motion_scale: [f32; 2],
    width: u32,
    height: u32,
    p: (i32, i32),
    v: [f32; 2],
    reach: i32,
) -> bool {
    (1..=reach).all(|r| {
        [
            (p.0 + r, p.1),
            (p.0 - r, p.1),
            (p.0, p.1 + r),
            (p.0, p.1 - r),
        ]
        .into_iter()
        .all(|(x, y)| {
            if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
                return true;
            }
            let u = frame.motion[y as usize * width as usize + x as usize];
            let d = [u[0] * motion_scale[0] - v[0], u[1] * motion_scale[1] - v[1]];
            d[0] * d[0] + d[1] * d[1] <= SAME_MOTION.powi(2)
        })
    })
}

/// The largest 8-bit step between two colours' RGB channels.
fn difference(a: [u8; 4], b: [u8; 4]) -> u8 {
    (0..3).map(|k| a[k].abs_diff(b[k])).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::super::{Args, Model, Ui, generate, unorm};
    use super::*;

    const W: u32 = 40;
    const H: u32 = 12;
    /// The scene moves right this far each frame; its vectors point back.
    const PAN: f32 = 2.0;
    const WHITE: [u8; 4] = [250, 250, 250, 255];
    /// The frame by which a HUD is found wherever it is: the persistence,
    /// one more where its tile waits for its turn.
    const FOUND: u32 = PERSISTENCE as u32 + 1;

    fn at(x: u32, y: u32) -> usize {
        (y * W + x) as usize
    }

    /// Frame k of a textured scene panning right, no two neighbours alike.
    fn scene(k: u32) -> Frame {
        let n = (W * H) as usize;
        let mut f = Frame {
            colour: vec![[0; 4]; n],
            depth: vec![0.5; n],
            motion: vec![[-PAN, 0.0]; n],
        };
        for y in 0..H {
            for x in 0..W {
                let world = x as i32 - (PAN as i32) * k as i32;
                let v = (world.rem_euclid(9) * 23 + y as i32 * 7) as u8;
                f.colour[at(x, y)] = [v, 255 - v, v / 2 + 60, 255];
            }
        }
        f
    }

    /// An opaque HUD box drawn into the colour; the depth and vectors stay the scene's.
    fn with_box(
        mut f: Frame,
        x: std::ops::Range<u32>,
        y: std::ops::Range<u32>,
        c: [u8; 4],
    ) -> Frame {
        for j in y {
            for i in x.clone() {
                f.colour[at(i, j)] = c;
            }
        }
        f
    }

    /// A box no wider than the evidence band (the pan) plus GROW from each
    /// side, so the whole of it is masked.
    fn boxed(k: u32) -> Frame {
        with_box(scene(k), 10..22, 3..9, WHITE)
    }

    /// The masks of frames 1..=n of a sequence.
    fn masks(frame: impl Fn(u32) -> Frame, n: u32) -> Vec<Vec<bool>> {
        let mut hud = Hud::new(W, H);
        (1..=n)
            .map(|k| hud.update(&frame(k - 1), &frame(k), [1.0, 1.0]))
            .collect()
    }

    #[test]
    fn a_still_edge_beside_a_surface_moving_otherwise_is_never_masked() {
        // A flat background moving up-left over a textured conveyor (rows 6 up) moving the other
        // way: the background's vectors in row 5 point into the conveyor, which covered that
        // place, and the flat colour looks still. A disocclusion, not a HUD.
        let flat = [90, 90, 90, 255];
        let frame = |k: u32| {
            let n = (W * H) as usize;
            let mut f = Frame {
                colour: vec![flat; n],
                depth: vec![0.5; n],
                motion: vec![[-PAN, 1.0]; n],
            };
            for y in 6..H {
                for x in 0..W {
                    let world = x as i32 + (PAN as i32) * k as i32;
                    let v = (world.rem_euclid(9) * 23) as u8;
                    f.colour[at(x, y)] = [v, 255 - v, 40, 255];
                    f.motion[at(x, y)] = [PAN, 0.0];
                }
            }
            f
        };
        let m = masks(frame, 3 * PERSISTENCE as u32);
        assert!(
            m.iter().all(|mask| !mask.contains(&true)),
            "a disocclusion was masked"
        );
    }

    #[test]
    fn an_edge_in_the_vectors_is_no_evidence_as_far_as_the_upsample_reaches() {
        // Pixel 0 holds 10 while the colour along its vector is 200: evidence, unless a pixel up
        // to the reach carries another vector (pixel 2 here), when its own may be that surface's.
        let row = |c: [u8; 5]| Frame {
            colour: c.iter().map(|&v| [v, v, v, 255]).collect(),
            depth: vec![0.5; 5],
            motion: vec![[1.5, 0.0]; 5],
        };
        let previous = row([10, 200, 200, 200, 200]);
        let mut current = row([10, 10, 200, 200, 200]);
        current.motion[2] = [5.0, 0.0];
        assert_eq!(evidence(0, 1, 5, 1, &previous, &current, [1.0, 1.0], 0), 1);
        assert_eq!(evidence(0, 2, 5, 1, &previous, &current, [1.0, 1.0], 0), 0);
    }

    #[test]
    fn the_reach_is_the_upsample_s_pixels_per_render_pixel_rounded_up() {
        assert_eq!(reach((1920, 1080), (1920, 1080)), 1);
        assert_eq!(reach((1920, 1080), (1114, 626)), 2);
        assert_eq!(reach((1920, 1080), (640, 360)), 3);
        // The wider of the two axes.
        assert_eq!(reach((1920, 1080), (1920, 500)), 3);
    }

    #[test]
    fn a_place_just_short_of_an_edge_is_no_evidence() {
        // Pixel 0 stays 10 and its vector goes 1.5 to the right, between texel 1 (10) and
        // texel 2 (200): the nearest texel alone, rounded up, would read 200.
        let row = |c: [u8; 3]| Frame {
            colour: c.iter().map(|&v| [v, v, v, 255]).collect(),
            depth: vec![0.5; 3],
            motion: vec![[1.5, 0.0]; 3],
        };
        let (previous, current) = (row([10, 10, 200]), row([10, 10, 200]));
        assert_eq!(evidence(0, 1, 3, 1, &previous, &current, [1.0, 1.0], 0), 0);
        // Past the edge on both texels it is evidence.
        let previous = row([10, 200, 200]);
        assert_eq!(evidence(0, 1, 3, 1, &previous, &current, [1.0, 1.0], 0), 1);
    }

    #[test]
    fn an_opaque_hud_over_a_pan_is_found_after_the_persistence() {
        let m = masks(boxed, FOUND);
        for early in &m[..PERSISTENCE as usize - 1] {
            assert!(!early.contains(&true), "found before {PERSISTENCE} frames");
        }
        let last = &m[FOUND as usize - 1];
        // The box's whole width, edges where the evidence fires and the inside grown.
        for x in 10..22 {
            assert!(last[at(x, 5)], "box pixel {x} missed");
        }
        assert!(
            !last[at(5, 5)] && !last[at(30, 5)],
            "the scene beside it was masked"
        );
    }

    #[test]
    fn the_inside_grows_only_as_far_as_grow() {
        // A box wider than twice GROW: its middle is more than GROW from the edges where the
        // evidence fires, so it stays unmasked; it warps onto more of itself, unharmed.
        let wide = |k| with_box(scene(k), 2..38, 3..9, WHITE);
        let last = masks(wide, FOUND).pop().unwrap();
        assert!(last[at(2, 5)] && last[at(37, 5)]);
        assert!(!last[at(20, 5)], "grown past GROW");
    }

    #[test]
    fn a_hud_that_vanishes_is_released_the_same_frame() {
        let frame = |k| if k <= FOUND { boxed(k) } else { scene(k) };
        let m = masks(frame, FOUND + 1);
        assert!(m[FOUND as usize - 1][at(15, 5)]);
        assert!(
            !m[FOUND as usize].contains(&true),
            "a ghost of the HUD held"
        );
    }

    #[test]
    fn a_hud_that_vanishes_under_a_still_camera_is_released_and_stays_so() {
        // Found while the camera pans, then the camera stops: still vectors give no evidence, so
        // the count holds and the HUD stays masked; then the HUD goes and must not stay masked.
        let stop = FOUND;
        let still = |f: Frame| Frame {
            motion: vec![[0.0, 0.0]; (W * H) as usize],
            ..f
        };
        let frame = |k: u32| match k {
            k if k <= stop => boxed(k),
            k if k <= stop + 2 => still(boxed(stop)),
            _ => still(scene(stop)),
        };
        let m = masks(frame, stop + 5);
        assert!(m[stop as usize - 1][at(15, 5)], "not found while panning");
        assert!(
            m[stop as usize + 1][at(15, 5)],
            "released while it held still"
        );
        for after in &m[stop as usize + 2..] {
            assert!(
                !after.contains(&true),
                "a ghost of the HUD held under a still camera"
            );
        }
    }

    #[test]
    fn a_hud_element_that_changes_is_released_then_back_the_next_frame() {
        let changed = FOUND + 1;
        let frame = |k| {
            with_box(
                scene(k),
                10..22,
                3..9,
                if k == changed {
                    [200, 60, 60, 255]
                } else {
                    WHITE
                },
            )
        };
        let m = masks(frame, changed + 1);
        assert!(!m[changed as usize - 1][at(15, 5)], "held while it changed");
        // White again: the frame after changes against the red one too, then one static frame
        // with evidence brings it back.
        let m = masks(frame, changed + 2);
        assert!(!m[changed as usize][at(15, 5)]);
        assert!(
            m[changed as usize + 1][at(15, 5)],
            "not back after one static frame"
        );
    }

    #[test]
    fn a_hud_waits_at_most_a_frame_for_its_tile_s_turn() {
        // One box in a tile the first frame looks at, one in a tile it leaves to the next: the
        // first is found after the persistence, the second a frame later.
        let first = |k| with_box(scene(k), 17..23, 1..7, WHITE);
        let second = |k| with_box(scene(k), 9..15, 1..7, WHITE);
        let on = masks(first, PERSISTENCE as u32);
        assert!(!on[PERSISTENCE as usize - 2].contains(&true));
        assert!((17..23).all(|x| on[PERSISTENCE as usize - 1][at(x, 4)]));
        let off = masks(second, FOUND);
        assert!(
            !off[PERSISTENCE as usize - 1].contains(&true),
            "not its turn"
        );
        assert!((9..15).all(|x| off[FOUND as usize - 1][at(x, 4)]));
        // Below the second box, a row of tiles down: the checkerboard's other colour, so the
        // first frame looks at it.
        let below = |k| with_box(scene(k), 9..15, 9..12, WHITE);
        let on = masks(below, PERSISTENCE as u32);
        assert!((9..15).all(|x| on[PERSISTENCE as usize - 1][at(x, 10)]));
    }

    #[test]
    fn a_tile_with_a_count_is_looked_at_every_frame() {
        // The second box's tile waits for its turn only while it holds no count: from its first
        // count on, it counts every frame, and once found it is released the frame its HUD goes.
        let second = |k| with_box(scene(k), 9..15, 1..7, WHITE);
        let mut hud = Hud::new(W, H);
        let counts = (1..=FOUND)
            .map(|k| {
                hud.update(&second(k - 1), &second(k), [1.0, 1.0]);
                hud.counter()[at(9, 4)]
            })
            .collect::<Vec<_>>();
        assert_eq!(counts, [0, 1, 2, 3, 4]);
        let gone = hud.update(&second(FOUND), &scene(FOUND + 1), [1.0, 1.0]);
        assert!(!gone.contains(&true), "held after it went");
        // Found, then the camera stops: no count changes, and the HUD holds.
        let mut hud = Hud::new(W, H);
        for k in 1..=FOUND {
            hud.update(&second(k - 1), &second(k), [1.0, 1.0]);
        }
        let still = |f: Frame| Frame {
            motion: vec![[0.0, 0.0]; (W * H) as usize],
            ..f
        };
        for _ in 0..2 {
            let held = hud.update(&still(second(FOUND)), &still(second(FOUND)), [1.0, 1.0]);
            assert!(held[at(12, 4)], "released while it held still");
        }
    }

    #[test]
    fn a_reset_starts_the_turns_afresh() {
        // After a reset the first frame looks at the same half of the tiles as the very first.
        let second = |k| with_box(scene(k), 9..15, 1..7, WHITE);
        let mut hud = Hud::new(W, H);
        hud.update(&second(0), &second(1), [1.0, 1.0]);
        hud.reset();
        hud.update(&second(1), &second(2), [1.0, 1.0]);
        assert_eq!(hud.counter()[at(9, 4)], 0, "looked at off its turn");
        hud.update(&second(2), &second(3), [1.0, 1.0]);
        assert_eq!(hud.counter()[at(9, 4)], 1);
    }

    #[test]
    fn a_reset_forgets_the_evidence() {
        let mut hud = Hud::new(W, H);
        for k in 1..=FOUND {
            hud.update(&boxed(k - 1), &boxed(k), [1.0, 1.0]);
        }
        hud.reset();
        assert!(hud.counter().iter().all(|&c| c == 0));
        let after = hud.update(&boxed(10), &boxed(11), [1.0, 1.0]);
        assert!(!after.contains(&true));
    }

    #[test]
    fn a_figure_the_camera_follows_is_never_masked() {
        // Screen-static, its own vectors zero: the evidence needs the scene to move there, and
        // right beside the box the growth stops at its colour.
        let figure = |k| {
            let mut f = boxed(k);
            for y in 3..9 {
                for x in 22..30 {
                    f.colour[at(x, y)] = [90 + x as u8, 40, 30 + y as u8, 255];
                    f.motion[at(x, y)] = [0.0, 0.0];
                    f.depth[at(x, y)] = 0.1;
                }
            }
            f
        };
        let last = masks(figure, 8).pop().unwrap();
        assert!(last[at(15, 5)]);
        assert!((22..30).all(|x| (3..9).all(|y| !last[at(x, y)])));
    }

    #[test]
    fn a_translucent_panel_is_left_to_the_warp() {
        // Half see-through over a moving texture: it changes in place, so it is never static.
        let panel = |k: u32| {
            let mut f = scene(k);
            for y in 3..9 {
                for x in 10..24 {
                    let c = f.colour[at(x, y)];
                    f.colour[at(x, y)] = c.map(|v| ((v as u16 + 128) / 2) as u8);
                }
            }
            f
        };
        assert!(!masks(panel, 8).pop().unwrap().contains(&true));
    }

    #[test]
    fn a_flat_scene_and_a_still_one_give_no_evidence() {
        let flat = |_k: u32| with_box(scene(0), 0..W, 0..H, [90, 90, 90, 255]);
        assert!(!masks(flat, 8).pop().unwrap().contains(&true));
        let still = |_k: u32| {
            let mut f = boxed(0);
            f.motion.fill([0.0, 0.0]);
            f
        };
        assert!(!masks(still, 8).pop().unwrap().contains(&true));
    }

    #[test]
    fn a_vector_that_points_off_the_screen_keeps_the_count() {
        let mut hud = Hud::new(W, H);
        for k in 1..=2 {
            hud.update(&boxed(k - 1), &boxed(k), [1.0, 1.0]);
        }
        let before = hud.counter()[at(15, 5)];
        hud.update(&boxed(2), &boxed(3), [100.0, 1.0]);
        assert_eq!(hud.counter()[at(15, 5)], before);
    }

    /// A frame of greys, row by row, every vector `u`.
    fn greys(c: &[u8], u: [f32; 2]) -> Frame {
        Frame {
            colour: c.iter().map(|&v| [v, v, v, 255]).collect(),
            depth: vec![0.5; c.len()],
            motion: vec![u; c.len()],
        }
    }

    #[test]
    fn smooth_compares_each_neighbour_s_scaled_vector_up_to_the_reach() {
        // 5x5 with motion_scale [4, 0.5]: the stored [0.5, 4] is [2, 2] px.
        const SCALE: [f32; 2] = [4.0, 0.5];
        let v = [2.0, 2.0];
        let with = |changed: &[((usize, usize), [f32; 2])]| {
            let mut f = greys(&[0; 25], [0.5, 4.0]);
            for &((x, y), u) in changed {
                f.motion[y * 5 + x] = u;
            }
            f
        };
        let smooth_at = |f: &Frame, p| smooth(f, SCALE, 5, 5, p, v, 1);
        assert!(smooth_at(&with(&[]), (2, 2)));
        // Each of the four neighbours on another surface (2 px apart) breaks it; a diagonal one
        // does not, and at the frame's edge the neighbour inside still counts.
        for n in [(1, 2), (3, 2), (2, 1), (2, 3)] {
            assert!(!smooth_at(&with(&[(n, [0.5, 8.0])]), (2, 2)), "{n:?}");
        }
        assert!(smooth_at(&with(&[((3, 3), [0.5, 8.0])]), (2, 2)));
        assert!(!smooth_at(&with(&[((0, 2), [0.5, 8.0])]), (1, 2)));
        // Within SAME_MOTION is the same surface: 0.9 px in x, 0.9 or 0.5 px in y; 1.2 px in y
        // is not.
        assert!(smooth_at(&with(&[((3, 2), [0.725, 4.0])]), (2, 2)));
        assert!(smooth_at(&with(&[((3, 2), [0.5, 5.8])]), (2, 2)));
        assert!(smooth_at(&with(&[((3, 2), [0.5, 5.0])]), (2, 2)));
        assert!(!smooth_at(&with(&[((3, 2), [0.5, 6.4])]), (2, 2)));
    }

    #[test]
    fn the_evidence_reads_scaled_vectors_on_both_axes() {
        // Across: motion_scale [2, 0.5] makes the stored [0.75, 0] a 1.5 px vector. The previous
        // frame's texels there carry [1.5, 0.75] px, 0.75 px off: the same surface.
        let scale = [2.0, 0.5];
        let current = greys(&[10, 10, 200, 200, 200], [0.75, 0.0]);
        let previous = greys(&[10, 200, 200, 200, 200], [0.75, 1.5]);
        assert_eq!(evidence(0, 1, 5, 1, &previous, &current, scale, 0), 1);
        // 1.2 px off is another surface, so its colour is no evidence.
        let other = greys(&[10, 200, 200, 200, 200], [0.75, 2.4]);
        assert_eq!(evidence(0, 1, 5, 1, &other, &current, scale, 0), 0);
        // Down the column: [1, 2] makes the stored [0, -0.75] -1.5 px, so the bottom pixel looks
        // up to rows 2 and 3, and past the bottom for the other way.
        let scale = [1.0, 2.0];
        let current = greys(&[200, 200, 200, 10, 10], [0.0, -0.75]);
        let previous = greys(&[200, 200, 200, 200, 10], [0.6, -0.75]);
        assert_eq!(evidence(0, 1, 1, 5, &previous, &current, scale, 4), 1);
    }

    #[test]
    fn a_disagreement_of_warp_steps_is_not_evidence_and_one_more_is() {
        let scale = [2.0, 0.5];
        let step = |c: u8| {
            let previous = greys(&[10, c, c, c, c], [0.75, 0.0]);
            let current = greys(&[10, 10, c, c, c], [0.75, 0.0]);
            evidence(0, 1, 5, 1, &previous, &current, scale, 0)
        };
        assert_eq!(step(10 + WARP_STEPS), 0, "back");
        assert_eq!(step(11 + WARP_STEPS), 1, "back");
        // The last pixel looks past the edge one way and back into the newest frame the other.
        let forth = |c: u8| {
            let frame = greys(&[c, c, c, c, 10], [0.75, 0.0]);
            evidence(0, 1, 5, 1, &frame, &frame, scale, 4)
        };
        assert_eq!(forth(10 + WARP_STEPS), 0, "forth");
        assert_eq!(forth(11 + WARP_STEPS), 1, "forth");
    }

    #[test]
    fn the_mask_grows_grow_each_way_into_static_pixels_of_its_colour() {
        const N: u32 = 20;
        let mut hud = Hud::new(N, N);
        hud.counter[(10 * N + 10) as usize] = PERSISTENCE;
        let flat = greys(&[90; (N * N) as usize], [0.0, 0.0]);
        for i in 0..(N * N) as usize {
            let (x, y) = ((i as u32 % N) as i32, (i as u32 / N) as i32);
            let within = (x - 10).abs() <= GROW && (y - 10).abs() <= GROW;
            assert_eq!(hud.masked(&flat, &flat, i), within, "({x}, {y})");
        }
        // A pixel that changed STATIC_STEPS in place is static; one more is not, though its
        // colour now matches.
        let near = (10 * N + 12) as usize;
        let mut previous = flat.clone();
        previous.colour[near] = [90 + STATIC_STEPS; 4];
        assert!(hud.masked(&previous, &flat, near));
        previous.colour[near] = [91 + STATIC_STEPS; 4];
        assert!(!hud.masked(&previous, &flat, near));
    }

    #[test]
    fn a_read_beside_a_found_hud_leaves_that_frame_s_hud_out() {
        let n = (W * H) as usize;
        let previous = greys(&vec![100; n], [-1.0, 0.0]);
        let mut current = previous.clone();
        current.colour[at(10, 5)] = WHITE;
        let args = Args {
            width: W,
            height: H,
            t: &[0.5],
            depth_tolerance: 0.002,
            motion_scale: [1.0, 1.0],
            depth_inverted: false,
            prev_step: 0.0,
        };
        let mut hud = vec![false; n];
        hud[at(10, 5)] = true;
        let none = vec![false; n];
        let mut model = Model::new(&args, &previous, &current);
        // The 4x4 a read at (x, y) takes starts one texel before floor(x) and ends two after.
        for (x, y, near) in [
            (11.5, 5.0, true),
            (12.5, 5.0, false),
            (8.0, 5.0, true),
            (7.9, 5.0, false),
            (10.0, 6.5, true),
            (10.0, 7.0, false),
            (10.0, 3.0, true),
            (10.0, 2.9, false),
        ] {
            assert_eq!(model.touches(&hud, x, y), near, "({x}, {y})");
        }
        // Halfway, the newest frame's (9, 5) is read at (9.5, 5), beside its HUD: the white
        // texel is left out. The previous frame's mask, empty, would let Catmull-Rom pull it in.
        let grey = unorm(previous.colour[0]);
        model.found = Some([&hud, &none]);
        assert_eq!(
            model.gather(true, at(9, 5) as u32, [9, 5], 0.5, false),
            Some(grey)
        );
        model.found = Some([&none, &hud]);
        assert_ne!(
            model.gather(true, at(9, 5) as u32, [9, 5], 0.5, false),
            Some(grey)
        );
    }

    #[test]
    fn an_empty_mask_changes_nothing() {
        // Second order off and on: with nothing found the phases are today's, bit for bit.
        let none = vec![false; (W * H) as usize];
        for prev_step in [0.0, 1.0] {
            let args = Args {
                width: W,
                height: H,
                t: &[0.25, 0.5, 0.75],
                depth_tolerance: 0.002,
                motion_scale: [1.0, 1.0],
                depth_inverted: false,
                prev_step,
            };
            let (p, c) = (boxed(3), boxed(4));
            let empty = generate(
                &p,
                &c,
                Some(Ui::Found {
                    current: &none,
                    previous: &none,
                }),
                &args,
            );
            assert_eq!(
                empty,
                generate(&p, &c, None, &args),
                "prev_step {prev_step}"
            );
        }
    }

    #[test]
    fn a_previous_sample_whose_partner_is_masked_still_curves_and_lands() {
        // The scene pans right by PAN under a still box: the previous frame's (8, 5), just left
        // of the box, is the newest frame's (10, 5), under it. Masked newest pixels still invert
        // (their vector and depth are the scene's), so the previous sample keeps its curve.
        let mut hud = Hud::new(W, H);
        let n = PERSISTENCE as u32 + 1;
        let kept: Vec<Vec<bool>> = (1..=n)
            .map(|k| hud.update(&boxed(k - 1), &boxed(k), [1.0, 1.0]))
            .collect();
        let (current, previous) = (&kept[n as usize - 1], &kept[n as usize - 2]);
        let (p, c) = (boxed(n - 1), boxed(n));
        let args = Args {
            width: W,
            height: H,
            t: &[0.25, 0.5, 0.75],
            depth_tolerance: 0.002,
            motion_scale: [1.0, 1.0],
            depth_inverted: false,
            prev_step: 1.0,
        };
        let plain = Model::new(&args, &p, &c);
        let mut found = Model::new(&args, &p, &c);
        found.found = Some([current, previous]);
        let (sample, partner) = (at(8, 5), at(10, 5));
        assert!(current[partner] && !previous[sample]);
        assert_eq!(
            found.chain[sample], partner as u32,
            "the chain skipped the masked partner"
        );
        for &t in args.t {
            assert_eq!(
                found.previous_shift(sample, t),
                plain.previous_shift(sample, t)
            );
            let landed = found.landings([8, 5], found.sources([8, 5]), t)[1];
            assert!(landed.is_some(), "the previous sample is not shown at {t}");
        }
    }

    #[test]
    fn a_found_hud_is_not_splatted_and_is_laid_over_every_phase() {
        let n = PERSISTENCE as u32 + 1;
        let mut hud = Hud::new(W, H);
        let mut kept = Vec::new();
        for k in 1..=n {
            kept.push(hud.update(&boxed(k - 1), &boxed(k), [1.0, 1.0]));
        }
        let (current, previous) = (&kept[n as usize - 1], &kept[n as usize - 2]);
        let args = Args {
            width: W,
            height: H,
            t: &[0.25, 0.5, 0.75],
            depth_tolerance: 0.002,
            motion_scale: [1.0, 1.0],
            depth_inverted: false,
            prev_step: 0.0,
        };
        let (p, c) = (boxed(n - 1), boxed(n));
        let found = generate(&p, &c, Some(Ui::Found { current, previous }), &args);
        let today = generate(&p, &c, None, &args);
        let ideal = generate(&scene(n - 1), &scene(n), None, &args);
        let gap = |a: [u8; 4], b: [u8; 4]| (0..3).map(|k| a[k].abs_diff(b[k])).max().unwrap_or(0);
        for ((found, today), ideal) in found.iter().zip(&today).zip(&ideal) {
            for x in 10..22 {
                assert_eq!(found.texels[at(x, 5)], WHITE);
                assert!(found.under_ui[at(x, 5)]);
            }
            // Beside the box the scene is what the HUD-free frames give; today the box smears there.
            // The scene under the box is unknown, so beside it the frames give a fill, not the
            // HUD-free frames' own blend: closer to it than today, and none of the HUD's colour.
            let beside = [8, 9, 22, 23].map(|x| at(x, 5));
            let off = |phase: &super::super::Phase| -> u32 {
                beside
                    .iter()
                    .map(|&i| u32::from(gap(phase.texels[i], ideal.texels[i])))
                    .sum()
            };
            assert!(
                off(found) < off(today),
                "no closer than today beside the box"
            );
            assert!(
                beside
                    .iter()
                    .all(|&i| gap(found.texels[i], WHITE) > WARP_STEPS),
                "the HUD was splatted"
            );
        }
    }
}

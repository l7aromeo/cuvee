//! Synthetic scenes for the generator's tests: the motion cases frame
//! generation meets in games, drawn on the CPU.
//!
//! Every value comes from integer hashing and plain f32 arithmetic (no
//! transcendental functions, no fused operations), so every Mac draws the
//! same bytes. Motion follows the games' convention the generator expects:
//! a pixel's vector points to where it was in the frame before.

use crate::model::Frame;

/// Real frames each scene has.
pub const FRAMES: u32 = 5;
/// Sizes the scenes are checked at: one whose thread groups are whole, and
/// one whose last groups in each direction are partial (`numthreads` is 8x8).
pub const SIZES: [(u32, u32); 2] = [(640, 360), (646, 363)];

/// Depth of the scenes' backgrounds: far, but not the far plane.
const BACKGROUND_DEPTH: f32 = 0.9;
/// Depth of Foliage's leaves, all one surface's distance.
const LEAF_DEPTH: f32 = 0.4;
/// Side of a texture's flat cells, in pixels.
const CELL: f32 = 8.0;
/// Every this many pixels a texture has a dark line, so matching has
/// detail finer than its cells.
const LINE_EVERY: i32 = 5;
/// Height of anything meant to span the screen top to bottom.
const TALL: f32 = 10_000.0;

/// The motion cases.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    /// A panning camera and objects whose vectors are right, and a conveyor
    /// at the background's depth that ties with it where they meet.
    Plain,
    /// Fast objects crossing in front of each other and a thin pole: the
    /// holes and occlusions.
    Hard,
    /// Leaves swaying with no vectors, as wind animation often writes none,
    /// over still plates just farther than them.
    Foliage,
    /// Thin fast streaks with vectors, and no UI layer.
    Rain,
    /// See-through puffs drifting over a panning background; the vectors
    /// are the background's.
    Smoke,
    /// A screen whose picture scrolls with no vectors, under a large UI layer.
    Banner,
}

impl Scene {
    pub const ALL: [Self; 6] = [
        Self::Plain,
        Self::Hard,
        Self::Foliage,
        Self::Rain,
        Self::Smoke,
        Self::Banner,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Hard => "hard",
            Self::Foliage => "foliage",
            Self::Rain => "rain",
            Self::Smoke => "smoke",
            Self::Banner => "banner",
        }
    }

    /// Real frame k of the scene at a size.
    pub fn frame(self, width: u32, height: u32, k: u32) -> Frame {
        let mut canvas = Canvas::new(width, height);
        let s = k as f32;
        match self {
            Self::Plain => {
                canvas.background([3.0, 1.0], s, 1);
                canvas.rect([100.0, 80.0, 120.0, 90.0], [5.0, 2.0], s, 0.5, 2);
                canvas.rect([400.0, 200.0, 80.0, 60.0], [-4.0, 1.0], s, 0.4, 3);
                canvas.rect([250.0, 40.0, 60.0, 200.0], [0.0, -3.0], s, 0.6, 4);
                // A conveyor at the background's own depth, against the pan:
                // at its edges, sources of equal depth land on one pixel.
                canvas.rect(
                    [-100.0, 290.0, 840.0, 40.0],
                    [-4.0, 0.0],
                    s,
                    BACKGROUND_DEPTH,
                    16,
                );
            }
            Self::Hard => {
                canvas.background([6.0, 0.0], s, 5);
                canvas.rect([50.0, 120.0, 140.0, 120.0], [14.0, 0.0], s, 0.3, 6);
                canvas.rect([520.0, 140.0, 120.0, 100.0], [-11.0, 0.0], s, 0.5, 7);
                canvas.rect([300.0, 0.0, 4.0, TALL], [22.0, 0.0], s, 0.2, 8);
            }
            Self::Foliage => {
                canvas.background([0.0, 0.0], s, 9);
                // Still plates behind the leaves: the top rows' a little
                // farther than the leaves (within the same-surface and the
                // missing-vector tolerances), the bottom rows' farther than
                // the missing-vector tolerance.
                canvas.rect(
                    [10.0, 30.0, 620.0, 140.0],
                    [0.0, 0.0],
                    s,
                    LEAF_DEPTH * 1.003,
                    17,
                );
                canvas.rect(
                    [10.0, 190.0, 620.0, 140.0],
                    [0.0, 0.0],
                    s,
                    LEAF_DEPTH * 1.01,
                    18,
                );
                for gy in 0..4 {
                    for gx in 0..8 {
                        let centre = [40.0 + 80.0 * gx as f32, 60.0 + 80.0 * gy as f32];
                        // Each column sways in its own phase; a column's
                        // leaves sway together.
                        canvas.leaf(centre, sway(s, gx), LEAF_DEPTH, 10);
                    }
                }
            }
            Self::Rain => {
                canvas.background([1.0, 0.0], s, 11);
                for i in 0..150 {
                    canvas.streak(i, s);
                }
            }
            Self::Smoke => {
                canvas.background([2.0, 0.5], s, 12);
                canvas.rect([180.0, 150.0, 100.0, 80.0], [3.0, 0.0], s, 0.5, 13);
                for i in 0..6 {
                    let centre = [100.0 + 90.0 * i as f32, 180.0 + 30.0 * (i % 2) as f32];
                    canvas.puff(centre, [1.5, -1.0], s);
                }
            }
            Self::Banner => {
                canvas.background([2.0, 0.0], s, 14);
                canvas.screen([380.0, 60.0, 200.0, 120.0], 4.0 * s, 0.85, 15);
            }
        }
        canvas.frame
    }

    /// The scene's UI layer, the same in every frame, or None.
    pub fn ui(self, width: u32, height: u32) -> Option<Vec<[u8; 4]>> {
        let (w, h) = (width as f32, height as f32);
        let mut ui = Ui::new(width, height);
        match self {
            Self::Rain => return None,
            Self::Banner => {
                ui.fill([0.0, 0.0, w, 30.0], [20, 20, 40, 160]);
                ui.text([12.0, 8.0, 220.0, 14.0], [255, 255, 255, 255]);
                ui.text([w - 260.0, 8.0, 240.0, 14.0], [255, 220, 120, 255]);
            }
            _ => {}
        }
        ui.fill([10.0, 40.0, 120.0, 24.0], [255, 255, 255, 255]);
        ui.fill([10.0, 70.0, 90.0, 12.0], [255, 230, 0, 128]);
        ui.text([w - 110.0, h - 40.0, 100.0, 30.0], [0, 230, 255, 200]);
        Some(ui.texels)
    }
}

/// A sideways offset, -3 to 3 pixels, swinging every 4 frames, phased by i.
fn sway(s: f32, i: i32) -> f32 {
    /// Largest offset, in pixels.
    const AMPLITUDE: f32 = 3.0;
    let p = (s * 0.5 + i as f32 * 0.25).rem_euclid(2.0);
    let triangle = 1.0 - (p - 1.0).abs();
    (triangle * 2.0 - 1.0) * AMPLITUDE
}

/// An integer hash of three values, well mixed.
fn hash(a: i32, b: i32, salt: u32) -> u32 {
    let mut h = (a as u32).wrapping_mul(0x9e37_79b1)
        ^ (b as u32).wrapping_mul(0x85eb_ca77)
        ^ salt.wrapping_mul(0xc2b2_ae3d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^ (h >> 15)
}

/// A texture's colour at (u, v): its own tint, varied a little per flat
/// cell, crossed by thin dark lines.
fn texture(u: f32, v: f32, salt: u32) -> [u8; 4] {
    let tint = hash(0, 0, salt);
    let cell = hash((u / CELL).floor() as i32, (v / CELL).floor() as i32, salt);
    // Each channel: the tint's 60 to 187, scaled by 75 % to 100 % per cell.
    let channel = |shift: u32| {
        let base = 60 + (tint >> shift & 0x7f);
        let scale = 192 + (cell >> shift & 0x3f);
        (base * scale / 256) as u8
    };
    let c = [channel(0), channel(8), channel(16), 255];
    let line = (u.floor() as i32).rem_euclid(LINE_EVERY) == 0
        || (v.floor() as i32).rem_euclid(LINE_EVERY) == 0;
    if line {
        [c[0] / 2, c[1] / 2, c[2] / 2, 255]
    } else {
        c
    }
}

/// Whether x lies in [start, start + length).
fn within(x: f32, start: f32, length: f32) -> bool {
    x >= start && x < start + length
}

struct Canvas {
    width: u32,
    height: u32,
    frame: Frame,
}

impl Canvas {
    fn new(width: u32, height: u32) -> Self {
        let n = width as usize * height as usize;
        Self {
            width,
            height,
            frame: Frame {
                colour: vec![[0, 0, 0, 255]; n],
                depth: vec![BACKGROUND_DEPTH; n],
                motion: vec![[0.0, 0.0]; n],
            },
        }
    }

    fn pixels(&self) -> impl Iterator<Item = (usize, f32, f32)> + use<> {
        self.region([0.0, 0.0, self.width as f32, self.height as f32])
    }

    /// The pixels of [x, y, w, h] on the screen: each one's index and place.
    /// For a rectangle on whole pixels, which every scene's rectangles,
    /// streaks and screens are at every frame, these are exactly its
    /// pixels; round shapes test their own edges.
    fn region(&self, r: [f32; 4]) -> impl Iterator<Item = (usize, f32, f32)> + use<> {
        let w = self.width as usize;
        let span = |start: f32, length: f32, limit: u32| {
            let first = start.floor().max(0.0) as usize;
            let end = ((start + length).ceil().max(0.0) as usize).min(limit as usize);
            first..end.max(first)
        };
        let (xs, ys) = (span(r[0], r[2], self.width), span(r[1], r[3], self.height));
        ys.flat_map(move |y| xs.clone().map(move |x| (y * w + x, x as f32, y as f32)))
    }

    /// Draws a texel where it is nearer than what is there.
    fn put(&mut self, i: usize, colour: [u8; 4], depth: f32, motion: [f32; 2]) {
        if depth <= self.frame.depth[i] {
            self.frame.colour[i] = colour;
            self.frame.depth[i] = depth;
            self.frame.motion[i] = motion;
        }
    }

    /// A flat textured background seen by a camera panning by `pan` pixels a
    /// frame: at frame s, pixel x shows the texture at x + pan * s, which
    /// was at x + pan the frame before.
    fn background(&mut self, pan: [f32; 2], s: f32, salt: u32) {
        for (i, x, y) in self.pixels() {
            self.frame.colour[i] = texture(x + pan[0] * s, y + pan[1] * s, salt);
            self.frame.depth[i] = BACKGROUND_DEPTH;
            self.frame.motion[i] = pan;
        }
    }

    /// A textured rectangle [x, y, w, h] moving by `velocity` a frame, with
    /// its vectors.
    fn rect(&mut self, r: [f32; 4], velocity: [f32; 2], s: f32, depth: f32, salt: u32) {
        let origin = [r[0] + velocity[0] * s, r[1] + velocity[1] * s];
        for (i, x, y) in self.region([origin[0], origin[1], r[2], r[3]]) {
            let colour = texture(x - origin[0], y - origin[1], salt);
            self.put(i, colour, depth, [-velocity[0], -velocity[1]]);
        }
    }

    /// A diamond leaf around `centre` shifted sideways by `offset`, its
    /// vectors left at zero as if the game wrote none for the sway.
    fn leaf(&mut self, centre: [f32; 2], offset: f32, depth: f32, salt: u32) {
        /// Half the leaf's width and height.
        const RADIUS: f32 = 22.0;
        let c = [centre[0] + offset, centre[1]];
        let bounds = [
            c[0] - RADIUS,
            c[1] - RADIUS,
            2.0 * RADIUS + 1.0,
            2.0 * RADIUS + 1.0,
        ];
        for (i, x, y) in self.region(bounds) {
            if (x - c[0]).abs() + (y - c[1]).abs() <= RADIUS {
                let colour = texture(x - c[0] + RADIUS, y - c[1] + RADIUS, salt);
                self.put(
                    i,
                    [colour[0] / 2, colour[1], colour[2] / 3, 255],
                    depth,
                    [0.0, 0.0],
                );
            }
        }
    }

    /// Rain streak i: one pixel wide, falling fast and wrapping round the
    /// screen, with its vectors.
    fn streak(&mut self, i: i32, s: f32) {
        /// A streak's length, in pixels.
        const LENGTH: f32 = 12.0;
        let h = hash(i, 0, 99);
        let (w, height) = (self.width as f32, self.height as f32);
        let velocity = [2.0, 18.0 + (h >> 24 & 7) as f32];
        let x0 = (h & 0xfff) as f32;
        let y0 = (h >> 12 & 0xfff) as f32;
        let x = (x0 + velocity[0] * s).rem_euclid(w).floor();
        let top = (y0 + velocity[1] * s).rem_euclid(height + LENGTH) - LENGTH;
        let depth = 0.2 + 0.001 * (i % 100) as f32;
        let grey = 200 + (h >> 8 & 31) as u8;
        for (p, _, _) in self.region([x, top, 1.0, LENGTH]) {
            self.put(
                p,
                [grey, grey, grey.saturating_add(20), 255],
                depth,
                [-velocity[0], -velocity[1]],
            );
        }
    }

    /// A see-through grey puff drifting by `drift` a frame. It changes only
    /// the colour: the depth and vectors stay the background's.
    fn puff(&mut self, centre: [f32; 2], drift: [f32; 2], s: f32) {
        /// The puff's radius, in pixels.
        const RADIUS: f32 = 60.0;
        /// Its opacity at the centre.
        const DENSITY: f32 = 0.6;
        /// Its colour.
        const GREY: f32 = 210.0;
        let c = [centre[0] + drift[0] * s, centre[1] + drift[1] * s];
        // A pixel at the radius or past it is left as it was, so the square
        // around the circle need not reach the radius on the far side.
        let bounds = [c[0] - RADIUS, c[1] - RADIUS, 2.0 * RADIUS, 2.0 * RADIUS];
        for (i, x, y) in self.region(bounds) {
            let d2 = (x - c[0]) * (x - c[0]) + (y - c[1]) * (y - c[1]);
            let a = (DENSITY * (1.0 - d2 / (RADIUS * RADIUS))).max(0.0);
            let mix = |b: u8| (f32::from(b) * (1.0 - a) + GREY * a) as u8;
            let old = self.frame.colour[i];
            self.frame.colour[i] = [mix(old[0]), mix(old[1]), mix(old[2]), 255];
        }
    }

    /// A still rectangle [x, y, w, h] whose picture scrolls sideways by
    /// `scroll`, its vectors zero, as a video on a screen in a game.
    fn screen(&mut self, r: [f32; 4], scroll: f32, depth: f32, salt: u32) {
        for (i, x, y) in self.region(r) {
            self.put(
                i,
                texture(x - r[0] + scroll, y - r[1], salt),
                depth,
                [0.0, 0.0],
            );
        }
    }
}

struct Ui {
    width: u32,
    texels: Vec<[u8; 4]>,
}

impl Ui {
    fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            texels: vec![[0; 4]; width as usize * height as usize],
        }
    }

    fn cover(&mut self, r: [f32; 4], mut texel: impl FnMut(f32) -> Option<[u8; 4]>) {
        let w = self.width as usize;
        for (i, t) in self.texels.iter_mut().enumerate() {
            let (x, y) = ((i % w) as f32, (i / w) as f32);
            if within(x, r[0], r[2])
                && within(y, r[1], r[3])
                && let Some(c) = texel(x - r[0])
            {
                *t = c;
            }
        }
    }

    /// A solid rectangle.
    fn fill(&mut self, r: [f32; 4], colour: [u8; 4]) {
        self.cover(r, |_| Some(colour));
    }

    /// A rectangle of text-like strokes: two columns on, one off.
    fn text(&mut self, r: [f32; 4], colour: [u8; 4]) {
        /// Columns per stroke and gap.
        const PERIOD: i32 = 3;
        self.cover(r, |u| ((u as i32) % PERIOD != PERIOD - 1).then_some(colour));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 640;
    const H: u32 = 360;

    /// FNV-1a over frames' bytes, to pin what a scene draws.
    fn fnv(frames: &[Frame], ui: Option<&[[u8; 4]]>) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut eat = |b: u8| {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        for frame in frames {
            frame.colour.iter().flatten().for_each(|&b| eat(b));
            frame
                .depth
                .iter()
                .flat_map(|d| d.to_le_bytes())
                .for_each(&mut eat);
            frame
                .motion
                .iter()
                .flatten()
                .flat_map(|m| m.to_le_bytes())
                .for_each(&mut eat);
        }
        ui.into_iter().flatten().flatten().for_each(|&b| eat(b));
        h
    }

    #[test]
    fn every_scene_draws_what_it_drew() {
        let drawn: Vec<(&str, u64)> = Scene::ALL
            .iter()
            .map(|s| {
                let frames = [s.frame(W, H, 3), s.frame(W, H, 5)];
                (s.name(), fnv(&frames, s.ui(W, H).as_deref()))
            })
            .collect();
        assert_eq!(drawn, PINNED);
    }

    /// The scenes' hashes at 640x360, frames 3 and 5: two frames, so that
    /// a motion which happens to agree with another at one frame still
    /// shows. A deliberate change to a scene updates them.
    const PINNED: [(&str, u64); 6] = [
        ("plain", 0x5c8e4546c929c2de),
        ("hard", 0xd008fdff4aec89e7),
        ("foliage", 0x63a6a20b5cc442d5),
        ("rain", 0xf80c89dd83bc712d),
        ("smoke", 0x54f7728d9463bf01),
        ("banner", 0x671bc167f54a2f16),
    ];

    #[test]
    fn frames_move_on() {
        for scene in Scene::ALL {
            assert_ne!(
                scene.frame(W, H, 2),
                scene.frame(W, H, 3),
                "{}",
                scene.name()
            );
        }
    }

    #[test]
    fn vectors_point_to_where_a_pixel_was() {
        // Plain's first rectangle moves by (5, 2): a pixel inside it at frame
        // 3 showed the same colour at (x - 5, y - 2) at frame 2.
        let (before, after) = (Scene::Plain.frame(W, H, 2), Scene::Plain.frame(W, H, 3));
        let (x, y) = (130, 100);
        let at = |x: i32, y: i32| (y * W as i32 + x) as usize;
        let m = after.motion[at(x, y)];
        assert_eq!(m, [-5.0, -2.0]);
        assert_eq!(
            after.colour[at(x, y)],
            before.colour[at(x + m[0] as i32, y + m[1] as i32)]
        );
        // The background pans by (3, 1): its vectors are (3, 1).
        let (bx, by) = (20, 20);
        let b = after.motion[at(bx, by)];
        assert_eq!(b, [3.0, 1.0]);
        assert_eq!(after.colour[at(bx, by)], before.colour[at(bx + 3, by + 1)]);
    }

    #[test]
    fn foliage_writes_no_vectors_for_its_sway() {
        let frame = Scene::Foliage.frame(W, H, 1);
        assert!(frame.motion.iter().all(|m| *m == [0.0, 0.0]));
        assert!(frame.depth.iter().any(|&d| d < BACKGROUND_DEPTH));
        assert_ne!(Scene::Foliage.frame(W, H, 0).depth, frame.depth);
    }

    #[test]
    fn smoke_keeps_the_background_depth_and_vectors() {
        let frame = Scene::Smoke.frame(W, H, 2);
        let puff = (180 * W + 100) as usize;
        assert_eq!(
            (frame.depth[puff], frame.motion[puff]),
            (BACKGROUND_DEPTH, [2.0, 0.5])
        );
    }

    #[test]
    fn only_rain_has_no_ui_layer() {
        for scene in Scene::ALL {
            assert_eq!(
                scene.ui(W, H).is_none(),
                scene == Scene::Rain,
                "{}",
                scene.name()
            );
        }
    }

    #[test]
    fn sway_swings_three_pixels_each_way() {
        let offsets: Vec<f32> = (0..5).map(|k| sway(k as f32, 0)).collect();
        assert_eq!(offsets, [-3.0, 0.0, 3.0, 0.0, -3.0]);
        assert_eq!(sway(0.0, 2), 0.0);
    }

    #[test]
    fn odd_sizes_draw() {
        for scene in Scene::ALL {
            let f = scene.frame(646, 363, 4);
            assert_eq!(f.colour.len(), 646 * 363);
        }
    }
}

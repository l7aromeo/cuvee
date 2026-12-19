//! A CPU model of the generator's kernels in `shaders/interp.metal`, for tests.
//!
//! It computes what the passes compute, pixel by pixel, in plain f32, so a
//! test can check what a GPU made against it. A GPU rounds a few
//! operations differently (division, conversions to 8-bit), so the two may
//! differ by one in a byte; anything more is a defect in one of them.
//!
//! Every rule here mirrors one in the shader, and the comments name it.
//! Two GPUs agree with this model only as long as both follow the same
//! rules, so a change to a rule changes both.

/// No source landed on a pixel (`kEmpty`).
const EMPTY: u32 = u32::MAX;
/// Resolved depth of a pixel no source landed on (`kHole`); depth is 0 to 1.
const HOLE: f32 = 2.0;
/// Resolved depths at or below this are not holes (`kFilled`).
const FILLED: f32 = 1.5;
/// A fill's best depth before it has found any (`bestD`'s start).
const NONE: f32 = -1.0;
/// How far a hole looks for a pixel to copy, in rings (`kFillRadius`).
const FILL_RADIUS: i32 = 4;
/// Share of its depth by which a source's partner in the other frame may be
/// farther before its vector counts as missing (`kMissTol`).
pub const MISS_TOLERANCE: f32 = 0.005;
/// Phases below this are nearer the previous frame (`t < 0.5` in the splats).
const HALFWAY: f32 = 0.5;
/// Largest 8-bit value, which UNORM maps to 1.
const UNORM_MAX: f32 = 255.0;
/// Alpha of every texel the passes write.
const OPAQUE: u8 = 255;
/// A composited UI covers a pixel where a channel differs from the colour's
/// by more than this many 8-bit steps (`kUiDifference`, one and a half).
const UI_DIFFERENCE: u8 = 1;

/// One real frame, row by row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    /// RGBA8 colour, read as UNORM.
    pub colour: Vec<[u8; 4]>,
    /// Depth, 0 to 1.
    pub depth: Vec<f32>,
    /// Motion vectors: from a pixel to where it was in the frame before.
    pub motion: Vec<[f32; 2]>,
}

/// What one generate is told, as `interp.metal`'s `Args` holds it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Args<'a> {
    pub width: u32,
    pub height: u32,
    /// The phases, between the previous frame (0) and the newest (1).
    pub t: &'a [f32],
    /// Relative depth gap under which two candidates are one surface.
    pub depth_tolerance: f32,
    /// Motion vector units to pixels.
    pub motion_scale: [f32; 2],
    /// Larger depth is nearer.
    pub depth_inverted: bool,
}

/// Which pass decided a pixel's colour, and from what.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// resolve: both frames landed on one surface, blended by t.
    Blend,
    /// resolve: the previous frame's sample, nearer or alone.
    Previous,
    /// resolve: the newest frame's sample, nearer or alone.
    Current,
    /// fill: a hole that took the farthest pixel of its nearest ring.
    Fill,
    /// fill: a hole with no resolved pixel within reach, made black.
    Black,
}

/// One generated phase.
#[derive(Clone, Debug, PartialEq)]
pub struct Phase {
    pub texels: Vec<[u8; 4]>,
    /// Which pass decided each pixel before the UI layer.
    pub source: Vec<Source>,
    /// Whether the UI layer was laid over each pixel (composite).
    pub under_ui: Vec<bool>,
}

/// The UI the composite pass puts over every phase.
#[derive(Clone, Copy, Debug)]
pub enum Ui<'a> {
    /// A layer with its own alpha.
    Layer(&'a [[u8; 4]]),
    /// The newest frame with the UI composited over its colour: the UI is
    /// every pixel that differs from the colour (`uiComposited`).
    Composited(&'a [[u8; 4]]),
}

/// The phases the passes make from two real frames, and the UI if any.
pub fn generate(
    previous: &Frame,
    current: &Frame,
    ui: Option<Ui<'_>>,
    args: &Args<'_>,
) -> Vec<Phase> {
    let model = Model {
        args,
        previous,
        current,
    };
    let (best, index) = model.splat();
    let (mut phases, depths) = model.resolve(&best, &index);
    for (phase, depth) in phases.iter_mut().zip(&depths) {
        model.fill(phase, depth);
        if let Some(ui) = ui {
            composite(phase, ui, &current.colour);
        }
    }
    phases
}

/// A pixel's place, signed so that landings off the screen can be told.
type Point = [i32; 2];

/// A phase's two planes of one value per pixel: from the newest frame, then
/// from the previous one.
type Planes = [Vec<u32>; 2];

/// The newest and the previous frame's sample at a pixel: each one's depth
/// key, its vector in pixels, and whether that vector misses.
type Sources = [(f32, [f32; 2], bool); 2];

struct Model<'a> {
    args: &'a Args<'a>,
    previous: &'a Frame,
    current: &'a Frame,
}

impl Model<'_> {
    fn pixels(&self) -> usize {
        self.args.width as usize * self.args.height as usize
    }

    fn inside(&self, p: Point) -> bool {
        p[0] >= 0 && p[1] >= 0 && p[0] < self.args.width as i32 && p[1] < self.args.height as i32
    }

    fn lin(&self, p: Point) -> usize {
        p[1] as usize * self.args.width as usize + p[0] as usize
    }

    fn points(&self) -> impl Iterator<Item = Point> + use<> {
        let (w, h) = (self.args.width as i32, self.args.height as i32);
        (0..h).flat_map(move |y| (0..w).map(move |x| [x, y]))
    }

    /// Depth as the splat compares it: smaller is nearer (`depthKey`).
    fn key(&self, d: f32) -> f32 {
        if self.args.depth_inverted { 1.0 - d } else { d }
    }

    /// Whether a source sample at p, with depth key z and vector v into the
    /// other frame, is foreground whose vector misses (`missing`): nothing
    /// as near as it in the 3x3 around where v points.
    fn missing(&self, p: Point, z: f32, v: [f32; 2], from_current: bool) -> bool {
        let other = if from_current {
            self.previous
        } else {
            self.current
        };
        let c = land(p, v, 1.0);
        let mut nearest = HOLE;
        for j in -1..=1 {
            for k in -1..=1 {
                let n = offset(c, k, j);
                if !self.inside(n) {
                    // Off the screen: no evidence either way.
                    return false;
                }
                nearest = nearest.min(self.key(other.depth[self.lin(n)]));
            }
        }
        nearest > z * (1.0 + MISS_TOLERANCE)
    }

    /// Both splats' view of the two samples at p (`sources`): each one's
    /// vector, depth key, and whether it keeps only the phases nearer its
    /// own frame.
    fn sources(&self, p: Point) -> Sources {
        let i = self.lin(p);
        let s = self.args.motion_scale;
        let mc = self.current.motion[i];
        let mp = self.previous.motion[i];
        let vc = [mc[0] * s[0], mc[1] * s[1]];
        let vp = [-mp[0] * s[0], -mp[1] * s[1]];
        let zc = self.key(self.current.depth[i]);
        let zp = self.key(self.previous.depth[i]);
        [
            (zc, vc, self.missing(p, zc, vc, true)),
            (zp, vp, self.missing(p, zp, vp, false)),
        ]
    }

    /// Where each sample at p, as `sources` gives them, lands in phase t,
    /// or None where it is not shown (a missing vector's sample shows only
    /// nearer its own frame).
    fn landings(&self, p: Point, sources: Sources, t: f32) -> [Option<(Point, u32)>; 2] {
        let [(zc, vc, mc), (zp, vp, mp)] = sources;
        let qc = land(p, vc, 1.0 - t);
        let qp = land(p, vp, t);
        let shown_c = !(mc && t < HALFWAY) && self.inside(qc);
        let shown_p = !(mp && t >= HALFWAY) && self.inside(qp);
        [
            shown_c.then_some((qc, zc.to_bits())),
            shown_p.then_some((qp, zp.to_bits())),
        ]
    }

    /// splat_depth then splat_index. Planes per phase: 0 from the newest
    /// frame, 1 from the previous one. The nearest depth wins (min on the
    /// depth's bits, which order as the depths do for non-negative depths).
    /// Tie rule: among sources at the winning depth, the lowest pixel index
    /// wins, as in interp.metal's splat_index; a change there changes it here.
    fn splat(&self) -> (Vec<Planes>, Vec<Planes>) {
        let empty = || [vec![EMPTY; self.pixels()], vec![EMPTY; self.pixels()]];
        let mut best: Vec<_> = self.args.t.iter().map(|_| empty()).collect();
        let mut index: Vec<_> = self.args.t.iter().map(|_| empty()).collect();
        for p in self.points() {
            let sources = self.sources(p);
            for (i, &t) in self.args.t.iter().enumerate() {
                for (plane, landing) in self.landings(p, sources, t).into_iter().enumerate() {
                    if let Some((q, z)) = landing {
                        let at = &mut best[i][plane][self.lin(q)];
                        *at = (*at).min(z);
                    }
                }
            }
        }
        for p in self.points() {
            let me = self.lin(p) as u32;
            let sources = self.sources(p);
            for (i, &t) in self.args.t.iter().enumerate() {
                for (plane, landing) in self.landings(p, sources, t).into_iter().enumerate() {
                    if let Some((q, z)) = landing {
                        let at = self.lin(q);
                        if best[i][plane][at] == z {
                            index[i][plane][at] = index[i][plane][at].min(me);
                        }
                    }
                }
            }
        }
        (best, index)
    }

    /// resolve: per phase, both candidates blended by t where their depths
    /// are one surface, else the nearer, alone or with ties to the newest.
    /// Returns each phase and its resolved depths, HOLE where none landed.
    fn resolve(&self, best: &[Planes], index: &[Planes]) -> (Vec<Phase>, Vec<Vec<f32>>) {
        let mut phases = Vec::new();
        let mut depths = Vec::new();
        for (i, &t) in self.args.t.iter().enumerate() {
            let mut phase = Phase {
                texels: vec![[0, 0, 0, OPAQUE]; self.pixels()],
                source: vec![Source::Black; self.pixels()],
                under_ui: vec![false; self.pixels()],
            };
            let mut depth = vec![HOLE; self.pixels()];
            for q in 0..self.pixels() {
                let (bc, bp) = (best[i][0][q], best[i][1][q]);
                let (hc, hp) = (bc != EMPTY, bp != EMPTY);
                if !hc && !hp {
                    continue;
                }
                let (dc, dp) = (f32::from_bits(bc), f32::from_bits(bp));
                let cc = if hc {
                    unorm(self.current.colour[index[i][0][q] as usize])
                } else {
                    [0.0; 4]
                };
                let cp = if hp {
                    unorm(self.previous.colour[index[i][1][q] as usize])
                } else {
                    [0.0; 4]
                };
                let same = hp && hc && (dp - dc).abs() <= self.args.depth_tolerance * dp.max(dc);
                let (c, d, source) = if same {
                    (lerp(cp, cc, t), dp.min(dc), Source::Blend)
                } else if hp && (!hc || dp < dc) {
                    (cp, dp, Source::Previous)
                } else {
                    (cc, dc, Source::Current)
                };
                phase.texels[q] = store(c);
                phase.source[q] = source;
                depth[q] = d;
            }
            phases.push(phase);
            depths.push(depth);
        }
        (phases, depths)
    }

    /// fill: a hole takes the farthest resolved pixel of the nearest ring
    /// (radius 1 to FILL_RADIUS) that has one, the first in row order among
    /// equals; with none, black.
    fn fill(&self, phase: &mut Phase, depth: &[f32]) {
        let resolved = phase.texels.clone();
        for q in self.points() {
            let at = self.lin(q);
            if depth[at] <= FILLED {
                continue;
            }
            // Depths are 0 to 1, so any resolved one beats NONE.
            let mut best_depth = NONE;
            let mut best = at;
            // The kernel's `for (r = 1; r <= kFillRadius && bestD < 0; r++)`.
            for r in 1..=FILL_RADIUS {
                if best_depth >= 0.0 {
                    break;
                }
                for j in -r..=r {
                    for k in -r..=r {
                        if j.abs().max(k.abs()) != r {
                            continue;
                        }
                        let n = offset(q, k, j);
                        if !self.inside(n) {
                            continue;
                        }
                        let nd = depth[self.lin(n)];
                        if nd <= FILLED && nd > best_depth {
                            best_depth = nd;
                            best = self.lin(n);
                        }
                    }
                }
            }
            (phase.texels[at], phase.source[at]) = if best_depth >= 0.0 {
                (resolved[best], Source::Fill)
            } else {
                ([0, 0, 0, OPAQUE], Source::Black)
            };
        }
    }
}

/// composite: the UI layer over every pixel it covers, by its alpha.
fn composite(phase: &mut Phase, ui: Ui<'_>, colour: &[[u8; 4]]) {
    let (texels, composited) = match ui {
        Ui::Layer(texels) => (texels, false),
        Ui::Composited(texels) => (texels, true),
    };
    let pixels = phase.texels.iter_mut().zip(&mut phase.under_ui);
    for (((texel, under), u), c) in pixels.zip(texels).zip(colour) {
        let alpha = if composited {
            let differs = (0..3).any(|i| u[i].abs_diff(c[i]) > UI_DIFFERENCE);
            if differs { 1.0 } else { 0.0 }
        } else {
            unorm(*u)[3]
        };
        if alpha <= 0.0 {
            continue;
        }
        *texel = store(lerp(unorm(*texel), unorm(*u), alpha));
        *under = true;
    }
}

/// The pixel k across and j down from p.
fn offset(p: Point, k: i32, j: i32) -> Point {
    [p[0] + k, p[1] + j]
}

/// Where p goes along v scaled by s, to the nearest pixel, halves to even
/// (the kernels' `rint`).
fn land(p: Point, v: [f32; 2], s: f32) -> Point {
    let at = |i: usize| (p[i] as f32 + v[i] * s).round_ties_even() as i32;
    [at(0), at(1)]
}

/// An RGBA8 texel read through a UNORM view.
fn unorm(texel: [u8; 4]) -> [f32; 4] {
    texel.map(|b| f32::from(b) / UNORM_MAX)
}

/// A colour written through a UNORM view, its alpha opaque.
fn store(c: [f32; 4]) -> [u8; 4] {
    let b = |v: f32| (v.clamp(0.0, 1.0) * UNORM_MAX).round_ties_even() as u8;
    [b(c[0]), b(c[1]), b(c[2]), OPAQUE]
}

/// The kernels' blend: x + s * (y - x), written out as the kernels do.
fn lerp(x: [f32; 4], y: [f32; 4], s: f32) -> [f32; 4] {
    [0, 1, 2, 3].map(|i| x[i] + s * (y[i] - x[i]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 9;
    const H: u32 = 5;
    const FAR: f32 = 0.9;
    const NEAR: f32 = 0.3;

    /// A frame of one colour at one depth, with no motion.
    fn flat(colour: [u8; 4], depth: f32) -> Frame {
        let n = (W * H) as usize;
        Frame {
            colour: vec![colour; n],
            depth: vec![depth; n],
            motion: vec![[0.0, 0.0]; n],
        }
    }

    fn args(t: &[f32]) -> Args<'_> {
        Args {
            width: W,
            height: H,
            t,
            depth_tolerance: 0.002,
            motion_scale: [1.0, 1.0],
            depth_inverted: false,
        }
    }

    fn at(x: i32, y: i32) -> usize {
        (y * W as i32 + x) as usize
    }

    #[test]
    fn a_still_surface_blends_by_t() {
        let previous = flat([0, 100, 200, 255], FAR);
        let current = flat([200, 100, 0, 255], FAR);
        let phases = generate(&previous, &current, None, &args(&[0.25, 0.5]));
        assert_eq!(phases[0].texels[0], [50, 100, 150, 255]);
        assert_eq!(phases[1].texels[0], [100, 100, 100, 255]);
        assert!(
            phases
                .iter()
                .all(|p| p.source.iter().all(|&s| s == Source::Blend))
        );
    }

    #[test]
    fn depths_past_the_tolerance_are_two_surfaces() {
        let previous = flat([10, 10, 10, 255], FAR);
        let near = flat([250, 250, 250, 255], FAR * (1.0 - 0.003));
        let phases = generate(&previous, &near, None, &args(&[0.5]));
        assert_eq!(phases[0].source[0], Source::Current);
        assert_eq!(phases[0].texels[0], [250, 250, 250, 255]);
        let within = flat([250, 250, 250, 255], FAR * (1.0 - 0.001));
        assert_eq!(
            generate(&previous, &within, None, &args(&[0.5]))[0].source[0],
            Source::Blend
        );
    }

    #[test]
    fn the_nearer_frame_wins_and_ties_go_to_the_newest() {
        let near = flat([1, 2, 3, 255], NEAR);
        let far = flat([9, 9, 9, 255], FAR);
        let tol = Args {
            depth_tolerance: 0.0,
            ..args(&[0.5])
        };
        assert_eq!(
            generate(&near, &far, None, &tol)[0].source[0],
            Source::Previous
        );
        assert_eq!(
            generate(&far, &near, None, &tol)[0].source[0],
            Source::Current
        );
    }

    #[test]
    fn inverted_depth_makes_larger_nearer() {
        let large = flat([1, 2, 3, 255], FAR);
        let small = flat([9, 9, 9, 255], NEAR);
        let inverted = Args {
            depth_inverted: true,
            ..args(&[0.5])
        };
        assert_eq!(
            generate(&large, &small, None, &inverted)[0].source[0],
            Source::Previous
        );
        assert_eq!(
            generate(&large, &small, None, &args(&[0.5]))[0].source[0],
            Source::Current
        );
    }

    #[test]
    fn inverted_depth_compares_one_minus_depth() {
        // Keys 0.1 and 0.0997 are 0.3 % apart: past the 0.2 % tolerance,
        // so two surfaces, of which the current is nearer. A key that only
        // kept the order, such as 1 / depth, would put them 0.03 % apart.
        let previous = flat([1, 2, 3, 255], 0.9);
        let current = flat([9, 9, 9, 255], 0.9003);
        let inverted = Args {
            depth_inverted: true,
            ..args(&[0.5])
        };
        assert_eq!(
            generate(&previous, &current, None, &inverted)[0].source[at(4, 2)],
            Source::Current
        );
    }

    /// Frames whose every pixel flies off the screen, so that only the
    /// pixels `keep` names, kept still in `frame`, land anywhere.
    fn emptied(keep: &[(i32, i32, u8)], in_current: bool) -> (Frame, Frame) {
        let mut previous = flat([0, 0, 0, 255], FAR);
        let mut current = flat([0, 0, 0, 255], FAR);
        for frame in [&mut previous, &mut current] {
            frame.motion = vec![[-30.0, 0.0]; (W * H) as usize];
        }
        let frame = if in_current {
            &mut current
        } else {
            &mut previous
        };
        for &(x, y, c) in keep {
            frame.motion[at(x, y)] = [0.0, 0.0];
            frame.colour[at(x, y)] = [c, c, c, 255];
        }
        (previous, current)
    }

    #[test]
    fn a_pixel_only_one_frame_reaches_takes_that_frame_s_sample() {
        for (in_current, source) in [(true, Source::Current), (false, Source::Previous)] {
            let (previous, current) = emptied(&[(4, 2, 70)], in_current);
            let p = &generate(&previous, &current, None, &args(&[0.5]))[0];
            assert_eq!(
                (p.texels[at(4, 2)], p.source[at(4, 2)]),
                ([70, 70, 70, 255], source)
            );
        }
    }

    #[test]
    fn a_hole_fills_from_as_far_as_the_fill_radius_and_no_farther() {
        let (previous, current) = emptied(&[(0, 2, 70)], true);
        let p = &generate(&previous, &current, None, &args(&[0.5]))[0];
        let edge = FILL_RADIUS;
        assert_eq!(
            (p.texels[at(edge, 2)], p.source[at(edge, 2)]),
            ([70, 70, 70, 255], Source::Fill)
        );
        assert_eq!(
            (p.texels[at(edge + 1, 2)], p.source[at(edge + 1, 2)]),
            ([0, 0, 0, 255], Source::Black)
        );
    }

    #[test]
    fn a_ring_with_a_pixel_at_depth_zero_ends_the_search() {
        // (3, 2), next to the hole at (4, 2), is at depth 0, the nearest
        // there is; (1, 2), three rings out, is far. The first ring that
        // has any resolved pixel decides, however near that pixel is.
        let (previous, mut current) = emptied(&[(3, 2, 70), (1, 2, 90)], true);
        current.depth[at(3, 2)] = 0.0;
        let p = &generate(&previous, &current, None, &args(&[0.75]))[0];
        assert_eq!(
            (p.texels[at(4, 2)], p.source[at(4, 2)]),
            ([70, 70, 70, 255], Source::Fill)
        );
    }

    /// The newest frame with a near pixel at (4, 2) that moved 2 to the
    /// right: it was at (2, 2), and motion points there.
    fn moved() -> (Frame, Frame) {
        let mut previous = flat([0, 0, 0, 255], FAR);
        let mut current = flat([0, 0, 0, 255], FAR);
        previous.colour[at(2, 2)] = [255, 0, 0, 255];
        previous.depth[at(2, 2)] = NEAR;
        previous.motion[at(2, 2)] = [-2.0, 0.0];
        current.colour[at(4, 2)] = [255, 0, 0, 255];
        current.depth[at(4, 2)] = NEAR;
        current.motion[at(4, 2)] = [-2.0, 0.0];
        (previous, current)
    }

    #[test]
    fn samples_land_along_their_vectors() {
        let (previous, current) = moved();
        let phases = generate(&previous, &current, None, &args(&[0.5]));
        assert_eq!(phases[0].texels[at(3, 2)], [255, 0, 0, 255]);
        assert_eq!(phases[0].source[at(3, 2)], Source::Blend);
    }

    #[test]
    fn the_motion_scale_scales_vectors() {
        let (mut previous, mut current) = moved();
        previous.motion[at(2, 2)] = [-1.0, 0.0];
        current.motion[at(4, 2)] = [-1.0, 0.0];
        let scaled = Args {
            motion_scale: [2.0, 1.0],
            ..args(&[0.5])
        };
        // Both samples land there only when both vectors are scaled.
        let p = &generate(&previous, &current, None, &scaled)[0];
        assert_eq!(
            (p.texels[at(3, 2)], p.source[at(3, 2)]),
            ([255, 0, 0, 255], Source::Blend)
        );
        // Vertically: from (4, 0) to (4, 4), told as 2 scaled by 2.
        let mut previous = flat([0, 0, 0, 255], FAR);
        let mut current = flat([0, 0, 0, 255], FAR);
        previous.colour[at(4, 0)] = [0, 0, 255, 255];
        previous.depth[at(4, 0)] = NEAR;
        previous.motion[at(4, 0)] = [0.0, -2.0];
        current.colour[at(4, 4)] = [0, 0, 255, 255];
        current.depth[at(4, 4)] = NEAR;
        current.motion[at(4, 4)] = [0.0, -2.0];
        let vertical = Args {
            motion_scale: [1.0, 2.0],
            ..args(&[0.5])
        };
        let p = &generate(&previous, &current, None, &vertical)[0];
        assert_eq!(
            (p.texels[at(4, 2)], p.source[at(4, 2)]),
            ([0, 0, 255, 255], Source::Blend)
        );
    }

    #[test]
    fn landings_round_halves_to_even() {
        // From x = 4 back by 3 at t = 0.5 lands at 2.5, which rounds to 2,
        // not 3 as rounding halves away from zero would.
        let previous = flat([0, 0, 0, 255], FAR);
        let mut current = flat([0, 0, 0, 255], FAR);
        current.colour[at(4, 2)] = [255, 0, 0, 255];
        current.depth[at(4, 2)] = NEAR;
        current.motion[at(4, 2)] = [-3.0, 0.0];
        let p = &generate(&previous, &current, None, &args(&[0.5]))[0];
        assert_eq!(
            (p.texels[at(2, 2)], p.source[at(2, 2)]),
            ([255, 0, 0, 255], Source::Current)
        );
        assert_eq!(p.texels[at(3, 2)], [0, 0, 0, 255]);
    }

    #[test]
    fn a_missing_vector_shows_only_nearer_its_own_frame() {
        // A near pixel that moved but reports no motion: where its vector
        // points, the other frame is far, so its vector misses.
        let mut previous = flat([0, 0, 0, 255], FAR);
        let mut current = flat([0, 0, 0, 255], FAR);
        current.colour[at(4, 2)] = [0, 255, 0, 255];
        current.depth[at(4, 2)] = NEAR;
        previous.colour[at(2, 2)] = [0, 0, 255, 255];
        previous.depth[at(2, 2)] = NEAR;
        let phases = generate(&previous, &current, None, &args(&[0.25, 0.75]));
        // Nearer the previous frame, only the previous sample shows.
        assert_eq!(phases[0].texels[at(2, 2)], [0, 0, 255, 255]);
        assert_eq!(phases[0].texels[at(4, 2)], [0, 0, 0, 255]);
        // Nearer the newest, only the newest.
        assert_eq!(phases[1].texels[at(4, 2)], [0, 255, 0, 255]);
        assert_eq!(phases[1].texels[at(2, 2)], [0, 0, 0, 255]);
    }

    #[test]
    fn a_partner_within_the_miss_tolerance_is_not_missing() {
        let mut previous = flat([0, 0, 0, 255], FAR);
        let mut current = flat([0, 0, 0, 255], FAR);
        current.colour[at(4, 2)] = [0, 255, 0, 255];
        current.depth[at(4, 2)] = NEAR;
        // The previous frame is a hair farther around (4, 2): within 0.5 %.
        for y in 1..=3 {
            for x in 3..=5 {
                previous.depth[at(x, y)] = NEAR * 1.004;
            }
        }
        let phases = generate(&previous, &current, None, &args(&[0.25]));
        assert_eq!(phases[0].texels[at(4, 2)], [0, 255, 0, 255]);
        // Exactly at the tolerance is still within it.
        for y in 1..=3 {
            for x in 3..=5 {
                previous.depth[at(x, y)] = NEAR * (1.0 + MISS_TOLERANCE);
            }
        }
        let phases = generate(&previous, &current, None, &args(&[0.25]));
        assert_eq!(phases[0].texels[at(4, 2)], [0, 255, 0, 255]);
        for y in 1..=3 {
            for x in 3..=5 {
                previous.depth[at(x, y)] = NEAR * 1.006;
            }
        }
        let phases = generate(&previous, &current, None, &args(&[0.25]));
        assert_eq!(phases[0].texels[at(4, 2)], [0, 0, 0, 255]);
    }

    #[test]
    fn a_vector_off_the_screen_is_no_evidence() {
        // At the edge, the 3x3 around where the vector points leaves the
        // screen, so the sample is shown in every phase.
        let mut previous = flat([0, 0, 0, 255], FAR);
        let mut current = flat([0, 0, 0, 255], FAR);
        current.colour[at(0, 2)] = [0, 255, 0, 255];
        current.depth[at(0, 2)] = NEAR;
        previous.depth[at(0, 2)] = FAR;
        let phases = generate(&previous, &current, None, &args(&[0.25]));
        assert_eq!(phases[0].texels[at(0, 2)], [0, 255, 0, 255]);
    }

    #[test]
    fn equal_depths_take_the_lowest_source_index() {
        // Two newest-frame pixels of one depth land on (4, 2) halfway back
        // along their vectors: (3, 2), which came from (5, 2), and (5, 2),
        // which came from (3, 2). The lower index, (3, 2), wins.
        let mut previous = flat([0, 0, 0, 255], FAR);
        let mut current = flat([0, 0, 0, 255], FAR);
        previous.depth = vec![HOLE - 1.0; (W * H) as usize];
        current.colour[at(3, 2)] = [200, 0, 0, 255];
        current.motion[at(3, 2)] = [2.0, 0.0];
        current.colour[at(5, 2)] = [0, 0, 200, 255];
        current.motion[at(5, 2)] = [-2.0, 0.0];
        current.colour[at(4, 2)] = [0, 200, 0, 255];
        current.depth[at(4, 2)] = 0.95;
        let phases = generate(&previous, &current, None, &args(&[0.5]));
        assert_eq!(phases[0].texels[at(4, 2)], [200, 0, 0, 255]);
    }

    #[test]
    fn a_hole_takes_the_farthest_of_its_nearest_ring() {
        // Every sample lands off the screen but two that stay: (6, 2) near
        // and (8, 2) far, so phase 0.5 is holes around them.
        let mut previous = flat([0, 0, 0, 255], FAR);
        let mut current = flat([0, 0, 0, 255], FAR);
        for frame in [&mut previous, &mut current] {
            frame.motion = vec![[-30.0, 0.0]; (W * H) as usize];
        }
        current.motion[at(6, 2)] = [0.0, 0.0];
        current.colour[at(6, 2)] = [10, 20, 30, 255];
        current.depth[at(6, 2)] = NEAR;
        current.motion[at(8, 2)] = [0.0, 0.0];
        current.colour[at(8, 2)] = [40, 50, 60, 255];
        current.depth[at(8, 2)] = FAR;
        let phases = generate(&previous, &current, None, &args(&[0.5]));
        let p = &phases[0];
        // (7, 2) has both in ring 1 and takes the farther, (8, 2).
        assert_eq!(
            (p.texels[at(7, 2)], p.source[at(7, 2)]),
            ([40, 50, 60, 255], Source::Fill)
        );
        // (3, 2) is 3 from (6, 2): ring 3 reaches it.
        assert_eq!(p.texels[at(3, 2)], [10, 20, 30, 255]);
        // (1, 2) is 5 away: past the fill radius, black.
        assert_eq!(
            (p.texels[at(1, 2)], p.source[at(1, 2)]),
            ([0, 0, 0, 255], Source::Black)
        );
        // (2, 2) is 4 away: the last ring.
        assert_eq!(p.source[at(2, 2)], Source::Fill);
    }

    #[test]
    fn equal_fill_candidates_take_the_first_in_row_order() {
        let mut previous = flat([0, 0, 0, 255], FAR);
        let mut current = flat([0, 0, 0, 255], FAR);
        for frame in [&mut previous, &mut current] {
            frame.motion = vec![[-30.0, 0.0]; (W * H) as usize];
        }
        for (x, y, c) in [(4, 1, 70u8), (4, 3, 90u8)] {
            current.motion[at(x, y)] = [0.0, 0.0];
            current.colour[at(x, y)] = [c, c, c, 255];
        }
        let p = &generate(&previous, &current, None, &args(&[0.5]))[0];
        assert_eq!(p.texels[at(4, 2)], [70, 70, 70, 255]);
        // Within a row, the leftmost.
        let (previous, current) = emptied(&[(5, 2, 90), (3, 2, 70)], true);
        let p = &generate(&previous, &current, None, &args(&[0.5]))[0];
        assert_eq!(p.texels[at(4, 2)], [70, 70, 70, 255]);
    }

    #[test]
    fn the_ui_layer_goes_over_by_its_alpha() {
        let previous = flat([0, 0, 0, 255], FAR);
        let current = flat([0, 0, 0, 255], FAR);
        let mut ui = vec![[0u8; 4]; (W * H) as usize];
        ui[0] = [255, 255, 255, 255];
        ui[1] = [255, 0, 0, 128];
        ui[2] = [255, 255, 255, 0];
        let p = &generate(&previous, &current, Some(Ui::Layer(&ui)), &args(&[0.5]))[0];
        assert_eq!(p.texels[0], [255, 255, 255, 255]);
        assert_eq!(p.texels[1], [128, 0, 0, 255]);
        assert_eq!(p.texels[2], [0, 0, 0, 255]);
        assert_eq!(&p.under_ui[..3], &[true, true, false]);
    }

    #[test]
    fn a_composited_ui_is_where_it_differs_from_the_colour() {
        let previous = flat([0, 0, 0, 255], FAR);
        let current = flat([10, 20, 30, 255], FAR);
        let mut ui = current.colour.clone();
        // Each channel alone, by two steps; then one step, a rounding.
        ui[0] = [12, 20, 30, 255];
        ui[1] = [10, 18, 30, 255];
        ui[2] = [10, 20, 32, 0];
        ui[3] = [11, 21, 29, 255];
        let p = &generate(
            &previous,
            &current,
            Some(Ui::Composited(&ui)),
            &args(&[0.5]),
        )[0];
        // Taken whole, whatever its alpha.
        assert_eq!(
            &p.texels[..3],
            &[[12, 20, 30, 255], [10, 18, 30, 255], [10, 20, 32, 255]]
        );
        assert_eq!(&p.under_ui[..5], &[true, true, true, false, false]);
        // Not under the UI, off by a rounding or not at all: the generated
        // colour, a blend of the two frames.
        assert_eq!(p.texels[3], [5, 10, 15, 255]);
        assert_eq!(p.texels[4], [5, 10, 15, 255]);
    }

    #[test]
    fn stores_clamp_round_and_are_opaque() {
        assert_eq!(store([-0.5, 1.5, 0.2, 0.0]), [0, 255, 51, 255]);
        assert_eq!(store([0.5, 0.0, 0.0, 0.0])[0], 128);
    }
}

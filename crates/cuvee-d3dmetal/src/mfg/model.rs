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

pub mod hud;
pub mod scale;
mod unmix;
pub mod upsample;

pub use unmix::Estimate;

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
/// How far past FILL_RADIUS a hole looks along FILL_RAYS, in pixels
/// (`kFillReach`). A hole is as wide as two surfaces' motions part between
/// the frames: game vectors that are wrong at a swinging object's edge left
/// cracks 10 to 15 pixels wide at 1728x972, and a fast pan's edge band is
/// as wide as its step. 64 pixels covers motions parting by a twentieth of
/// a 1280-pixel-wide frame each frame.
const FILL_REACH: i32 = 64;
/// FILL_RAYS before this one are along an axis, the rest diagonal, whose
/// steps are sqrt 2 long (`kFillStraight`).
const FILL_STRAIGHT: usize = 4;
/// The directions a hole looks along past its rings (`kFillRays`): both
/// axes and both diagonals, each way.
const FILL_RAYS: [[i32; 2]; 8] = [
    [1, 0],
    [-1, 0],
    [0, 1],
    [0, -1],
    [1, 1],
    [-1, 1],
    [1, -1],
    [-1, -1],
];
/// Share of distance by which a source must be nearer than everything
/// around where its vector points in the other frame for that vector to
/// count as missing (`kMissShare`). Taken on nearness (1 - key), as
/// SURFACE_SHARE is, so it means the same at any range; the key's own gap
/// shrinks with distance until no far sample ever missed. 10 % is above the
/// depth a surface really changes by between two frames, which is not a
/// miss.
pub const MISS_SHARE: f32 = 0.1;
/// How far around where a source's vector points the miss test looks for
/// something as near (`kMissReach`), in pixels each way. A fast surface's
/// landing can miss its own outline by 2 to 4 pixels while its vector is
/// right (17 pixels of motion is common), and a test that looked only 1
/// pixel away dropped those samples from one frame; 5 keeps them.
const MISS_REACH: i32 = 5;
/// Share of distance within which two depth keys are one surface
/// (`kSurfaceShare`), for the tests that must hold at any range: whether the
/// newest frame's pixel landing on a previous one is that pixel's own
/// surface. Keys bunch up with distance, so a gap in the key itself merges
/// far surfaces; nearness (1 - key) is proportional to 1 / distance in both
/// depth conventions. 5 % kept Bistro's far facades apart from what stands
/// before them in the replays, where the key's own tolerance did not.
const SURFACE_SHARE: f32 = 0.05;
/// Largest share of the chord between a previous-frame sample's two real
/// positions by which its curve through the frame before may part from that
/// chord (`kCurveLimit`): half, a turn of up to 180 degrees between the two
/// intervals. A curve that bends more comes from a bad vector, such as one
/// across a hitch or a cut the game did not report.
const CURVE_LIMIT: f32 = 0.5;
/// Farthest apart, in pixels along either axis, two neighbouring samples'
/// landings can be once the footprint's gates pass them (`kFootMax`): they
/// start a pixel apart, FOOT_VECTOR and FOOT_DEVIATION hold how far they
/// part to less than another pixel by t = 1, and landings less than 2
/// apart round at most 2 apart. In the replays the pixels a stretch left
/// bare lay up to 4 pixels from their surface's nearest landing; spanning
/// those needs a footprint without FOOT_DEVIATION, and a larger FOOT_MAX.
const FOOT_MAX: i32 = 2;
const _: () = assert!(1.0 + FOOT_VECTOR + FOOT_DEVIATION < FOOT_MAX as f32);
/// Points the footprint marks along a span: every half pixel of the longest
/// span, 2 * FOOT_MAX, so it reaches each pixel a span crosses
/// (`kFootSteps`).
const FOOT_STEPS: i32 = 4;
/// How far from a pixel the footprint pass looks for the real winners whose
/// pairs may mark it (`kFootReach`): a span of FOOT_MAX has its exact ends
/// less than FOOT_MAX apart, so every point it marks lands within
/// FOOT_MAX / 2 pixels of its nearer end's landing.
const FOOT_REACH: i32 = 1;
/// Most the game's own vectors of two neighbouring samples may differ, in
/// pixels, for the footprint to span them (`kFootVector`). One surface's
/// vectors are continuous; a thin object standing 2 % before the surface
/// behind it passes the same-surface test yet moves apart from it (5.5
/// against 4.0 pixels in the Bistro replay), and spanning the two smears the
/// object over the ground it uncovers.
const FOOT_VECTOR: f32 = 0.5;
/// Most two neighbouring samples' second-order deviations may differ, in
/// pixels, for the footprint to span them (`kFootDeviation`). A sample's
/// deviation is how far its landing lies from where its own game vector
/// takes it: none in the newest frame's plane, its curve's departure in the
/// previous one (`previous_shift`). Two ends placed along different paths,
/// one through its place in the newest frame and one extrapolated, or
/// through two places that disagree, part by the paths' difference, not by
/// a stretch, and spanning them smears a surface over what it uncovered.
/// A quarter pixel kept the replays' trailing edges as they were and most
/// of their outline gain.
const FOOT_DEVIATION: f32 = 0.25;
/// Set on a footprint's depth bits (`kFootBit`). Keys lie in 0 to 1, whose
/// bits are at most 0x3F80_0000, so with it a footprint orders after every
/// real landing and before EMPTY, and footprints keep their keys' order: a
/// real landing always takes a pixel, the nearest footprint one no sample
/// landed on.
const FOOT_BIT: u32 = 0x4000_0000;
/// Phases below this are nearer the previous frame (`t < 0.5` in the splats).
const HALFWAY: f32 = 0.5;
/// Added to a place before it is floored, to round it to its nearest pixel
/// with halves up (`land`).
const HALF_PIXEL: f32 = 0.5;
/// Largest 8-bit value, which UNORM maps to 1.
const UNORM_MAX: f32 = 255.0;
/// Alpha of every texel the passes write.
const OPAQUE: u8 = 255;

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
    /// The previous frame's interval over the newest one's, in the game's
    /// time: how far before the previous frame the one its vectors point to
    /// lies (`prevStep`). 0 when that frame is not of the same run (the
    /// previous frame is the first since a reset), which leaves the
    /// previous frame's samples on first order.
    pub prev_step: f32,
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
    /// fill: a hole that took the winners of the farthest pixel of its
    /// nearest ring, or of its rays' first.
    Fill,
    /// fill: a hole with no resolved pixel within reach, which took the
    /// colour at its own place of whichever real frame is farther there:
    /// the background, where the other frame shows the object that moved.
    Behind,
}

/// Each of FILL_RAYS' first hit from a hole: its step count, depth and
/// index.
type RayHits = [Option<(i32, f32, usize)>; FILL_RAYS.len()];

/// What a pixel's winners give it (`keptColour`).
#[derive(Clone, Copy, Debug)]
enum Taken {
    /// Its colour.
    Colour([f32; 4]),
    /// A fill whose revealed reads were all refused, with its winner's own
    /// texel for when nothing else is found.
    Refused([f32; 4]),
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

/// What the generator kept of the last frame's composited UI at the
/// output's size: the UI, and the k fit at each pixel.
#[derive(Clone, Copy, Debug)]
pub struct KeptUi<'a> {
    pub ui: &'a [[u8; 4]],
    pub estimates: &'a [Estimate],
}

/// The UI the composite pass puts over every phase.
#[derive(Clone, Copy, Debug)]
pub enum Ui<'a> {
    /// A layer with its own alpha.
    Layer(&'a [[u8; 4]]),
    /// The newest frame with the UI composited over its colour: the UI is
    /// every pixel that differs from the colour (`uiComposited`). Over each
    /// phase it goes by its own alpha where the last frame's UI tells it
    /// (`unmix`), else whole. `previous` is that UI when the generator
    /// kept it: the last generate had a composited UI too, with no reset
    /// since. `levels` is the largest value a channel of the UI's and the
    /// colour's texture holds (255, or 1023 at 10 bits): `unmix` reads
    /// them as the kernels do, since it magnifies their roundings.
    Composited {
        current: &'a [[u8; 4]],
        previous: Option<KeptUi<'a>>,
        levels: u16,
    },
    /// No UI given: the HUD found in each frame's colour, as
    /// [`hud::Hud::update`] marks it. Its pixels are not splatted, so the
    /// HUD does not smear across the scene, and the newest colour is laid
    /// over them in every phase.
    Found {
        current: &'a [bool],
        previous: &'a [bool],
    },
}

/// The phases the passes make from two real frames, and the UI if any.
pub fn generate(
    previous: &Frame,
    current: &Frame,
    ui: Option<Ui<'_>>,
    args: &Args<'_>,
) -> Vec<Phase> {
    let found = match ui {
        Some(Ui::Found { current, previous }) => Some([current, previous]),
        _ => None,
    };
    let mut model = Model::new(args, previous, current);
    model.found = found;
    let (mut best, mut index) = model.splat();
    model.footprint(&mut best, &mut index);
    let (mut phases, depths, kept) = model.resolve(&best, &index);
    for ((phase, depth), (kept, &t)) in phases.iter_mut().zip(&depths).zip(kept.iter().zip(args.t))
    {
        model.fill(phase, depth, kept, t);
        if let Some(ui) = ui {
            composite(
                phase,
                ui,
                (args.width, args.height),
                &current.colour,
                &previous.colour,
            );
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

/// The winners a resolved pixel took its colour from: the newest frame's
/// source pixel, then the previous one's; EMPTY for a side not taken. The
/// index planes as the resolve leaves them for the fill.
type Kept = [u32; 2];

/// A point a pair of neighbouring samples marks (`footprints`): its plane,
/// its pixel, the depth key there with FOOT_BIT, the nearer end's index, and
/// both ends with where each landed.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Mark {
    plane: usize,
    at: Point,
    key: u32,
    end: u32,
    ends: [(Point, Point); 2],
}

struct Model<'a> {
    args: &'a Args<'a>,
    previous: &'a Frame,
    current: &'a Frame,
    /// Per pixel of the previous frame, the newest frame's pixel it became
    /// (`invert`), or EMPTY.
    chain: Vec<u32>,
    /// The HUD found in the newest frame's colour, then in the previous
    /// one's: sources that are not splatted. None without one.
    found: Option<[&'a [bool]; 2]>,
}

impl<'a> Model<'a> {
    fn new(args: &'a Args<'a>, previous: &'a Frame, current: &'a Frame) -> Self {
        let mut model = Model {
            args,
            previous,
            current,
            chain: Vec::new(),
            found: None,
        };
        model.chain = model.invert();
        model
    }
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

    /// The pixel at `lin`'s index i.
    fn point(&self, i: u32) -> Point {
        let w = self.args.width;
        [(i % w) as i32, (i / w) as i32]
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
    /// within MISS_SHARE of its distance in the square of MISS_REACH around
    /// where v points.
    fn missing(&self, p: Point, z: f32, v: [f32; 2], from_current: bool) -> bool {
        let other = if from_current {
            self.previous
        } else {
            self.current
        };
        let c = land(p, v, 1.0);
        let mut nearest = HOLE;
        for j in -MISS_REACH..=MISS_REACH {
            for k in -MISS_REACH..=MISS_REACH {
                let n = offset(c, k, j);
                if !self.inside(n) {
                    // Off the screen: no evidence either way.
                    return false;
                }
                nearest = nearest.min(self.key(other.depth[self.lin(n)]));
            }
        }
        closer(z, nearest, MISS_SHARE)
    }

    /// invert_depth and invert_index (`kChain`): per
    /// pixel of the previous frame, the newest frame's pixel whose vector
    /// lands on it (nearest depth winning, ties to the lowest index, as in
    /// the splats), kept only where that pixel is the previous pixel's own
    /// surface; EMPTY elsewhere, and everywhere without `prev_step`.
    ///
    /// The winner's vector, reversed, is exactly where the previous pixel's
    /// sample is in the newest frame: what its curve passes through. Where
    /// the winner is another surface the sample was covered or uncovered
    /// between the two, and its place there is unknown.
    fn invert(&self) -> Vec<u32> {
        let mut best = vec![EMPTY; self.pixels()];
        let mut index = vec![EMPTY; self.pixels()];
        if self.args.prev_step <= 0.0 {
            return index;
        }
        let s = self.args.motion_scale;
        let landing = |p: Point| {
            let i = self.lin(p);
            let m = self.current.motion[i];
            let q = land(p, [m[0] * s[0], m[1] * s[1]], 1.0);
            (q, self.key(self.current.depth[i]).to_bits())
        };
        for p in self.points() {
            let (q, z) = landing(p);
            if self.inside(q) {
                let at = &mut best[self.lin(q)];
                *at = (*at).min(z);
            }
        }
        for p in self.points() {
            let (q, z) = landing(p);
            if self.inside(q) {
                let at = self.lin(q);
                if best[at] == z {
                    index[at] = index[at].min(self.lin(p) as u32);
                }
            }
        }
        for (at, winner) in index.iter_mut().enumerate() {
            let own = self.key(self.previous.depth[at]);
            if *winner != EMPTY && !same_surface(own, f32::from_bits(best[at])) {
                *winner = EMPTY;
            }
        }
        index
    }

    /// How far the previous frame's sample at pixel `at` has moved by phase
    /// t (`previousShift`). With its place in the newest frame known
    /// (`chain`), the quadratic through its places in the frame before (its
    /// vector), the previous frame and the newest, at the game's times
    /// (`prev_step`); its departure from the straight chord between the
    /// last two is held to CURVE_LIMIT of that chord. Without, first order:
    /// its vector reversed, by t.
    fn previous_shift(&self, at: usize, t: f32) -> [f32; 2] {
        let s = self.args.motion_scale;
        let m = self.previous.motion[at];
        let back = [m[0] * s[0], m[1] * s[1]];
        let winner = self.chain[at];
        if winner == EMPTY {
            return [-back[0] * t, -back[1] * t];
        }
        let c = self.current.motion[winner as usize];
        let ahead = [-c[0] * s[0], -c[1] * s[1]];
        // Lagrange's weights at t for the times -r, 0 and 1; the previous
        // frame's place, at 0, is the origin.
        let r = self.args.prev_step;
        let before = t * (t - 1.0) / (r * (r + 1.0));
        let after = t * (t + r) / (1.0 + r);
        let chord = [ahead[0] * t, ahead[1] * t];
        let dev = [
            before * back[0] + after * ahead[0] - chord[0],
            before * back[1] + after * ahead[1] - chord[1],
        ];
        let bent = dev[0] * dev[0] + dev[1] * dev[1];
        let cap = CURVE_LIMIT * CURVE_LIMIT * (ahead[0] * ahead[0] + ahead[1] * ahead[1]);
        let k = if bent > cap { (cap / bent).sqrt() } else { 1.0 };
        [chord[0] + dev[0] * k, chord[1] + dev[1] * k]
    }

    /// Both splats' view of the two samples at p (`sources`): each one's
    /// vector, depth key, and whether it keeps only the phases nearer its
    /// own frame. A previous-frame sample whose place in the newest frame
    /// is known (`chain`) found its partner there, so it does not miss.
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
            (
                zp,
                vp,
                self.chain[i] == EMPTY && self.missing(p, zp, vp, false),
            ),
        ]
    }

    /// Where each sample at p, as `sources` gives them, lands in phase t,
    /// or None where it is not shown (a missing vector's sample shows only
    /// nearer its own frame).
    fn landings(&self, p: Point, sources: Sources, t: f32) -> [Option<(Point, u32)>; 2] {
        let [(zc, vc, mc), (zp, _, mp)] = sources;
        let qc = land(p, vc, 1.0 - t);
        let qp = land(p, self.previous_shift(self.lin(p), t), 1.0);
        let i = self.lin(p);
        let hud = |side: usize| self.found.is_some_and(|found| found[side][i]);
        let shown_c = !(mc && t < HALFWAY) && !hud(0) && self.inside(qc);
        let shown_p = !(mp && t >= HALFWAY) && !hud(1) && self.inside(qp);
        [
            shown_c.then_some((qc, zc.to_bits())),
            shown_p.then_some((qp, zp.to_bits())),
        ]
    }

    /// Where each sample at p lands in phase t before rounding: the newest
    /// frame's along its vector by 1 - t, the previous frame's by
    /// `previous_shift`.
    fn exact_landings(&self, p: Point, sources: Sources, t: f32) -> [[f32; 2]; 2] {
        let [(_, vc, _), _] = sources;
        let vp = self.previous_shift(self.lin(p), t);
        let s = 1.0 - t;
        [
            [p[0] as f32 + vc[0] * s, p[1] as f32 + vc[1] * s],
            [p[0] as f32 + vp[0], p[1] as f32 + vp[1]],
        ]
    }

    /// How far the sample at p, with game vector v, lands in plane `plane`
    /// of phase t from where v alone takes it (`End.dev`): none in the
    /// newest frame's plane, the second order's part of `previous_shift` in
    /// the previous one.
    fn deviation(&self, p: Point, v: [f32; 2], plane: usize, t: f32) -> [f32; 2] {
        if plane == 0 {
            return [0.0, 0.0];
        }
        let x = self.previous_shift(self.lin(p), t);
        [v[0].mul_add(-t, x[0]), v[1].mul_add(-t, x[1])]
    }

    /// The marks of a surface stretched between frames: the pixels it left
    /// bare between two neighbouring samples (`pairAt` in interp.metal).
    /// For p and its right and its lower neighbour n, both shown in phase t
    /// in one plane, one surface (`same_surface`), their game vectors within
    /// FOOT_VECTOR, their second-order deviations within FOOT_DEVIATION and
    /// their landings 2 apart (FOOT_MAX, the most those leave), marks
    /// FOOT_STEPS - 1 points along the segment between the exact landings,
    /// each rounded as `land`.
    fn footprints(&self, p: Point, t: f32) -> Vec<Mark> {
        let mut marks = Vec::new();
        let sp = self.sources(p);
        let (lp, xp) = (self.landings(p, sp, t), self.exact_landings(p, sp, t));
        for n in [offset(p, 1, 0), offset(p, 0, 1)] {
            if !self.inside(n) {
                continue;
            }
            let sn = self.sources(n);
            let (ln, xn) = (self.landings(n, sn, t), self.exact_landings(n, sn, t));
            for plane in 0..2 {
                let (Some((qa, za)), Some((qb, zb))) = (lp[plane], ln[plane]) else {
                    continue;
                };
                let (za, zb) = (f32::from_bits(za), f32::from_bits(zb));
                let (va, vb) = (sp[plane].1, sn[plane].1);
                let dv = [va[0] - vb[0], va[1] - vb[1]];
                let (da, db) = (
                    self.deviation(p, va, plane, t),
                    self.deviation(n, vb, plane, t),
                );
                let dd = [da[0] - db[0], da[1] - db[1]];
                let span = (qb[0] - qa[0]).abs().max((qb[1] - qa[1]).abs());
                if span <= 1
                    || !same_surface(za, zb)
                    || dv[0].mul_add(dv[0], dv[1] * dv[1]) > FOOT_VECTOR * FOOT_VECTOR
                    || dd[0].mul_add(dd[0], dd[1] * dd[1]) > FOOT_DEVIATION * FOOT_DEVIATION
                {
                    continue;
                }
                let (a, b) = (xp[plane], xn[plane]);
                for k in 1..FOOT_STEPS {
                    let f = k as f32 / FOOT_STEPS as f32;
                    let along =
                        |i: usize| ((b[i] - a[i]).mul_add(f, a[i]) + HALF_PIXEL).floor() as i32;
                    let q = [along(0), along(1)];
                    if !self.inside(q) {
                        continue;
                    }
                    let z = (zb - za).mul_add(f, za);
                    let end = if f < HALFWAY { p } else { n };
                    marks.push(Mark {
                        plane,
                        at: q,
                        key: z.to_bits() | FOOT_BIT,
                        end: self.lin(end) as u32,
                        ends: [(p, qa), (n, qb)],
                    });
                }
            }
        }
        marks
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

    /// The footprint pass (`footprint` in interp.metal): a pixel no sample
    /// landed on in a plane takes the nearest of the marks there, the lowest
    /// nearer end's index among equals, of the pairs it finds through the
    /// real winners within FOOT_REACH of it. A pair counts through an end
    /// that is the real winner of the pixel it landed on, so a pair both of
    /// whose ends a nearer surface covers leaves its pixels to the fill. Each
    /// pixel reads only real landings and writes only itself.
    fn footprint(&self, best: &mut [Planes], index: &mut [Planes]) {
        let real = index.to_vec();
        for (i, &t) in self.args.t.iter().enumerate() {
            for plane in 0..2 {
                for q in self.points() {
                    let at = self.lin(q);
                    if best[i][plane][at] != EMPTY {
                        continue;
                    }
                    let mut nearest: Option<(u32, u32)> = None;
                    for j in -FOOT_REACH..=FOOT_REACH {
                        for k in -FOOT_REACH..=FOOT_REACH {
                            let w = offset(q, k, j);
                            if !self.inside(w) || real[i][plane][self.lin(w)] == EMPTY {
                                continue;
                            }
                            let s = self.point(real[i][plane][self.lin(w)]);
                            for from in [s, offset(s, -1, 0), offset(s, 0, -1)] {
                                if !self.inside(from) {
                                    continue;
                                }
                                for m in self.footprints(from, t) {
                                    if m.plane == plane && m.at == q && m.ends.contains(&(s, w)) {
                                        let found = (m.key, m.end);
                                        nearest = Some(nearest.map_or(found, |n| n.min(found)));
                                    }
                                }
                            }
                        }
                    }
                    if let Some((key, end)) = nearest {
                        (best[i][plane][at], index[i][plane][at]) = (key, end);
                    }
                }
            }
        }
    }

    /// `gather`: the colour of source pixel `winner` (of the newest frame,
    /// or the previous one) at the point its move by phase t (its vector by
    /// 1 - t, or `previous_shift`) carries exactly onto q. Reading at the
    /// exact point, not the winner's centre, keeps the landing's rounding to
    /// a pixel out of the colour.
    ///
    /// A resolved pixel's winner lands on it, so the read is in the winner's
    /// own neighbourhood: Catmull-Rom over its 4x4, which keeps texture as
    /// sharp as the frame's where bilinear would soften it, clamped to the
    /// range of the 2x2 around the point so that an edge does not ring.
    /// Taps across an edge count: a game's edges are anti-aliased in colour
    /// though its depth is one sample a pixel, so a real frame's edge pixels
    /// mix both surfaces too.
    ///
    /// With `own_surface` (a fill) the read is bilinear and leaves out
    /// texels whose depth is not the winner's surface, the rest weighted
    /// anew; None with none left. A fill reads a neighbour's winner at the
    /// hole's place, which in that frame may be the surface that covered
    /// the hole. Without, a read left with no texel off the HUD takes the
    /// winner's own.
    fn gather(
        &self,
        from_current: bool,
        winner: u32,
        q: Point,
        t: f32,
        own_surface: bool,
    ) -> Option<[f32; 4]> {
        let winner = winner as usize;
        let s = self.args.motion_scale;
        let (frame, shift) = if from_current {
            let m = self.current.motion[winner];
            let along = 1.0 - t;
            (self.current, [m[0] * s[0] * along, m[1] * s[1] * along])
        } else {
            (self.previous, self.previous_shift(winner, t))
        };
        let zw = self.key(frame.depth[winner]);
        let (w, h) = (self.args.width as i32, self.args.height as i32);
        let x = (q[0] as f32 - shift[0]).clamp(0.0, (w - 1) as f32);
        let y = (q[1] as f32 - shift[1]).clamp(0.0, (h - 1) as f32);
        // A HUD found in this frame's colour is no part of the scene: a read
        // whose 4x4 touches it would pull the HUD's colour out beside it, so
        // it is bilinear over the 2x2 with the HUD's texels left out.
        let hud = self.found.map(|found| found[usize::from(!from_current)]);
        let near_hud = hud.is_some_and(|hud| self.touches(hud, x, y));
        if !own_surface && !near_hud {
            return Some(self.catmull_rom(frame, x, y));
        }
        // The read is inside the frame, so the pixel at or before it is too;
        // the one after it stops at the last.
        let (x0, y0) = (x.floor() as i32, y.floor() as i32);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let taps = [
            ([x0, y0], (1.0 - fx) * (1.0 - fy)),
            ([x1, y0], fx * (1.0 - fy)),
            ([x0, y1], (1.0 - fx) * fy),
            ([x1, y1], fx * fy),
        ];
        let mut sum = [0.0f32; 4];
        let mut weight = 0.0f32;
        for (p, wt) in taps {
            let i = self.lin(p);
            let z = self.key(frame.depth[i]);
            let surface = !own_surface || (z - zw).abs() <= self.args.depth_tolerance * z.max(zw);
            if surface && !hud.is_some_and(|hud| hud[i]) {
                let c = unorm(frame.colour[i]);
                for (acc, c) in sum.iter_mut().zip(c) {
                    *acc += c * wt;
                }
                weight += wt;
            }
        }
        if weight > 0.0 {
            Some(sum.map(|c| c / weight))
        } else {
            (!own_surface).then(|| unorm(frame.colour[winner]))
        }
    }

    /// The fill's colour for q where neither winner's surface shows at its
    /// own read (`revealed`): the hole lies where that surface was covered,
    /// so each frame is read where the winner's own move carries q, the
    /// previous at q + t v and the newest at q - (1 - t) v, v its vector
    /// into the previous frame. Of the reads `revealed_read` keeps, one on
    /// the winner's surface first, then the farther, the newest among
    /// equals; with none, refused, with the winner's own texel.
    fn revealed(&self, kept: Kept, q: Point, t: f32) -> Taken {
        let [kc, kp] = kept;
        let (from_current, winner) = if kc == EMPTY {
            (false, kp as usize)
        } else {
            (true, kc as usize)
        };
        let frame = if from_current {
            self.current
        } else {
            self.previous
        };
        let (m, s) = (frame.motion[winner], self.args.motion_scale);
        let v = [m[0] * s[0], m[1] * s[1]];
        let zw = self.key(frame.depth[winner]);
        let at = |along: f32| {
            [
                v[0].mul_add(along, q[0] as f32),
                v[1].mul_add(along, q[1] as f32),
            ]
        };
        let previous = self.revealed_read(false, at(t), zw);
        let current = self.revealed_read(true, at(t - 1.0), zw);
        match (previous, current) {
            (Some((on_p, z_p, c_p)), Some((on_c, z_c, c_c))) => {
                let take_previous = if on_p == on_c { z_p > z_c } else { on_p };
                Taken::Colour(if take_previous { c_p } else { c_c })
            }
            (Some((.., c)), None) | (None, Some((.., c))) => Taken::Colour(c),
            (None, None) => Taken::Refused(unorm(frame.colour[winner])),
        }
    }

    /// One frame's read for `revealed` at r (`revealedRead`): None off the
    /// frame, on the HUD found, or on a surface nearer than the winner's
    /// (key zw, by SURFACE_SHARE), which is what covered it; else whether
    /// it is the winner's surface, its depth key and its colour.
    fn revealed_read(
        &self,
        from_current: bool,
        r: [f32; 2],
        zw: f32,
    ) -> Option<(bool, f32, [f32; 4])> {
        let (w, h) = ((self.args.width - 1) as f32, (self.args.height - 1) as f32);
        if r[0] < 0.0 || r[1] < 0.0 || r[0] > w || r[1] > h {
            return None;
        }
        let hud = self.found.map(|found| found[usize::from(!from_current)]);
        if hud.is_some_and(|hud| self.touches(hud, r[0], r[1])) {
            return None;
        }
        let frame = if from_current {
            self.current
        } else {
            self.previous
        };
        // The kernel's `uint2(r + 0.5f)`: the nearest texel, r being inside.
        let near = [(r[0] + 0.5) as i32, (r[1] + 0.5) as i32];
        let z = self.key(frame.depth[self.lin(near)]);
        if nearer(z, zw) {
            return None;
        }
        Some((same_surface(z, zw), z, self.catmull_rom(frame, r[0], r[1])))
    }

    /// Whether any texel of the 4x4 Catmull-Rom reads around (x, y) is HUD.
    fn touches(&self, hud: &[bool], x: f32, y: f32) -> bool {
        let (w, h) = (self.args.width as i32, self.args.height as i32);
        let (x0, y0) = (x.floor() as i32, y.floor() as i32);
        (-1..=2).any(|j| {
            (-1..=2).any(|i| hud[self.lin([(x0 + i).clamp(0, w - 1), (y0 + j).clamp(0, h - 1)])])
        })
    }

    /// Catmull-Rom over the 4x4 around (x, y), a point inside the frame,
    /// taps past an edge taking the edge's pixel; each channel clamped to
    /// the range of the 2x2 around the point. The kernels sum in the same
    /// order.
    fn catmull_rom(&self, frame: &Frame, x: f32, y: f32) -> [f32; 4] {
        let (w, h) = (self.args.width as i32, self.args.height as i32);
        let (x0, y0) = (x.floor() as i32, y.floor() as i32);
        let (wx, wy) = (
            catmull_rom_weights(x - x0 as f32),
            catmull_rom_weights(y - y0 as f32),
        );
        let mut sum = [0.0f32; 4];
        let (mut lo, mut hi) = ([f32::INFINITY; 4], [f32::NEG_INFINITY; 4]);
        for (j, wy) in wy.into_iter().enumerate() {
            let ty = (y0 + j as i32 - 1).clamp(0, h - 1);
            for (i, wx) in wx.into_iter().enumerate() {
                let tx = (x0 + i as i32 - 1).clamp(0, w - 1);
                let c = unorm(frame.colour[self.lin([tx, ty])]);
                let wt = wx * wy;
                for (acc, c) in sum.iter_mut().zip(c) {
                    *acc += c * wt;
                }
                if (1..=2).contains(&i) && (1..=2).contains(&j) {
                    for ((lo, hi), c) in lo.iter_mut().zip(hi.iter_mut()).zip(c) {
                        *lo = lo.min(c);
                        *hi = hi.max(c);
                    }
                }
            }
        }
        [0, 1, 2, 3].map(|k| sum[k].clamp(lo[k], hi[k]))
    }

    /// The colour of a pixel q that takes `kept`'s winners in phase t: both
    /// blended by t, or the one kept; None with neither. `own_surface` as
    /// in `gather`: for a fill, the gathers that found the winner's
    /// surface, else `revealed`, which may be refused.
    fn kept_colour(&self, kept: Kept, q: Point, t: f32, own_surface: bool) -> Option<Taken> {
        let [kc, kp] = kept;
        let current = (kc != EMPTY)
            .then(|| self.gather(true, kc, q, t, own_surface))
            .flatten();
        let previous = (kp != EMPTY)
            .then(|| self.gather(false, kp, q, t, own_surface))
            .flatten();
        match (previous, current) {
            (Some(p), Some(c)) => Some(Taken::Colour(lerp(p, c, t))),
            (Some(c), None) | (None, Some(c)) => Some(Taken::Colour(c)),
            (None, None) => (kc != EMPTY || kp != EMPTY).then(|| self.revealed(kept, q, t)),
        }
    }

    /// resolve: per phase, both candidates blended by t where their depths
    /// are one surface, else the nearer, alone or with ties to the newest,
    /// each read by `gather`. Returns each phase, its resolved depths (HOLE
    /// where none landed) and the winners each pixel kept.
    fn resolve(
        &self,
        best: &[Planes],
        index: &[Planes],
    ) -> (Vec<Phase>, Vec<Vec<f32>>, Vec<Vec<Kept>>) {
        let mut phases = Vec::new();
        let mut depths = Vec::new();
        let mut kepts = Vec::new();
        for (i, &t) in self.args.t.iter().enumerate() {
            let mut phase = Phase {
                texels: vec![[0, 0, 0, OPAQUE]; self.pixels()],
                source: vec![Source::Behind; self.pixels()],
                under_ui: vec![false; self.pixels()],
            };
            let mut depth = vec![HOLE; self.pixels()];
            let mut kept = vec![[EMPTY; 2]; self.pixels()];
            for (q, point) in self.points().enumerate() {
                let (bc, bp) = (best[i][0][q], best[i][1][q]);
                let (hc, hp) = (bc != EMPTY, bp != EMPTY);
                if !hc && !hp {
                    continue;
                }
                let (dc, dp) = (
                    f32::from_bits(bc & !FOOT_BIT),
                    f32::from_bits(bp & !FOOT_BIT),
                );
                let (fc, fp) = (hc && bc & FOOT_BIT != 0, hp && bp & FOOT_BIT != 0);
                let (ic, ip) = (index[i][0][q], index[i][1][q]);
                let same = hp && hc && (dp - dc).abs() <= self.args.depth_tolerance * dp.max(dc);
                // A footprint from the frame farther in time yields to the
                // other frame's real landing of another surface.
                let previous = if fp && !fc && t >= HALFWAY {
                    false
                } else if fc && !fp && t <= HALFWAY {
                    true
                } else {
                    dp < dc
                };
                let (taken, d, source) = if same {
                    ([ic, ip], dp.min(dc), Source::Blend)
                } else if hp && (!hc || previous) {
                    ([EMPTY, ip], dp, Source::Previous)
                } else {
                    ([ic, EMPTY], dc, Source::Current)
                };
                // Only a fill's revealed reads are refused.
                if let Some(Taken::Colour(c) | Taken::Refused(c)) =
                    self.kept_colour(taken, point, t, false)
                {
                    phase.texels[q] = store(c);
                }
                phase.source[q] = source;
                depth[q] = d;
                kept[q] = taken;
            }
            phases.push(phase);
            depths.push(depth);
            kepts.push(kept);
        }
        (phases, depths, kepts)
    }

    /// fill: a hole takes the winners of the farthest resolved pixel of the
    /// nearest ring (radius 1 to FILL_RADIUS) that has one, the first in row
    /// order among equals, and reads them by `gather` at its own place. With
    /// none, the farthest of the first resolved pixels along FILL_RAYS, out
    /// to FILL_REACH past the rings, the first ray among equals; with none of
    /// those either, the colour at its own place of whichever real frame is
    /// farther there, the newest among equals. A hole is never left black.
    fn fill(&self, phase: &mut Phase, depth: &[f32], kept: &[Kept], t: f32) {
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
            // Past the rings, the farthest of the rays' first hits, the first
            // ray's among equals; walked once, for the blend too.
            let mut hits = None;
            if best_depth < 0.0 {
                let walked = self.ray_hits(depth, q);
                for &(_, nd, n) in walked.iter().flatten() {
                    if nd > best_depth {
                        best_depth = nd;
                        best = n;
                    }
                }
                hits = Some(walked);
            }
            let colour = (best_depth >= 0.0)
                .then(|| self.kept_colour(kept[best], q, t, true))
                .flatten();
            let colour = match colour {
                Some(Taken::Colour(c)) => Some(c),
                Some(Taken::Refused(own)) => {
                    let hits = hits.unwrap_or_else(|| self.ray_hits(depth, q));
                    Some(self.ray_blend(&phase.texels, &hits).unwrap_or(own))
                }
                None => None,
            };
            (phase.texels[at], phase.source[at]) = if let Some(c) = colour {
                (store(c), Source::Fill)
            } else {
                let behind = if self.key(self.previous.depth[at]) > self.key(self.current.depth[at])
                {
                    self.previous
                } else {
                    self.current
                };
                let [r, g, b, _] = behind.colour[at];
                ([r, g, b, OPAQUE], Source::Behind)
            };
        }
    }

    /// The first resolved pixel along each of FILL_RAYS from hole q, out to
    /// FILL_RADIUS + FILL_REACH (`rayHits`): its step count, depth and
    /// index. The first FILL_RADIUS steps lie in the rings.
    fn ray_hits(&self, depth: &[f32], q: Point) -> RayHits {
        let mut hits = [None; FILL_RAYS.len()];
        for ([dx, dy], hit) in FILL_RAYS.into_iter().zip(&mut hits) {
            for s in 1..=FILL_RADIUS + FILL_REACH {
                let n = offset(q, dx * s, dy * s);
                if !self.inside(n) {
                    break;
                }
                let nd = depth[self.lin(n)];
                if nd <= FILLED {
                    *hit = Some((s, nd, self.lin(n)));
                    break;
                }
            }
        }
        hits
    }

    /// A hole whose revealed reads were all refused (`rayBlend`): the
    /// resolved colours (`texels`) of its rays' first hits that are the
    /// farthest one's surface, weighted by the inverse of their distance,
    /// so that no one pixel is drawn out along a ray. A hit under the HUD
    /// found in the newest frame is left out: the newest colour is laid
    /// there, not the scene. None with none.
    fn ray_blend(&self, texels: &[[u8; 4]], hits: &RayHits) -> Option<[f32; 4]> {
        let under_hud = |n: usize| self.found.is_some_and(|found| found[0][n]);
        let mut hits = *hits;
        for hit in &mut hits {
            if hit.is_some_and(|(_, _, n)| under_hud(n)) {
                *hit = None;
            }
        }
        let far = hits
            .iter()
            .flatten()
            .fold(NONE, |far, &(_, nd, _)| far.max(nd));
        let mut sum = [0.0f32; 4];
        let mut weight = 0.0f32;
        for (d, hit) in hits.into_iter().enumerate() {
            let Some((s, nd, n)) = hit else { continue };
            if !same_surface(nd, far) {
                continue;
            }
            let step = if d < FILL_STRAIGHT {
                1.0
            } else {
                std::f32::consts::SQRT_2
            };
            let w = 1.0 / (s as f32 * step);
            for (acc, c) in sum.iter_mut().zip(unorm(texels[n])) {
                *acc += c * w;
            }
            weight += w;
        }
        (weight > 0.0).then(|| sum.map(|c| c / weight))
    }
}

/// composite: the UI layer over every pixel it covers, by its alpha; a
/// composited UI as [`unmix`] lays it, told against `colour` and, in the
/// last frame, `previous_colour`.
fn composite(
    phase: &mut Phase,
    ui: Ui<'_>,
    (width, height): (u32, u32),
    colour: &[[u8; 4]],
    previous_colour: &[[u8; 4]],
) {
    let texels = match ui {
        Ui::Layer(texels) => texels,
        Ui::Composited {
            current,
            previous,
            levels,
        } => {
            let laid = unmix::lay_all(
                (width as usize, height as usize),
                current,
                previous,
                levels,
                |q| unmix::held(colour[q], levels),
                |q| unmix::held(previous_colour[q], levels),
            );
            let pixels = phase.texels.iter_mut().zip(&mut phase.under_ui);
            for ((texel, under), (laid, _)) in pixels.zip(laid) {
                if let Some(laid) = laid {
                    let c = unorm(*texel);
                    let [r, g, b] = laid.over([c[0], c[1], c[2]]);
                    *texel = store([r, g, b, 1.0]);
                    *under = true;
                }
            }
            return;
        }
        // On the GPU the fill lays these, with no composite pass.
        Ui::Found { current, .. } => {
            let pixels = phase.texels.iter_mut().zip(&mut phase.under_ui);
            for (((texel, under), &hud), &c) in pixels.zip(current).zip(colour) {
                if hud {
                    *texel = [c[0], c[1], c[2], OPAQUE];
                    *under = true;
                }
            }
            return;
        }
    };
    let pixels = phase.texels.iter_mut().zip(&mut phase.under_ui);
    for ((texel, under), u) in pixels.zip(texels) {
        let alpha = unorm(*u)[3];
        if alpha <= 0.0 {
            continue;
        }
        *texel = store(lerp(unorm(*texel), unorm(*u), alpha));
        *under = true;
    }
}

/// Whether depth key `z` is a surface nearer than key `zw`'s, beyond
/// SURFACE_SHARE (`revealedRead`'s test).
fn nearer(z: f32, zw: f32) -> bool {
    z < zw && !same_surface(z, zw)
}

/// Whether depth keys `a` and `b` lie within SURFACE_SHARE of each other's
/// distance (`sameSurface`).
fn same_surface(a: f32, b: f32) -> bool {
    let (na, nb) = (1.0 - a, 1.0 - b);
    (na - nb).abs() <= SURFACE_SHARE * na.max(nb)
}

/// Whether depth key `a` is nearer than key `b` by more than `share` of
/// `b`'s distance, measured on nearness as `same_surface` does (`closer`).
fn closer(a: f32, b: f32, share: f32) -> bool {
    1.0 - a > (1.0 - b) * (1.0 + share)
}

/// The pixel k across and j down from p.
fn offset(p: Point, k: i32, j: i32) -> Point {
    [p[0] + k, p[1] + j]
}

/// Where p goes along v scaled by s, to the nearest pixel, halves up (the
/// kernels' `land`): one rounding for every place, so a uniform motion moves
/// every pixel alike.
fn land(p: Point, v: [f32; 2], s: f32) -> Point {
    let at = |i: usize| ((p[i] as f32 + v[i] * s) + HALF_PIXEL).floor() as i32;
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

/// Catmull-Rom's weights for the four taps at -1, 0, 1 and 2 around a
/// point f of the way from tap 0 to tap 1.
fn catmull_rom_weights(f: f32) -> [f32; 4] {
    let (f2, f3) = (f * f, f * f * f);
    [
        (-f3 + 2.0 * f2 - f) / 2.0,
        (3.0 * f3 - 5.0 * f2 + 2.0) / 2.0,
        (-3.0 * f3 + 4.0 * f2 + f) / 2.0,
        (f3 - f2) / 2.0,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 9;
    const H: u32 = 5;
    const FAR: f32 = 0.9;
    const NEAR: f32 = 0.3;
    /// Depth of pixels that fly off the screen in the fill tests: nearer
    /// than NEAR and FAR and another surface than either, so that a hole's
    /// gather leaves them out, its revealed reads land on them and are
    /// refused, and it takes its winner's own texel; and a sample kept at
    /// NEAR or FAR in one frame does not count as missing from the other.
    const GONE: f32 = 0.1;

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
            prev_step: 0.0,
        }
    }

    fn at(x: i32, y: i32) -> usize {
        (y * W as i32 + x) as usize
    }

    #[test]
    fn closer_needs_more_than_the_share() {
        // Nearness 0.625 by MISS_SHARE is 0.6875 exactly in f32: a key at
        // nearness 0.6875 is at the share, not past it.
        assert!(!closer(0.3125, 0.375, MISS_SHARE));
        assert!(closer(0.312, 0.375, MISS_SHARE));
    }

    #[test]
    fn one_surface_is_a_share_of_the_nearer_distance() {
        // Nearness 1 - key is proportional to 1 / distance: at nearness 0.5
        // a 5 % share allows 0.025 of it.
        assert!(same_surface(0.5, 0.52));
        assert!(!same_surface(0.5, 0.53));
    }

    #[test]
    fn the_footprint_spans_no_stretch_only_the_newest_places_show() {
        // Previous pixels 1 and 2 of row 2 are one surface standing still in
        // their frame; the newest frame shows them a row down at 1 and 2 + d,
        // so in second order at t = 1 their landings lie d + 1 apart in row 3.
        // Their vectors agree; only their places in the newest frame part,
        // by d: their deviations differ by d, and nothing is spanned.
        let spans = |d: i32| {
            let mut previous = flat([0, 0, 0, OPAQUE], FAR);
            let mut current = flat([0, 0, 0, OPAQUE], FAR);
            for (x, to) in [(1, 1), (2, 2 + d)] {
                previous.depth[at(x, 2)] = NEAR;
                current.depth[at(to, 3)] = NEAR;
                current.motion[at(to, 3)] = [(x - to) as f32, -1.0];
            }
            let args = Args {
                prev_step: 1.0,
                ..args(&[1.0])
            };
            let model = Model::new(&args, &previous, &current);
            model
                .footprints([1, 2], 1.0)
                .iter()
                .filter(|m| m.plane == 1)
                .map(|m| m.at)
                .collect::<Vec<_>>()
        };
        for d in 1..=3 {
            assert_eq!(spans(d), [] as [Point; 0], "d = {d}");
        }
    }

    /// The footprint marks at the midpoint from the first of two newest
    /// pixels of one surface (the rest far), each with its game vector: plane,
    /// pixel, key and nearer end.
    fn foot_marks(pair: [Point; 2], vectors: [[f32; 2]; 2]) -> Vec<(usize, Point, u32, u32)> {
        let previous = flat([0, 0, 0, OPAQUE], FAR);
        let mut current = flat([0, 0, 0, OPAQUE], FAR);
        for (q, v) in pair.into_iter().zip(vectors) {
            current.depth[at(q[0], q[1])] = NEAR;
            current.motion[at(q[0], q[1])] = v;
        }
        let args = args(&[HALFWAY]);
        Model::new(&args, &previous, &current)
            .footprints(pair[0], HALFWAY)
            .iter()
            .map(|m| (m.plane, m.at, m.key, m.end))
            .collect()
    }

    #[test]
    fn the_footprint_marks_its_span_with_the_nearer_end() {
        // At the midpoint the pixels land at (0.375, 2.75) and (1.625,
        // 2.75): rounded 2 apart, so the pixel between takes every point.
        let marks = foot_marks([[1, 2], [2, 2]], [[-1.25, 1.5], [-0.75, 1.5]]);
        let key = NEAR.to_bits() | FOOT_BIT;
        let (p, n) = (at(1, 2) as u32, at(2, 2) as u32);
        let ends = [p, n, n];
        let expected: Vec<_> = ends.iter().map(|&end| (0, [1, 3], key, end)).collect();
        assert_eq!(marks, expected);
    }

    #[test]
    fn the_footprint_spans_only_neighbours_whose_vectors_agree() {
        // Each pair lands 2 apart; their vectors differ by 0.5 or 0.625 px.
        let spanned = |pair, a: f32, b: f32, axis: usize| {
            let mut vectors = [[0.0; 2]; 2];
            (vectors[0][axis], vectors[1][axis]) = (a, b);
            !foot_marks(pair, vectors).is_empty()
        };
        assert!(spanned([[1, 2], [2, 2]], -1.25, -0.75, 0));
        assert!(!spanned([[1, 2], [2, 2]], -1.25, -0.625, 0));
        assert!(spanned([[1, 1], [1, 2]], -1.25, -0.75, 1));
        assert!(!spanned([[1, 1], [1, 2]], -1.25, -0.625, 1));
    }

    /// The pixels the footprint marks in the previous frame's plane at
    /// t = 3/4 between previous pixels (3, 2) and (4, 2), one surface before
    /// a far one, each with its game vector reversed (`vp`) and, where
    /// given, the newest frame's pixel its sample became (`chain`, with that
    /// pixel's vector), at the game's times -1, 0 and 1.
    fn curved_marks(vp: [f32; 2], chain: [Option<(Point, f32)>; 2]) -> Vec<Point> {
        let mut previous = flat([0, 0, 0, OPAQUE], FAR);
        let mut current = flat([0, 0, 0, OPAQUE], FAR);
        for (x, (v, c)) in [3, 4].into_iter().zip(vp.into_iter().zip(chain)) {
            previous.depth[at(x, 2)] = NEAR;
            previous.motion[at(x, 2)] = [-v, 0.0];
            if let Some((q, c)) = c {
                current.depth[at(q[0], q[1])] = NEAR;
                current.motion[at(q[0], q[1])] = [c, 0.0];
            }
        }
        let args = Args {
            prev_step: 1.0,
            ..args(&[0.75])
        };
        let model = Model::new(&args, &previous, &current);
        assert_eq!(
            chain.map(|c| c.is_some()),
            [3, 4].map(|x| model.chain[at(x, 2)] != EMPTY)
        );
        model
            .footprints([3, 2], 0.75)
            .iter()
            .filter(|m| m.plane == 1)
            .map(|m| m.at)
            .collect()
    }

    #[test]
    fn the_footprint_spans_a_curve_both_ends_follow() {
        // Both samples moved half a pixel apart in the frame before, and
        // their places in the newest frame, 2 and 2.5 px ahead, carry that
        // on: their quadratics bend alike, each 1.3125 px from its vector's
        // line at t = 3/4, and land them at 4.3125 and 5.6875, which round
        // 2 apart.
        let marks = curved_marks([0.0, 0.5], [Some(([5, 2], -2.0)), Some(([6, 2], -2.5))]);
        assert_eq!(marks, [[5, 2]; 3]);
    }

    #[test]
    fn the_footprint_spans_no_ends_whose_paths_disagree() {
        // Two samples standing still in their frames: the left one's place
        // in the newest frame lies 2 px to the left, so it lands at 1.6875;
        // the right one's is unknown, and it stays at 4. One surface whose
        // vectors agree, its landings 2 apart, but the gap between is where
        // the left one's path and the right one's part, not a stretch.
        assert_eq!(
            curved_marks([0.0, 0.0], [Some(([1, 2], 2.0)), None]),
            [] as [Point; 0]
        );
        // Two places in the newest frame a pixel apart past what the
        // vectors' half pixel carries on part the same way.
        assert_eq!(
            curved_marks([0.0, 0.5], [Some(([5, 2], -2.0)), Some(([7, 2], -3.0))]),
            [] as [Point; 0]
        );
    }

    #[test]
    fn the_footprint_marks_a_previous_span_where_its_ends_land() {
        // Previous pixels 1 and 2 of row 1, one surface, moving 1.75 and 2
        // px right and 2 down: at t = 1/4, first order, they land at
        // (1.4375, 1.5) and (2.5, 1.5), which round 2 apart, and every mark
        // lies at (2, 2).
        let mut previous = flat([0, 0, 0, OPAQUE], FAR);
        let current = flat([0, 0, 0, OPAQUE], FAR);
        for (x, v) in [(1, 1.75), (2, 2.0)] {
            previous.depth[at(x, 1)] = NEAR;
            previous.motion[at(x, 1)] = [-v, -2.0];
        }
        let args = args(&[0.25]);
        let marks: Vec<_> = Model::new(&args, &previous, &current)
            .footprints([1, 1], 0.25)
            .iter()
            .filter(|m| m.plane == 1)
            .map(|m| m.at)
            .collect();
        assert_eq!(marks, [[2, 2]; 3]);
    }

    /// The pixels the footprint marks in the previous frame's plane at
    /// t = 1/4, the frame before 1/2 an interval back, between previous
    /// pixels (1, 2) and (2, 2), one surface, each with its vertical
    /// vector in its frame (`back`) and its place in the newest frame: the
    /// newest pixel it became and that pixel's vector reversed (`ahead`).
    /// There each lands ahead / 8 from its vector's line, exactly, whatever
    /// its own vector.
    fn chained_marks(chain: [(Point, [f32; 2], f32); 2]) -> Vec<Point> {
        let mut previous = flat([0, 0, 0, OPAQUE], FAR);
        let mut current = flat([0, 0, 0, OPAQUE], FAR);
        for (x, (c, ahead, back)) in [1, 2].into_iter().zip(chain) {
            previous.depth[at(x, 2)] = NEAR;
            previous.motion[at(x, 2)] = [0.0, back];
            current.depth[at(c[0], c[1])] = NEAR;
            current.motion[at(c[0], c[1])] = [-ahead[0], -ahead[1]];
        }
        let args = Args {
            prev_step: 0.5,
            ..args(&[0.25])
        };
        let model = Model::new(&args, &previous, &current);
        assert_eq!(
            [1, 2].map(|x| model.chain[at(x, 2)]),
            chain.map(|(c, _, _)| at(c[0], c[1]) as u32)
        );
        model
            .footprints([1, 2], 0.25)
            .iter()
            .filter(|m| m.plane == 1)
            .map(|m| m.at)
            .collect()
    }

    #[test]
    fn the_deviation_gate_holds_at_a_quarter_pixel_on_both_axes() {
        // The left sample is 3.5 px right and 2 down in the newest frame, so
        // it lands at (1.4375, 2.25); the right one's place decides.
        let left = ([4, 4], [3.5, 2.0], 0.0);
        // 4.5 right, 1 down: deviations 1/8 apart on each axis; it lands at
        // (2.5625, 2.125), 2 from the left one, and the pixel between takes
        // every mark.
        assert_eq!(
            chained_marks([left, ([6, 3], [4.5, 1.0], 0.0)]),
            [[2, 2]; 3]
        );
        // The same with the right one's vector half a pixel up: its curve,
        // and so its deviation, are as before; it lands at (2.5625, 2).
        assert_eq!(
            chained_marks([left, ([6, 3], [4.5, 1.0], 0.5)]),
            [[2, 2]; 3]
        );
        // 5.5 right, 2 down: a quarter pixel apart, the gate's limit.
        assert_eq!(
            chained_marks([left, ([7, 4], [5.5, 2.0], 0.0)]),
            [[2, 2]; 3]
        );
        // 5.75 right: past it, though it still lands 2 away.
        assert_eq!(
            chained_marks([left, ([8, 4], [5.75, 2.0], 0.0)]),
            [] as [Point; 0]
        );
    }

    /// A vector that carries a sample off the 9x5 frame in every phase.
    const AWAY: [f32; 2] = [100.0, 0.0];

    /// The planes of the first phase after the footprint pass, the pixels in
    /// `covered` (plane, pixel) first given another source's real landing, as
    /// a nearer surface's would.
    fn footprinted(
        previous: &Frame,
        current: &Frame,
        args: &Args<'_>,
        covered: &[(usize, Point)],
    ) -> (Planes, Planes) {
        let model = Model::new(args, previous, current);
        let (mut best, mut index) = model.splat();
        for &(plane, w) in covered {
            index[0][plane][model.lin(w)] = at(W as i32 - 1, H as i32 - 1) as u32;
        }
        model.footprint(&mut best, &mut index);
        (best.swap_remove(0), index.swap_remove(0))
    }

    #[test]
    fn a_bare_pixel_takes_the_footprint_of_a_pair_either_end_won() {
        // The pair of `the_footprint_marks_its_span_with_the_nearer_end`,
        // landing at (0, 3) and (2, 3); every other newest pixel moves away,
        // so (1, 3) is bare in the newest frame's plane.
        let previous = flat([0, 0, 0, OPAQUE], FAR);
        let mut current = flat([0, 0, 0, OPAQUE], FAR);
        current.motion.fill(AWAY);
        for (x, v) in [(1, -1.25), (2, -0.75)] {
            current.depth[at(x, 2)] = NEAR;
            current.motion[at(x, 2)] = [v, 1.5];
        }
        let args = args(&[HALFWAY]);
        let bare = at(1, 3);
        let footprint = |covered: &[Point]| {
            let covered: Vec<_> = covered.iter().map(|&w| (0, w)).collect();
            let (best, index) = footprinted(&previous, &current, &args, &covered);
            (best[0][bare], index[0][bare])
        };
        let found = (NEAR.to_bits() | FOOT_BIT, at(1, 2) as u32);
        assert_eq!(footprint(&[]), found);
        assert_eq!(footprint(&[[0, 3]]), found);
        assert_eq!(footprint(&[[2, 3]]), found);
        assert_eq!(footprint(&[[0, 3], [2, 3]]), (EMPTY, EMPTY));
        // No other pixel of the plane takes a mark: the winners' other
        // neighbours are bare too, and none lies between this pair's ends.
        let (best, _) = footprinted(&previous, &current, &args, &[]);
        for y in 0..H as i32 {
            for x in 0..W as i32 {
                if ![[0, 3], [1, 3], [2, 3]].contains(&[x, y]) {
                    assert_eq!(best[0][at(x, y)], EMPTY, "({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn a_bare_pixel_finds_a_pair_through_its_lower_end() {
        // The pair above turned on its side: the newest pixels (2, 1) and
        // (2, 2) land at (3, 0) and (3, 2), and (3, 1) between is bare. With
        // the upper landing covered, only the lower end's winner leads to it.
        let previous = flat([0, 0, 0, OPAQUE], FAR);
        let mut current = flat([0, 0, 0, OPAQUE], FAR);
        current.motion.fill(AWAY);
        for (y, v) in [(1, -1.25), (2, -0.75)] {
            current.depth[at(2, y)] = NEAR;
            current.motion[at(2, y)] = [1.5, v];
        }
        let (best, index) = footprinted(&previous, &current, &args(&[HALFWAY]), &[(0, [3, 0])]);
        let bare = at(3, 1);
        assert_eq!(
            (best[0][bare], index[0][bare]),
            (NEAR.to_bits() | FOOT_BIT, at(2, 1) as u32)
        );
    }

    #[test]
    fn a_footprint_s_key_runs_between_its_ends_exact_landings() {
        // The pair `a_bare_pixel_takes_the_footprint_of_a_pair_either_end_won`
        // spans, one end a little farther, still one surface: marks fall at a quarter, a half and three quarters of the
        // way, all on (1, 3). The nearest is the one nearest the nearer end,
        // with the key that far between the ends' and the end it is nearer to.
        let far_end = NEAR + 0.01;
        let previous = flat([0, 0, 0, OPAQUE], FAR);
        let bare = at(1, 3);
        let footprint = |depths: [f32; 2]| {
            let mut current = flat([0, 0, 0, OPAQUE], FAR);
            current.motion.fill(AWAY);
            for ((x, v), depth) in [(1, -1.25), (2, -0.75)].into_iter().zip(depths) {
                current.depth[at(x, 2)] = depth;
                current.motion[at(x, 2)] = [v, 1.5];
            }
            let (best, index) = footprinted(&previous, &current, &args(&[HALFWAY]), &[]);
            (best[0][bare], index[0][bare])
        };
        let key = |a: f32, b: f32, f: f32| (b - a).mul_add(f, a).to_bits() | FOOT_BIT;
        assert_eq!(
            footprint([NEAR, far_end]),
            (key(NEAR, far_end, 0.25), at(1, 2) as u32)
        );
        assert_eq!(
            footprint([far_end, NEAR]),
            (key(far_end, NEAR, 0.75), at(2, 2) as u32)
        );
    }

    #[test]
    fn the_footprint_s_limits_are_the_kernel_s() {
        // FOOT_MAX holds only through the gates' limits (its assertion), so
        // the kernel's must be the model's.
        let source = include_str!("../../shaders/interp.metal");
        assert!(source.contains(&format!("constant int kFootMax = {FOOT_MAX};")));
        assert!(source.contains(&format!("constant float kFootVector = {FOOT_VECTOR}f;")));
        assert!(source.contains(&format!(
            "constant float kFootDeviation = {FOOT_DEVIATION}f;"
        )));
        assert_eq!((FOOT_STEPS, FOOT_REACH), (2 * FOOT_MAX, FOOT_MAX / 2));
        assert!(source.contains("constant int kFootSteps = 2 * kFootMax;"));
        assert!(source.contains("constant int kFootReach = kFootMax / 2;"));
    }

    #[test]
    fn a_footprint_yields_only_from_the_frame_farther_in_time() {
        // One pixel holds a nearer footprint from one frame and a farther
        // real landing from the other. The footprint yields from the
        // midpoint on when it is the previous frame's, up to the midpoint
        // when it is the newest frame's.
        let (previous, current) = (flat([0, 0, 0, OPAQUE], FAR), flat([0, 0, 0, OPAQUE], FAR));
        let ts = [0.25, 0.5, 0.75];
        let args = args(&ts);
        let model = Model::new(&args, &previous, &current);
        let n = model.pixels();
        let sources = |foot_plane: usize| {
            let (near, far) = (0.2_f32.to_bits() | FOOT_BIT, 0.8_f32.to_bits());
            let mut best: Planes = [vec![EMPTY; n], vec![EMPTY; n]];
            best[foot_plane][0] = near;
            best[1 - foot_plane][0] = far;
            let mut index: Planes = [vec![EMPTY; n], vec![EMPTY; n]];
            (index[0][0], index[1][0]) = (0, 0);
            let (phases, ..) = model.resolve(&vec![best; ts.len()], &vec![index; ts.len()]);
            phases.iter().map(|p| p.source[0]).collect::<Vec<_>>()
        };
        use Source::{Current, Previous};
        assert_eq!(sources(1), [Previous, Current, Current]);
        assert_eq!(sources(0), [Previous, Previous, Current]);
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
    fn a_uniform_half_pixel_pan_lands_on_every_pixel_once() {
        // Both frames' vectors are 1 px across: at the midpoint the newest
        // frame's samples land half a pixel to the right, the previous
        // frame's half a pixel to the left. Halves rounded one way land them
        // one column over and in place, so every pixel blends but the first,
        // which only the previous frame reaches. Halves rounded to even
        // would land both on even columns only and leave the odd ones holes.
        let mut previous = flat([10, 20, 30, 255], FAR);
        let mut newest = flat([30, 40, 50, 255], FAR);
        previous.motion.fill([1.0, 0.0]);
        newest.motion.fill([1.0, 0.0]);
        let phase = &generate(&previous, &newest, None, &args(&[0.5]))[0];
        for (i, source) in phase.source.iter().enumerate() {
            let want = if i % W as usize == 0 {
                Source::Previous
            } else {
                Source::Blend
            };
            assert_eq!(*source, want, "pixel {i}");
        }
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
    /// pixels `keep` names, kept still at FAR in `frame`, land anywhere.
    fn emptied(keep: &[(i32, i32, u8)], in_current: bool) -> (Frame, Frame) {
        let mut previous = flat([0, 0, 0, 255], GONE);
        let mut current = flat([0, 0, 0, 255], GONE);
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
            frame.depth[at(x, y)] = FAR;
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
    fn a_hole_past_the_rings_fills_along_its_rays_and_is_never_black() {
        // Only (0, 2) is resolved. The row's holes reach it through a ring
        // up to FILL_RADIUS and past that along the ray back along the row;
        // (8, 0) lies on no ray through it, out of every ring, and takes the
        // newest frame's colour at its own place.
        let (previous, mut current) = emptied(&[(0, 2, 70)], true);
        current.colour[at(8, 0)] = [5, 6, 7, 99];
        let p = &generate(&previous, &current, None, &args(&[0.5]))[0];
        for x in 1..W as i32 {
            assert_eq!(
                (p.texels[at(x, 2)], p.source[at(x, 2)]),
                ([70, 70, 70, 255], Source::Fill),
                "({x}, 2)"
            );
        }
        assert_eq!(
            (p.texels[at(8, 0)], p.source[at(8, 0)]),
            ([5, 6, 7, 255], Source::Behind)
        );
    }

    /// Phase 0.5 of a `width` x `height` picture whose samples all fly
    /// off the screen but those `kept` names (column, row, colour, depth),
    /// which stand still in the newest frame; the newest frame is `newest`
    /// elsewhere. Every other pixel is a hole.
    fn holes(width: u32, height: u32, kept: &[(i32, i32, u8, f32)], newest: u8) -> Phase {
        let n = width as usize * height as usize;
        let frame = |c: u8| Frame {
            colour: vec![[c, c, c, 255]; n],
            depth: vec![GONE; n],
            motion: vec![[-2.0 * width as f32, 0.0]; n],
        };
        let (previous, mut current) = (frame(0), frame(newest));
        for &(x, y, c, depth) in kept {
            let i = (y * width as i32 + x) as usize;
            (current.colour[i], current.depth[i], current.motion[i]) =
                ([c, c, c, 255], depth, [0.0, 0.0]);
        }
        let args = Args {
            width,
            height,
            ..args(&[0.5])
        };
        generate(&previous, &current, None, &args).swap_remove(0)
    }

    #[test]
    fn a_hole_looks_along_both_axes_and_both_diagonals() {
        // A 21x21 picture, its middle (10, 10) a hole; one resolved pixel 6
        // away along one ray at a time, past every ring, is what it takes.
        const SIDE: u32 = 21;
        let middle = (10 * SIDE + 10) as usize;
        for (dx, dy) in [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (-1, 1),
            (1, -1),
            (-1, -1),
        ] {
            let p = holes(SIDE, SIDE, &[(10 + 6 * dx, 10 + 6 * dy, 70, FAR)], 5);
            assert_eq!(
                (p.texels[middle], p.source[middle]),
                ([70, 70, 70, 255], Source::Fill),
                "ray ({dx}, {dy})"
            );
        }
    }

    /// The one pixel of a 1x1 picture whose sample flies off the screen in
    /// both frames, with the previous frame's depth `previous` (colour 10)
    /// and the newest's `newest` (colour 90), the depth reversed if
    /// `inverted`.
    fn alone(previous: f32, newest: f32, inverted: bool) -> ([u8; 4], Source) {
        let frame = |c: u8, depth: f32| Frame {
            colour: vec![[c, c, c, 255]],
            depth: vec![depth],
            motion: vec![[-2.0, 0.0]],
        };
        let args = Args {
            width: 1,
            height: 1,
            depth_inverted: inverted,
            ..args(&[0.5])
        };
        let p = generate(&frame(10, previous), &frame(90, newest), None, &args).swap_remove(0);
        (p.texels[0], p.source[0])
    }

    #[test]
    fn a_hole_out_of_reach_takes_the_previous_frame_where_it_is_farther() {
        // Leading side: the newest frame shows the object that arrived.
        assert_eq!(alone(FAR, NEAR, false), ([10, 10, 10, 255], Source::Behind));
    }

    #[test]
    fn a_hole_out_of_reach_takes_the_newest_frame_where_it_is_farther() {
        // Trailing side: the previous frame shows the object that left.
        assert_eq!(alone(NEAR, FAR, false), ([90, 90, 90, 255], Source::Behind));
        // Among equals, the newest.
        assert_eq!(alone(FAR, FAR, false), ([90, 90, 90, 255], Source::Behind));
    }

    #[test]
    fn a_hole_s_farther_frame_is_judged_by_depth_key() {
        // Reverse-Z: the larger depth is the nearer.
        assert_eq!(alone(NEAR, FAR, true).0, [10, 10, 10, 255]);
        assert_eq!(alone(FAR, NEAR, true).0, [90, 90, 90, 255]);
    }

    /// One `revealed` case at phase 0.5 in a `size` picture, its winner
    /// pixel (0, 0) (colour 77, depth FAR, vector `v` into the previous
    /// frame, scaled by `scale`) of the newest frame, or of the previous
    /// one with `from_previous`. The previous frame is colour 20 and the
    /// newest 200, both FAR but at the `depths` each lists. Returns the red
    /// of the hole's colour and whether it was refused; `hud` is the HUD
    /// found in the newest frame.
    struct Reveal<'a> {
        size: [u32; 2],
        hole: Point,
        v: [f32; 2],
        scale: [f32; 2],
        previous: &'a [(Point, f32)],
        current: &'a [(Point, f32)],
        from_previous: bool,
        hud: Option<Point>,
    }

    impl Reveal<'_> {
        fn red(&self) -> (u8, bool) {
            let [w, h] = self.size;
            let n = (w * h) as usize;
            let lin = |p: Point| (p[1] * w as i32 + p[0]) as usize;
            let frame = |c: u8, depths: &[(Point, f32)]| {
                let mut f = Frame {
                    colour: vec![[c, c, c, 255]; n],
                    depth: vec![FAR; n],
                    motion: vec![[0.0, 0.0]; n],
                };
                for &(p, d) in depths {
                    f.depth[lin(p)] = d;
                }
                f
            };
            let mut previous = frame(20, self.previous);
            let mut current = frame(200, self.current);
            let winner = if self.from_previous {
                &mut previous
            } else {
                &mut current
            };
            winner.colour[0] = [77, 77, 77, 255];
            winner.depth[0] = FAR;
            winner.motion[0] = self.v;
            let args = Args {
                width: w,
                height: h,
                motion_scale: self.scale,
                ..args(&[0.5])
            };
            let kept = if self.from_previous {
                [EMPTY, 0]
            } else {
                [0, EMPTY]
            };
            let mut hud = vec![false; n];
            let none = vec![false; n];
            if let Some(p) = self.hud {
                hud[lin(p)] = true;
            }
            let mut model = Model::new(&args, &previous, &current);
            if self.hud.is_some() {
                model.found = Some([&hud, &none]);
            }
            match model.revealed(kept, self.hole, 0.5) {
                Taken::Colour(c) => (store(c)[0], false),
                Taken::Refused(c) => (store(c)[0], true),
            }
        }
    }

    /// `Reveal` for hole 6 of a 9x1 row and a sideways vector `v`: the
    /// previous frame is read at 6 + v / 2, its depth there `a`; the newest
    /// at 6 - v / 2, its depth there `c`.
    fn revealed_red(v: f32, a: f32, c: f32, from_previous: bool) -> (u8, bool) {
        const HOLE: i32 = 6;
        // The texel a read at r lands on, where it is on the row.
        let at = |r: f32, depth: f32| (0.0..=8.0).contains(&r).then_some(([r as i32, 0], depth));
        let (ra, rc) = (HOLE as f32 + v / 2.0, HOLE as f32 - v / 2.0);
        let previous: Vec<_> = at(ra, a).into_iter().collect();
        let current: Vec<_> = at(rc, c).into_iter().collect();
        Reveal {
            size: [9, 1],
            hole: [HOLE, 0],
            v: [v, 0.0],
            scale: [1.0, 1.0],
            previous: &previous,
            current: &current,
            from_previous,
            hud: None,
        }
        .red()
    }

    /// Farther than FAR and another surface: what a winner's cover hid.
    const BEYOND: f32 = 0.95;
    /// Farther than BEYOND and another surface.
    const BEYOND_MORE: f32 = 0.97;

    #[test]
    fn a_revealed_read_on_the_frame_s_first_or_last_texel_is_kept() {
        // v 12: the newest frame's read at 0, the winner's own texel (77),
        // kept; v -4: at 8. Both on the winner's surface, the previous
        // frame's farther.
        assert_eq!(revealed_red(12.0, BEYOND, FAR, false), (77, false));
        assert_eq!(revealed_red(-4.0, BEYOND, FAR, false), (200, false));
        // v 14: the newest frame's read at -1, the previous's at 13.
        assert_eq!(revealed_red(14.0, BEYOND, FAR, false), (77, true));
    }

    #[test]
    fn a_revealed_read_off_the_top_or_bottom_is_refused() {
        // A 1x9 column, hole 6, vertical vectors: the newest frame's read
        // at 0 is kept, at -1 refused; at 8 kept, at 9 refused.
        let case = |v: f32, c: f32| {
            let rc = 6.0 - v / 2.0;
            let current = [([0, rc as i32], c)];
            Reveal {
                size: [1, 9],
                hole: [0, 6],
                v: [0.0, v],
                scale: [1.0, 1.0],
                previous: &[],
                current: if (0.0..=8.0).contains(&rc) {
                    &current
                } else {
                    &[]
                },
                from_previous: false,
                hud: None,
            }
            .red()
        };
        // The newest frame's reads are FAR, the winner's surface, and at 0
        // the winner's own texel (77). The previous frame's are off the
        // column but for v -6, at 3, FAR: kept when the newest's is off.
        assert_eq!(case(12.0, FAR), (77, false));
        assert_eq!(case(14.0, FAR), (77, true));
        assert_eq!(case(-4.0, FAR), (200, false));
        assert_eq!(case(-6.0, FAR), (20, false));
    }

    #[test]
    fn revealed_reads_follow_the_vector_as_motion_scale_scales_it() {
        // A vector of 1 scaled by 2 reads where a vector of 2 does: the
        // previous frame 1 past the hole, the newest 1 before it; along
        // either axis.
        for (size, hole, v, scale, before, past) in [
            ([9, 1], [6, 0], [1.0, 0.0], [2.0, 1.0], [5, 0], [7, 0]),
            ([1, 9], [0, 6], [0.0, 1.0], [1.0, 2.0], [0, 5], [0, 7]),
        ] {
            let case = |a: f32, c: f32| {
                Reveal {
                    size,
                    hole,
                    v,
                    scale,
                    previous: &[(past, a)],
                    current: &[(before, c)],
                    from_previous: false,
                    hud: None,
                }
                .red()
            };
            assert_eq!(case(FAR, BEYOND), (20, false), "{size:?}");
            assert_eq!(case(BEYOND, FAR), (200, false), "{size:?}");
        }
    }

    #[test]
    fn a_revealed_read_s_depth_is_its_nearest_texel_s() {
        // v 6.8: the newest frame read at 2.6, whose nearest texel is 3
        // (BEYOND, farther); 2 is NEAR and would refuse it. The previous
        // frame's read is off the row.
        let case = Reveal {
            size: [9, 1],
            hole: [6, 0],
            v: [6.8, 0.0],
            scale: [1.0, 1.0],
            previous: &[],
            current: &[([2, 0], NEAR), ([3, 0], BEYOND)],
            from_previous: false,
            hud: None,
        };
        assert!(!case.red().1);
        // Nearest 2 at 2.4 (v 7.2): refused.
        assert!(
            Reveal {
                v: [7.2, 0.0],
                ..case
            }
            .red()
            .1
        );
    }

    #[test]
    fn a_revealed_read_on_the_hud_found_in_its_frame_is_refused() {
        // v 2: the newest frame's read at 5 is the winner's surface and
        // would go first; the HUD found there in the newest frame refuses
        // it for the previous frame's, at 7.
        let case = Reveal {
            size: [9, 1],
            hole: [6, 0],
            v: [2.0, 0.0],
            scale: [1.0, 1.0],
            previous: &[([7, 0], BEYOND)],
            current: &[],
            from_previous: false,
            hud: Some([5, 0]),
        };
        assert_eq!(case.red(), (20, false));
        // A HUD in the newest frame away from both reads changes nothing.
        assert_eq!(
            Reveal {
                hud: Some([0, 0]),
                ..case
            }
            .red(),
            (200, false)
        );
    }

    #[test]
    fn a_hole_whose_winner_is_the_previous_frame_s_alone_still_reveals() {
        // (3, 2) kept in the previous frame only; the hole (4, 2) beside it
        // finds its reads refused and blends its one ray hit.
        let (previous, current) = emptied(&[(3, 2, 70)], false);
        let p = &generate(&previous, &current, None, &args(&[0.5]))[0];
        assert_eq!(p.texels[at(4, 2)], [70, 70, 70, 255]);
    }

    #[test]
    fn a_refused_hole_blends_no_hit_past_its_reach() {
        // (4, 1) of a 75x3 row: (0, 1) 4 away; (73, 1) 69 away, one past
        // FILL_RADIUS + FILL_REACH, is not blended.
        const WIDE: u32 = 75;
        let p = holes(WIDE, 3, &[(0, 1, 10, FAR), (73, 1, 90, FAR)], 5);
        assert_eq!(p.texels[WIDE as usize + 4], [10, 10, 10, 255]);
    }

    #[test]
    fn a_revealed_read_off_the_frame_is_refused() {
        // v 6: the previous frame's read, at 9, is off the row; clamped it
        // would be FAR, the winner's surface. The newest's, at 3, is kept.
        assert_eq!(revealed_red(6.0, FAR, BEYOND, false), (200, false));
        // v -6: the newest frame's, at 9, is off; the previous's is kept.
        assert_eq!(revealed_red(-6.0, BEYOND, FAR, false), (20, false));
    }

    #[test]
    fn a_revealed_read_on_the_winner_s_surface_goes_first() {
        assert_eq!(revealed_red(2.0, FAR, BEYOND, false), (20, false));
        assert_eq!(revealed_red(2.0, BEYOND, FAR, false), (200, false));
    }

    #[test]
    fn revealed_reads_off_the_winner_s_surface_take_the_farther() {
        assert_eq!(revealed_red(2.0, BEYOND, BEYOND_MORE, false), (200, false));
        assert_eq!(revealed_red(2.0, BEYOND_MORE, BEYOND, false), (20, false));
        // Among equals, the newest.
        assert_eq!(revealed_red(2.0, BEYOND, BEYOND, false), (200, false));
    }

    #[test]
    fn a_revealed_read_on_a_nearer_surface_is_refused() {
        // The previous frame's read lands on what covered the winner, NEAR:
        // refused for the newest's, though that one is off the winner's
        // surface.
        assert_eq!(revealed_red(2.0, NEAR, BEYOND, false), (200, false));
        assert_eq!(revealed_red(2.0, BEYOND, NEAR, false), (20, false));
        // The newest's off the row: the winner's own texel, not the cover.
        assert_eq!(revealed_red(-6.0, NEAR, FAR, false), (77, true));
        assert_eq!(revealed_red(6.0, FAR, NEAR, false), (77, true));
    }

    #[test]
    fn a_previous_winner_s_revealed_reads_follow_its_own_vector() {
        // Pixel 0 of the previous frame, vector 2: the reads at 7 and 5.
        assert_eq!(revealed_red(2.0, FAR, BEYOND, true), (20, false));
        assert_eq!(revealed_red(2.0, BEYOND, FAR, true), (200, false));
        // Both refused: its own texel, in the previous frame.
        assert_eq!(revealed_red(2.0, NEAR, NEAR, true), (77, true));
    }

    #[test]
    fn a_hole_s_rays_reach_fill_reach_past_its_rings() {
        // A row; (0, 1) the only resolved pixel. The hole FILL_RADIUS +
        // FILL_REACH away along the row takes it; the one past, the newest
        // frame's colour at its own place.
        let reach = FILL_RADIUS + FILL_REACH;
        let wide = reach as u32 + 2;
        let p = holes(wide, 3, &[(0, 1, 70, FAR)], 5);
        let at = |x: i32| wide as usize + x as usize;
        assert_eq!(
            (p.texels[at(reach)], p.source[at(reach)]),
            ([70, 70, 70, 255], Source::Fill)
        );
        assert_eq!(
            (p.texels[at(reach + 1)], p.source[at(reach + 1)]),
            ([5, 5, 5, 255], Source::Behind)
        );
    }

    #[test]
    fn equally_far_ray_hits_take_the_first_ray_s() {
        // A 13x3 row, all FAR and flown off but (12, 1), kept in the
        // previous frame, and (0, 1), kept in the newest. The hole (6, 1)
        // meets both along its rays, as far: it takes the first ray's
        // (rightwards), the previous frame's, and gathers it on its own
        // surface at the hole, where the previous frame is 40 and the
        // newest 200.
        const WIDE: u32 = 13;
        let n = WIDE as usize * 3;
        let frame = |c: u8, kept: usize| {
            let mut f = Frame {
                colour: vec![[c, c, c, 255]; n],
                depth: vec![FAR; n],
                motion: vec![[-2.0 * WIDE as f32, 0.0]; n],
            };
            f.motion[kept] = [0.0, 0.0];
            f
        };
        let row = WIDE as usize;
        let previous = frame(40, row + 12);
        let current = frame(200, row);
        let args = Args {
            width: WIDE,
            height: 3,
            ..args(&[0.5])
        };
        let p = &generate(&previous, &current, None, &args)[0];
        assert_eq!(p.texels[row + 6], [40, 40, 40, 255]);
    }

    #[test]
    fn a_refused_hole_blends_its_rays_hits_by_inverse_distance() {
        // (4, 1) of a 13x3 row: (0, 1) at 4 (colour 10) and (12, 1) at 8
        // (colour 90), both FAR. Its reads are refused (what flew off is
        // nearer), so it blends them by 1 / 4 and 1 / 8.
        let p = holes(13, 3, &[(0, 1, 10, FAR), (12, 1, 90, FAR)], 5);
        assert_eq!(p.texels[13 + 4], [37, 37, 37, 255]);
    }

    #[test]
    fn a_refused_hole_blends_no_hit_under_the_hud_found() {
        // The inverse-distance row, but (12, 1) comes from the previous
        // frame and lies under the HUD found in the newest, where the
        // newest colour is laid: (4, 1) takes (0, 1) alone.
        const WIDE: u32 = 13;
        let n = WIDE as usize * 3;
        let frame = |c: u8, kept: (usize, u8)| {
            let mut f = Frame {
                colour: vec![[c, c, c, 255]; n],
                depth: vec![GONE; n],
                motion: vec![[-2.0 * WIDE as f32, 0.0]; n],
            };
            (f.colour[kept.0], f.depth[kept.0], f.motion[kept.0]) =
                ([kept.1, kept.1, kept.1, 255], FAR, [0.0, 0.0]);
            f
        };
        let (left, right) = (WIDE as usize, 2 * WIDE as usize - 1);
        let previous = frame(0, (right, 90));
        let current = frame(5, (left, 10));
        let mut hud = vec![false; n];
        hud[right] = true;
        let none = vec![false; n];
        let args = Args {
            width: WIDE,
            height: 3,
            ..args(&[0.5])
        };
        let ui = Ui::Found {
            current: &hud,
            previous: &none,
        };
        let p = &generate(&previous, &current, Some(ui), &args)[0];
        assert_eq!(p.texels[left + 4], [10, 10, 10, 255]);
        // Without the HUD both are blended.
        let p = &generate(&previous, &current, None, &args)[0];
        assert_eq!(p.texels[left + 4], [37, 37, 37, 255]);
    }

    #[test]
    fn a_refused_hole_s_diagonal_hits_are_sqrt_2_farther() {
        // (4, 4) of a 9x9 picture: (8, 4) 4 steps right (colour 10) and
        // (8, 8) 4 diagonal steps away (colour 90), 4 sqrt 2 long.
        let p = holes(9, 9, &[(8, 4, 10, FAR), (8, 8, 90, FAR)], 5);
        assert_eq!(p.texels[9 * 4 + 4], [43, 43, 43, 255]);
    }

    #[test]
    fn a_hole_s_rays_take_the_farthest_first_hit() {
        // A 13x3 row, every sample flown off but (0, 1) and (12, 1): the
        // hole at (6, 1) is 6 from each, past every ring; its rays along
        // the row meet both, and it takes the farther. Its revealed reads
        // are refused, so its colour is the blend of the hits on the
        // farthest surface: the farther alone, or both, as far, evenly.
        let hit = |depths: [f32; 2]| {
            let p = holes(13, 3, &[(0, 1, 10, depths[0]), (12, 1, 90, depths[1])], 5);
            (p.texels[13 + 6], p.source[13 + 6])
        };
        assert_eq!(hit([FAR, NEAR]), ([10, 10, 10, 255], Source::Fill));
        assert_eq!(hit([NEAR, FAR]), ([90, 90, 90, 255], Source::Fill));
        assert_eq!(hit([FAR, FAR]), ([50, 50, 50, 255], Source::Fill));
        // A ring's pixel, however near, ends the search before any ray:
        // (5, 1) at depth 0 beside the hole. Nothing is nearer than it, so
        // its revealed reads are kept: the newest frame's 5 at the hole.
        // (12, 1)'s would be refused, leaving its own 90.
        let p = holes(13, 3, &[(5, 1, 30, 0.0), (12, 1, 90, FAR)], 5);
        assert_eq!(p.texels[13 + 6], [5, 5, 5, 255]);
    }

    #[test]
    fn a_ring_with_a_pixel_at_depth_zero_ends_the_search() {
        // (3, 2), next to the hole at (4, 2), is at depth 0, the nearest
        // there is; (1, 2), three rings out, is far. The first ring that
        // has any resolved pixel decides, however near that pixel is.
        // Nothing is nearer than (3, 2), so its revealed reads are kept:
        // the newest frame's 0 at the hole; (1, 2)'s would be refused,
        // leaving its own 90.
        let (previous, mut current) = emptied(&[(3, 2, 70), (1, 2, 90)], true);
        current.depth[at(3, 2)] = 0.0;
        let p = &generate(&previous, &current, None, &args(&[0.75]))[0];
        assert_eq!(
            (p.texels[at(4, 2)], p.source[at(4, 2)]),
            ([0, 0, 0, 255], Source::Fill)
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
    fn landings_round_halves_up() {
        // From x = 4 back by 3 at t = 0.5 lands at 2.5, which rounds to 3,
        // not 2 as rounding halves to even would. Pixel 3 reads the red
        // pixel at 4.5, half-way to its black neighbour: Catmull-Rom gives
        // the two middle taps 9/16 each, the outer ones -1/16.
        let previous = flat([0, 0, 0, 255], FAR);
        let mut current = flat([0, 0, 0, 255], FAR);
        current.colour[at(4, 2)] = [255, 0, 0, 255];
        current.depth[at(4, 2)] = NEAR;
        current.motion[at(4, 2)] = [-3.0, 0.0];
        let p = &generate(&previous, &current, None, &args(&[0.5]))[0];
        assert_eq!(
            (p.texels[at(3, 2)], p.source[at(3, 2)]),
            ([143, 0, 0, 255], Source::Current)
        );
        assert_eq!(p.texels[at(2, 2)], [0, 0, 0, 255]);
    }

    /// The miss test, on a frame large enough for the whole square of
    /// MISS_REACH around a landing to lie on the screen.
    mod miss {
        use super::*;

        const W: u32 = 21;
        const H: u32 = 13;
        /// The middle pixel, around which the square fits.
        const X: i32 = 10;
        const Y: i32 = 6;
        const BLACK: [u8; 4] = [0, 0, 0, 255];
        const GREEN: [u8; 4] = [0, 255, 0, 255];
        /// The most pixels by which a fast surface's landing was seen to miss
        /// its own outline while its vector was right.
        const OUTLINE_MISS: i32 = 4;

        fn flat(depth: f32) -> Frame {
            let n = (W * H) as usize;
            Frame {
                colour: vec![BLACK; n],
                depth: vec![depth; n],
                motion: vec![[0.0, 0.0]; n],
            }
        }

        fn at(x: i32, y: i32) -> usize {
            (y * W as i32 + x) as usize
        }

        /// Whether a still green pixel of the newest frame at (x, Y), at
        /// depth key `z`, shows a quarter of the way from `previous`: a
        /// source that misses keeps only the phases nearer its own frame.
        fn shown_early(previous: &Frame, x: i32, z: f32) -> bool {
            let mut current = flat(FAR);
            current.colour[at(x, Y)] = GREEN;
            current.depth[at(x, Y)] = z;
            let args = Args {
                width: W,
                height: H,
                ..super::args(&[0.25])
            };
            generate(previous, &current, None, &args)[0].texels[at(x, Y)] == GREEN
        }

        /// The depth key whose distance is `share` farther than `z`'s.
        fn farther(z: f32, share: f32) -> f32 {
            1.0 - (1.0 - z) / (1.0 + share)
        }

        #[test]
        fn a_missing_vector_shows_only_nearer_its_own_frame() {
            // A near pixel that moved but reports no motion: where its
            // vector points, the other frame is far all around (its two
            // places lie farther apart than the reach), so it misses.
            let mut previous = flat(FAR);
            let mut current = flat(FAR);
            current.colour[at(X + 3, Y)] = GREEN;
            current.depth[at(X + 3, Y)] = NEAR;
            previous.colour[at(X - 3, Y)] = [0, 0, 255, 255];
            previous.depth[at(X - 3, Y)] = NEAR;
            let args = Args {
                width: W,
                height: H,
                ..super::args(&[0.25, 0.75])
            };
            let phases = generate(&previous, &current, None, &args);
            // Nearer the previous frame, only the previous sample shows.
            assert_eq!(phases[0].texels[at(X - 3, Y)], [0, 0, 255, 255]);
            assert_eq!(phases[0].texels[at(X + 3, Y)], BLACK);
            // Nearer the newest, only the newest.
            assert_eq!(phases[1].texels[at(X + 3, Y)], GREEN);
            assert_eq!(phases[1].texels[at(X - 3, Y)], BLACK);
        }

        #[test]
        fn a_partner_within_the_miss_share_is_not_missing() {
            // Around where the vector points, the previous frame is a
            // little farther: a surface's own change in depth between two
            // frames, not a miss.
            let previous = flat(farther(NEAR, MISS_SHARE * 0.9));
            assert!(shown_early(&previous, X, NEAR));
            let previous = flat(farther(NEAR, MISS_SHARE * 1.1));
            assert!(!shown_early(&previous, X, NEAR));
        }

        #[test]
        fn a_far_source_misses_by_its_share_of_distance() {
            // Far keys bunch up: 0.984 is a quarter farther than 0.98,
            // though the keys differ by under half a percent.
            let previous = flat(0.984);
            assert!(!shown_early(&previous, X, 0.98));
        }

        #[test]
        fn a_partner_within_the_reach_is_not_missing() {
            // The source's own surface lies a few pixels from where its
            // vector points: a fast surface's landing beside its outline.
            let mut previous = flat(FAR);
            previous.depth[at(X + OUTLINE_MISS, Y)] = NEAR;
            assert!(shown_early(&previous, X, NEAR));
            let mut previous = flat(FAR);
            previous.depth[at(X + MISS_REACH, Y - MISS_REACH)] = NEAR;
            assert!(shown_early(&previous, X, NEAR));
            let mut previous = flat(FAR);
            previous.depth[at(X + MISS_REACH + 1, Y)] = NEAR;
            previous.depth[at(X, Y - MISS_REACH - 1)] = NEAR;
            assert!(!shown_early(&previous, X, NEAR));
        }

        #[test]
        fn a_vector_off_the_screen_is_no_evidence() {
            // Near the edge, the square around where the vector points
            // leaves the screen, so the sample is shown in every phase.
            let previous = flat(FAR);
            assert!(shown_early(&previous, MISS_REACH - 1, NEAR));
            assert!(!shown_early(&previous, MISS_REACH, NEAR));
            assert!(shown_early(&previous, W as i32 - MISS_REACH, NEAR));
            assert!(!shown_early(&previous, W as i32 - 1 - MISS_REACH, NEAR));
        }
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

    /// Frames of a scene panned right by `pan` pixels from the previous
    /// frame to the newest, its colour and depth at x given by `scene`.
    fn panned(pan: f32, scene: impl Fn(f32) -> ([u8; 4], f32)) -> (Frame, Frame) {
        let make = |shift: f32| {
            let mut frame = flat([0, 0, 0, 255], FAR);
            for y in 0..H as i32 {
                for x in 0..W as i32 {
                    let (colour, depth) = scene(x as f32 - shift);
                    frame.colour[at(x, y)] = colour;
                    frame.depth[at(x, y)] = depth;
                    // Where the pixel was a frame before: `pan` to the left.
                    frame.motion[at(x, y)] = [-pan, 0.0];
                }
            }
            frame
        };
        (make(0.0), make(pan))
    }

    /// A ramp 10 steps a pixel across, so that a shift by a fraction of a
    /// pixel changes every value.
    fn ramp(x: f32) -> ([u8; 4], f32) {
        let v = (10.0 * x + 40.0).round() as u8;
        ([v, v, v, 255], FAR)
    }

    #[test]
    fn a_pan_by_part_of_a_pixel_shifts_the_ramp_by_exactly_its_part() {
        // 2.6 px a frame: at t = 0.25 the newest frame's samples land 1.95
        // to the left and the previous one's 0.65 to the right, which rounds
        // to 2 and 1. Read at their centres, the ramp would come out 2.5
        // steps off; read where they land exactly, within the store's one.
        let pan = 2.6;
        let (previous, current) = panned(pan, ramp);
        let t = [0.25, 0.5, 0.75];
        let phases = generate(&previous, &current, None, &args(&t));
        for (phase, t) in phases.iter().zip(t) {
            for x in 2..=6 {
                let exact = 10.0 * (x as f32 - pan * t) + 40.0;
                let made = f32::from(phase.texels[at(x, 2)][0]);
                assert!(
                    (made - exact).abs() <= 1.0,
                    "t {t} x {x}: {made} for {exact}"
                );
            }
        }
    }

    /// Two frames of a `w` by `h` scene at FAR, the newest `pan` further on
    /// than the previous, sampled at pixel centres, with vectors to match.
    fn panned_2d(w: u32, h: u32, pan: [f32; 2], scene: impl Fn(f32, f32) -> u8) -> (Frame, Frame) {
        let make = |shift: [f32; 2]| {
            let n = (w * h) as usize;
            let mut frame = Frame {
                colour: vec![[0, 0, 0, 255]; n],
                depth: vec![FAR; n],
                motion: vec![[-pan[0], -pan[1]]; n],
            };
            for y in 0..h {
                for x in 0..w {
                    let v = scene(x as f32 - shift[0], y as f32 - shift[1]);
                    frame.colour[(y * w + x) as usize] = [v, v, v, 255];
                }
            }
            frame
        };
        (make([0.0, 0.0]), make(pan))
    }

    /// Keys' cubic kernel with a = -1/2 (Catmull-Rom) at distance d.
    fn keys(d: f32) -> f32 {
        let d = d.abs();
        if d <= 1.0 {
            1.5 * d * d * d - 2.5 * d * d + 1.0
        } else if d < 2.0 {
            -0.5 * d * d * d + 2.5 * d * d - 4.0 * d + 2.0
        } else {
            0.0
        }
    }

    /// The Catmull-Rom reading of a frame's red at (x, y), clamped to the
    /// frame: the 16 pixels nearest weighted by the kernel at their
    /// distance, a pixel past the edge standing in for the edge's; then
    /// clamped to the 4 nearest pixels' range.
    fn cubic(frame: &Frame, w: u32, h: u32, x: f32, y: f32) -> f32 {
        let (x, y) = (x.clamp(0.0, (w - 1) as f32), y.clamp(0.0, (h - 1) as f32));
        let red = |i: f32, j: f32| {
            let (i, j) = (i.clamp(0.0, (w - 1) as f32), j.clamp(0.0, (h - 1) as f32));
            f32::from(frame.colour[(j as u32 * w + i as u32) as usize][0])
        };
        let (bx, by) = (x.floor(), y.floor());
        let mut sum = 0.0;
        for j in -1..=2 {
            for i in -1..=2 {
                let (px, py) = (bx + i as f32, by + j as f32);
                sum += keys(x - px) * keys(y - py) * red(px, py);
            }
        }
        let near = [
            red(bx, by),
            red(bx + 1.0, by),
            red(bx, by + 1.0),
            red(bx + 1.0, by + 1.0),
        ];
        let lo = near.iter().copied().fold(f32::INFINITY, f32::min);
        let hi = near.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        sum.clamp(lo, hi)
    }

    /// Checks every blended pixel of a panned pair against the cubic reading
    /// of each frame where the pan carries it, and returns how many of
    /// those reads fell past the right and the bottom edge.
    fn check_pan(w: u32, h: u32, pan: [f32; 2], scene: impl Fn(f32, f32) -> u8) -> [usize; 2] {
        let (previous, current) = panned_2d(w, h, pan, scene);
        let t = [0.25, 0.5, 0.75];
        let args = Args {
            width: w,
            height: h,
            ..args(&t)
        };
        let mut past = [0, 0];
        for (phase, t) in generate(&previous, &current, None, &args).iter().zip(t) {
            for y in 0..h {
                for x in 0..w {
                    let i = (y * w + x) as usize;
                    if phase.source[i] != Source::Blend {
                        continue;
                    }
                    let (x, y) = (x as f32, y as f32);
                    let (px, py) = (x - pan[0] * t, y - pan[1] * t);
                    let (cx, cy) = (x + pan[0] * (1.0 - t), y + pan[1] * (1.0 - t));
                    past[0] += usize::from(cx > (w - 1) as f32);
                    past[1] += usize::from(cy > (h - 1) as f32);
                    let from_previous = cubic(&previous, w, h, px, py);
                    let exact = from_previous + t * (cubic(&current, w, h, cx, cy) - from_previous);
                    let made = f32::from(phase.texels[i][0]);
                    assert!(
                        (made - exact).abs() <= 1.0,
                        "{w}x{h} t {t} ({x}, {y}): {made} for {exact}"
                    );
                }
            }
        }
        past
    }

    #[test]
    fn a_read_between_pixels_follows_a_curve_exactly() {
        // A quadratic row (10x² + 5) panned by part of a pixel: each phase
        // reads between pixels, where bilinear misses the curve by up to 2.5
        // steps and Catmull-Rom, exact on quadratics, by none (the half a
        // step the row's rounding leaves aside). Only blended pixels whose
        // reads have all four taps inside the row are checked; holes are
        // the fill's.
        let (w, pan) = (6, 0.8);
        let (previous, current) = panned_2d(w, 1, [pan, 0.0], |x, _| {
            (10.0 * x * x + 5.0).clamp(0.0, 255.0).round() as u8
        });
        let t = [0.25, 0.5, 0.75];
        let args = Args {
            width: w,
            height: 1,
            ..args(&t)
        };
        let mut checked = 0;
        for (phase, t) in generate(&previous, &current, None, &args).iter().zip(t) {
            for x in 2..w - 2 {
                let i = x as usize;
                if phase.source[i] != Source::Blend {
                    continue;
                }
                let at = x as f32 - pan * t;
                let exact = 10.0 * at * at + 5.0;
                let made = f32::from(phase.texels[i][0]);
                assert!(
                    (made - exact).abs() <= 1.0,
                    "t {t} x {x}: {made} for {exact}"
                );
                checked += 1;
            }
        }
        assert!(checked >= 4, "{checked} pixels checked");
    }

    #[test]
    fn a_read_at_a_hard_edge_does_not_ring() {
        // A step from 200 to 50 panned by part of a pixel. Catmull-Rom's
        // outer taps would push a read next to the step past either side
        // (to 209 at half-way); clamped to the 2x2 around the read, every
        // pixel stays between the two.
        let (previous, current) = panned(2.6, |x| {
            if x < 4.5 {
                ([200, 200, 200, 255], FAR)
            } else {
                ([50, 50, 50, 255], FAR)
            }
        });
        for phase in generate(&previous, &current, None, &args(&[0.25, 0.5, 0.75])) {
            for (i, texel) in phase.texels.iter().enumerate() {
                assert!(
                    (50..=200).contains(&texel[0]),
                    "pixel {i}: {} rings past the step",
                    texel[0]
                );
            }
        }
    }

    #[test]
    fn the_clamp_takes_its_range_from_the_2x2_alone() {
        // A read at (2.5, 1) of a grey frame: on its own row the outer taps
        // are 200, pulling Catmull-Rom down to 87.5 between the two 100s,
        // and above it sit two 0s that carry no weight on this row. The 2x2
        // around the read is all 100, so the read is 100; a range taken
        // from the 4x4's middle rows and columns would reach 0 to 200 and
        // let 87.5 through.
        let (w, h) = (6, 4);
        let mut frame = Frame {
            colour: vec![[100, 100, 100, 255]; w * h],
            depth: vec![FAR; w * h],
            motion: vec![[0.0, 0.0]; w * h],
        };
        for (x, y, v) in [(1, 1, 200), (4, 1, 200), (2, 0, 0), (3, 0, 0)] {
            frame.colour[y * w + x] = [v, v, v, 255];
        }
        let args = Args {
            width: w as u32,
            height: h as u32,
            ..args(&[0.5])
        };
        let model = Model::new(&args, &frame, &frame);
        assert_eq!(model.catmull_rom(&frame, 2.5, 1.0)[0], 100.0 / 255.0);
    }

    #[test]
    fn a_diagonal_pan_reads_between_pixels_up_to_the_edges() {
        // A curved scene, so a read from the wrong pair of pixels does not
        // come out right by extrapolating, panned by part of a pixel both
        // ways. Reads past the right and bottom edges stop at the last
        // pixel.
        let past = check_pan(W, H, [2.6, 1.3], |x, y| {
            (2.0 * x * x + 5.0 * y * y + x * y + 10.0)
                .clamp(0.0, 255.0)
                .round() as u8
        });
        assert!(past[0] > 0 && past[1] > 0, "no read past an edge: {past:?}");
    }

    #[test]
    fn a_frame_one_pixel_wide_or_tall_reads_only_its_own_pixels() {
        let curve =
            |x: f32, y: f32| (8.0 * x * x + 8.0 * y * y + 20.0).clamp(0.0, 255.0).round() as u8;
        check_pan(1, H, [0.0, 1.3], curve);
        check_pan(W, 1, [2.6, 0.0], curve);
    }

    #[test]
    fn a_hole_reads_its_neighbour_s_surface_only_weighted_anew() {
        // (1, 2) at FAR moves 0.4 to the right a frame and lands on itself.
        // The hole at (2, 2) takes it and reads it at 2.2, between (2, 2),
        // of its surface, and (3, 2), just past the depth tolerance: both
        // fly off. The read is (2, 2)'s colour alone, not its share of it,
        // nor a mix with (3, 2), nor the winner's own.
        let (previous, mut current) = emptied(&[(1, 2, 70)], true);
        current.motion[at(1, 2)] = [-0.4, 0.0];
        current.colour[at(2, 2)] = [150, 150, 150, 255];
        current.depth[at(2, 2)] = FAR;
        current.depth[at(3, 2)] = FAR * 1.0021;
        let p = &generate(&previous, &current, None, &args(&[0.5]))[0];
        assert_eq!(
            (p.texels[at(2, 2)], p.source[at(2, 2)]),
            ([150, 150, 150, 255], Source::Fill)
        );
    }

    #[test]
    fn a_hole_at_the_edge_reads_no_further_than_the_last_pixel() {
        // The last pixel of a row was 2 to the left a frame before, so at
        // t = 0.5 it lands one before the edge, and the hole it leaves reads it one
        // past the edge: the read stops at the last pixel, itself, not at
        // the next row's first.
        let (previous, mut current) = emptied(&[(8, 2, 70)], true);
        current.motion[at(8, 2)] = [-2.0, 0.0];
        current.colour[at(0, 3)] = [200, 200, 200, 255];
        current.depth[at(0, 3)] = FAR;
        let p = &generate(&previous, &current, None, &args(&[0.5]))[0];
        assert_eq!(
            (p.texels[at(8, 2)], p.source[at(8, 2)]),
            ([70, 70, 70, 255], Source::Fill)
        );
        // The same at the bottom, where the next row is past the frame.
        let (previous, mut current) = emptied(&[(4, 4, 90)], true);
        current.motion[at(4, 4)] = [0.0, -2.0];
        let p = &generate(&previous, &current, None, &args(&[0.5]))[0];
        assert_eq!(
            (p.texels[at(4, 4)], p.source[at(4, 4)]),
            ([90, 90, 90, 255], Source::Fill)
        );
    }

    #[test]
    fn a_read_between_pixels_mixes_an_edge_as_the_frame_does() {
        // A far background (200) and a near block (0) panned together by
        // part of a pixel. A real frame's edge pixel is anti-aliased, a mix
        // of both, so a read between pixels at the edge takes in both too:
        // the row falls from one to the other through mixed values, never
        // back up.
        let (previous, current) = panned(2.6, |x| {
            if x < 4.5 {
                ([200, 200, 200, 255], FAR)
            } else {
                ([0, 0, 0, 255], NEAR)
            }
        });
        let phases = generate(&previous, &current, None, &args(&[0.25, 0.5, 0.75]));
        for (phase, t) in phases.iter().zip([0.25, 0.5, 0.75]) {
            let row: Vec<u8> = (0..W as i32).map(|x| phase.texels[at(x, 2)][0]).collect();
            assert!(
                row.windows(2).all(|p| p[0] >= p[1]),
                "t {t}: {row:?} rises again"
            );
            assert!(
                row.iter().any(|&v| v > 1 && v < 199),
                "t {t}: {row:?} has no mixed edge pixel"
            );
        }
    }

    #[test]
    fn a_hole_takes_the_farthest_of_its_nearest_ring() {
        // Every sample lands off the screen but two that stay: (6, 2) near
        // and (8, 2) far, so phase 0.5 is holes around them.
        let mut previous = flat([0, 0, 0, 255], GONE);
        let mut current = flat([0, 0, 0, 255], GONE);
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
        // (1, 2) is 5 away: past the rings, its ray along the row meets it.
        assert_eq!(
            (p.texels[at(1, 2)], p.source[at(1, 2)]),
            ([10, 20, 30, 255], Source::Fill)
        );
        // (2, 2) is 4 away: the last ring.
        assert_eq!(p.source[at(2, 2)], Source::Fill);
    }

    #[test]
    fn equal_fill_candidates_take_the_first_in_row_order() {
        // Candidates in ring 2 off every ray from the hole at (4, 2): its
        // revealed reads are refused and its rays find nothing, so it takes
        // its winner's own texel, which shows which one won.
        let (previous, current) = emptied(&[(6, 3, 90), (6, 1, 70)], true);
        let p = &generate(&previous, &current, None, &args(&[0.5]))[0];
        assert_eq!(p.texels[at(4, 2)], [70, 70, 70, 255]);
        // Within a row, the leftmost.
        let (previous, current) = emptied(&[(6, 3, 90), (2, 3, 70)], true);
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
            Some(Ui::Composited {
                current: &ui,
                previous: None,
                levels: 255,
            }),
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
    fn a_soft_composited_ui_shows_the_generated_scene_through_it() {
        // The scene goes from 40 to 200, 120 generated halfway; the UI's own
        // part is (150, 110, 70) over a quarter of it, in both frames, the k
        // kept from frames before.
        let (previous, current) = (
            flat([40, 40, 40, 255], FAR),
            flat([200, 200, 200, 255], FAR),
        );
        let over = |s: u8| [150 + s / 4, 110 + s / 4, 70 + s / 4, 255];
        let (before, ui) = (
            vec![over(40); previous.colour.len()],
            vec![over(200); current.colour.len()],
        );
        let kept = vec![Estimate::new(0.25, 1000.0, true); ui.len()];
        let composited = |previous_ui: Option<&[[u8; 4]]>| {
            let ui = Ui::Composited {
                current: &ui,
                previous: previous_ui.map(|ui| KeptUi {
                    ui,
                    estimates: &kept,
                }),
                levels: 255,
            };
            generate(&previous, &current, Some(ui), &args(&[0.5])).remove(0)
        };
        let p = composited(Some(&before));
        assert_eq!(p.texels[0], over(120));
        assert!(p.under_ui[0]);
        // Without the last frame's UI, the newest frame's whole.
        assert_eq!(composited(None).texels[0], over(200));
    }

    #[test]
    fn stores_clamp_round_and_are_opaque() {
        assert_eq!(store([-0.5, 1.5, 0.2, 0.0]), [0, 255, 51, 255]);
        assert_eq!(store([0.5, 0.0, 0.0, 0.0])[0], 128);
    }

    /// Second order against a hitch: a striped square, marked in blue,
    /// crosses a textured wall at SPEED pixels per unit of the game's time,
    /// and the frame before the previous one lies `back` units before it,
    /// where the newest is one unit after. The phase is the midpoint unless
    /// a test names others.
    mod second_order {
        use super::*;

        const W: u32 = 128;
        const H: u32 = 48;
        /// The square is wide enough that the previous frame's samples, even
        /// thrown a long hitch ahead, still land on it in the newest frame,
        /// so that the miss test does not hide them.
        const SIDE: i32 = 40;
        const SPEED: f32 = 6.0;
        const X0: i32 = 30;
        const Y0: i32 = 4;
        const NEAR: f32 = 0.3;
        const FAR: f32 = 0.9;
        /// A bad vector to the frame before: weighted -1/24 at the midpoint
        /// with the real times, it would move a sample 10 px, past the cap.
        const BAD: f32 = 240.0;
        /// Red steps from one column of the square to the next.
        const STRIPE: i32 = 4;
        /// Blue: the square's own channel, by which its pixels are told.
        const BLUE: u8 = 255;

        fn at(x: i32, y: i32) -> usize {
            (y * W as i32 + x) as usize
        }

        /// Where the square's left edge is at time t, rounded as `land`.
        fn left(t: f32) -> i32 {
            (X0 as f32 + SPEED * t + HALF_PIXEL).floor() as i32
        }

        /// The frame at time t, its vectors reaching `back` units earlier.
        fn frame(t: f32, back: f32) -> Frame {
            let n = (W * H) as usize;
            let mut f = Frame {
                colour: (0..n)
                    .map(|i| [(i % W as usize * 2) as u8, 0, 0, OPAQUE])
                    .collect(),
                depth: vec![FAR; n],
                motion: vec![[0.0, 0.0]; n],
            };
            let x0 = left(t);
            for y in Y0..Y0 + SIDE {
                for x in x0..x0 + SIDE {
                    // Stripes show a misplaced sample.
                    f.colour[at(x, y)] = [(60 + STRIPE * (x - x0)) as u8, 0, BLUE, OPAQUE];
                    f.depth[at(x, y)] = NEAR;
                    f.motion[at(x, y)] = [-SPEED * back, 0.0];
                }
            }
            f
        }

        /// The midpoint from the previous frame (time 0, its vectors `back`
        /// units back, the square's there replaced by `vector` and `depth`
        /// where given) and the newest (time 1).
        fn run(prev_step: f32, back: f32, vector: Option<f32>, depth: Option<f32>) -> Phase {
            let mut previous = frame(0.0, back);
            for y in Y0..Y0 + SIDE {
                for x in X0..X0 + SIDE {
                    if let Some(v) = vector {
                        previous.motion[at(x, y)] = [v, 0.0];
                    }
                    if let Some(d) = depth {
                        previous.depth[at(x, y)] = d;
                    }
                }
            }
            let args = Args {
                width: W,
                height: H,
                t: &[0.5],
                depth_tolerance: crate::mfg::DEPTH_TOLERANCE,
                motion_scale: [1.0, 1.0],
                depth_inverted: false,
                prev_step,
            };
            generate(&previous, &frame(1.0, 1.0), None, &args).remove(0)
        }

        /// The largest error in 8-bit steps away from the true square's
        /// edges at the midpoint (the edge mix softens them by design), and
        /// how many pixels past its true place the farthest blue pixel lies.
        fn off(phase: &Phase) -> (u8, i32) {
            off_at(phase, 0.5)
        }

        /// `off` against the true frame at time t.
        fn off_at(phase: &Phase, t: f32) -> (u8, i32) {
            let truth = frame(t, 1.0);
            let x0 = left(t);
            let near_edge = |x: i32, y: i32| {
                (x - x0).abs() <= 1
                    || (x - (x0 + SIDE - 1)).abs() <= 1
                    || (y - Y0).abs() <= 1
                    || (y - (Y0 + SIDE - 1)).abs() <= 1
            };
            let (mut error, mut far) = (0, 0);
            for y in 0..H as i32 {
                for x in 0..W as i32 {
                    let (got, want) = (phase.texels[at(x, y)], truth.colour[at(x, y)]);
                    if !near_edge(x, y) {
                        let e = (0..3).map(|k| got[k].abs_diff(want[k])).max().unwrap_or(0);
                        error = error.max(e);
                    }
                    if got[2] > BLUE / 2 {
                        far = far.max(x0 - x).max(x - (x0 + SIDE - 1));
                    }
                }
            }
            (error, far)
        }

        #[test]
        fn each_phase_is_the_true_frame_at_its_own_time() {
            // Thirds move the square by whole pixels, so no landing ties.
            let t = [1.0 / 3.0, 2.0 / 3.0];
            let args = Args {
                width: W,
                height: H,
                t: &t,
                depth_tolerance: crate::mfg::DEPTH_TOLERANCE,
                motion_scale: [1.0, 1.0],
                depth_inverted: false,
                prev_step: 0.0,
            };
            let phases = generate(&frame(0.0, 1.0), &frame(1.0, 1.0), None, &args);
            assert_eq!(off_at(&phases[0], t[0]), (0, 0));
            assert_eq!(off_at(&phases[1], t[1]), (0, 0));
            // Swapped, each would lie the square's 2 px apart off its place.
            assert_eq!(off_at(&phases[1], t[0]).1, 2);
            assert_eq!(off_at(&phases[0], t[1]).1, 2);
        }

        #[test]
        fn a_surface_moved_by_half_pixels_leaves_no_holes() {
            // At 1/4 and 3/4 the square has moved 1.5 and 4.5 px: landings
            // rounded half to even pair up and leave every other column bare.
            let t = [0.25, 0.75];
            let args = Args {
                width: W,
                height: H,
                t: &t,
                depth_tolerance: crate::mfg::DEPTH_TOLERANCE,
                motion_scale: [1.0, 1.0],
                depth_inverted: false,
                prev_step: 0.0,
            };
            let phases = generate(&frame(0.0, 1.0), &frame(1.0, 1.0), None, &args);
            for (phase, &t) in phases.iter().zip(&t) {
                // The true frame's square sits at its place rounded, half a
                // pixel off: half a stripe's step.
                let (error, _) = off_at(phase, t);
                assert!(i32::from(error) <= STRIPE / 2, "{t}: {error}");
            }
        }

        #[test]
        fn the_hitch_shows_in_first_order() {
            // The previous frame's samples go as far again as they came, over
            // the frame before's longer interval: what second order fixes.
            let (error, _) = off(&run(0.0, 2.0, None, None));
            assert!(error >= 4, "{error}");
        }

        #[test]
        fn with_the_real_times_it_is_the_true_frame() {
            assert_eq!(off(&run(2.0, 2.0, None, None)), (0, 0));
            assert_eq!(off(&run(4.0, 4.0, None, None)), (0, 0));
        }

        #[test]
        fn times_that_miss_the_hitch_stay_within_a_pixel() {
            let (_, far) = off(&run(1.0, 2.0, None, None));
            assert!(far <= 1, "{far}");
        }

        #[test]
        fn a_bad_vector_bends_no_further_than_the_cap() {
            // Uncapped, the curve would move the square 10 px.
            let cap = (CURVE_LIMIT * SPEED) as i32;
            let (_, far) = off(&run(2.0, 2.0, Some(BAD), None));
            assert!((1..=cap + 1).contains(&far), "{far}");
        }

        #[test]
        fn another_surface_in_the_newest_frame_leaves_first_order() {
            // The square is at 0.6 in the previous frame, so the newest
            // frame's square that lands on it is another surface: its place
            // there is unknown.
            assert_eq!(
                run(2.0, 2.0, Some(BAD), Some(0.6)),
                run(0.0, 2.0, Some(BAD), Some(0.6))
            );
        }

        #[test]
        fn no_frame_before_leaves_first_order() {
            // The bad vector throws the previous frame's square off the screen
            // in first order; the newest frame's alone draws it.
            assert_eq!(off(&run(0.0, 2.0, Some(BAD), None)).0, 0);
        }

        #[test]
        fn the_chain_takes_the_nearest_then_the_lowest_index() {
            let mut previous = flat([0, 0, 0, OPAQUE], NEAR);
            let mut current = flat([0, 0, 0, OPAQUE], NEAR);
            // Three of the newest frame's pixels land on [4, 2]: [5, 2] and
            // [6, 2] at NEAR, [3, 2] at FAR, which loses; [4, 2] itself
            // lands on [7, 2], beside [7, 2]'s own pixel.
            current.motion[super::at(5, 2)] = [-1.0, 0.0];
            current.motion[super::at(6, 2)] = [-2.0, 0.0];
            current.motion[super::at(3, 2)] = [1.0, 0.0];
            current.motion[super::at(4, 2)] = [3.0, 0.0];
            current.depth[super::at(3, 2)] = FAR;
            previous.depth[super::at(0, 0)] = FAR;
            let args = Args {
                prev_step: 1.0,
                ..super::args(&[0.5])
            };
            let chain = Model::new(&args, &previous, &current).chain;
            assert_eq!(chain[super::at(4, 2)], super::at(5, 2) as u32);
            assert_eq!(chain[super::at(7, 2)], super::at(4, 2) as u32);
            // None lands where [6, 2] was.
            assert_eq!(chain[super::at(6, 2)], EMPTY);
            assert_eq!(chain[super::at(1, 1)], super::at(1, 1) as u32);
            // [0, 0] is FAR in the previous frame and NEAR in the newest.
            assert_eq!(chain[super::at(0, 0)], EMPTY);
        }

        #[test]
        fn the_shift_is_the_quadratic_held_by_the_cap() {
            // Vectors scaled differently on each axis, moving on both, the
            // frame before two intervals back.
            let mut previous = flat([0, 0, 0, OPAQUE], NEAR);
            let mut current = flat([0, 0, 0, OPAQUE], NEAR);
            let p = super::at(4, 2);
            // [7, 3] becomes [4, 2]: (-1.5, -2) scaled is (-3, -1). [4, 2]
            // itself moves away, so [7, 3] alone lands there and nothing
            // lands on [7, 3].
            current.motion[super::at(7, 3)] = [-1.5, -2.0];
            current.motion[p] = [1.0, 0.0];
            let args = Args {
                motion_scale: [2.0, 0.5],
                prev_step: 2.0,
                ..super::args(&[0.5])
            };
            let shift = |previous: &Frame, at: usize, t: f32| {
                Model::new(&args, previous, &current).previous_shift(at, t)
            };
            let near = |got: [f32; 2], want: [f32; 2]| {
                assert!(
                    (got[0] - want[0]).abs() < 1e-6 && (got[1] - want[1]).abs() < 1e-6,
                    "{got:?} against {want:?}"
                );
            };
            // Back (2, 2), ahead (3, 1): the quadratic's weights at 0.5 are
            // -1/24 and 5/12, inside the cap.
            previous.motion[p] = [1.0, 4.0];
            near(shift(&previous, p, 0.5), [7.0 / 6.0, 1.0 / 3.0]);
            // Back (80, 0) bends the curve 3.58 px off the chord, past half
            // the chord (1.58 px): held to that, along the same line.
            previous.motion[p] = [40.0, 0.0];
            near(shift(&previous, p, 0.5), [-0.080_711_48, 0.463_239_25]);
            // [7, 3] has no place in the newest frame: its vector reversed,
            // by t.
            previous.motion[super::at(7, 3)] = [1.0, 2.0];
            near(shift(&previous, super::at(7, 3), 0.25), [-0.5, -0.25]);
        }

        #[test]
        fn a_sample_whose_place_is_known_does_not_miss() {
            // The square's right edge, thrown twice as far as it went: first
            // order finds wall there in the newest frame and calls it missing.
            let previous = frame(0.0, 2.0);
            let current = frame(1.0, 1.0);
            let p = [X0 + SIDE - 1, Y0 + 1];
            let first = Args {
                width: W,
                height: H,
                t: &[0.5],
                depth_tolerance: crate::mfg::DEPTH_TOLERANCE,
                motion_scale: [1.0, 1.0],
                depth_inverted: false,
                prev_step: 0.0,
            };
            assert!(Model::new(&first, &previous, &current).sources(p)[1].2);
            let second = Args {
                prev_step: 2.0,
                ..first
            };
            assert!(!Model::new(&second, &previous, &current).sources(p)[1].2);
        }
    }
}

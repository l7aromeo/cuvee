//! A composited UI over the generated scene (`layUi` in interp.metal).
//!
//! A composited UI pixel is c = p + k s: the UI's own part p (its colour by
//! its alpha, premultiplied or not alike) over the share k = 1 - alpha of
//! the scene s behind it, the colour the game handed. Where the UI holds
//! still and the scene behind it changes between two frames,
//! c2 - c1 = k (s2 - s1) tells k, and p = c2 - k s2, so the UI goes back
//! over each generated scene by its own alpha: a soft edge shows the scene
//! moving behind it, not the newest frame's held still.
//!
//! k is kept per pixel and fit by least squares over the frames the UI
//! holds still in, so a pair that cannot tell it (the scene behind the
//! same in both) uses the earlier ones', and the frames' roundings average
//! down. A pair k does not predict, a fade, a move or a new UI, starts it
//! afresh, and a fresh k is laid only once a later pair confirms it: a UI
//! that fades while the scene changes along its own colour fits one pair
//! with a k it does not have. Where no confirmed k is known the UI is laid
//! whole, scene and all, as the newest frame shows it.

use crate::mfg::GROUP;

/// A composited UI covers a pixel where a channel differs from the colour's
/// by more than this (`kUiDifference`): one and a half 8-bit steps, so that
/// a rounding of one step is not taken for UI.
pub(super) const UI_DIFFERENCE: f32 = 1.5 / 255.0;
/// The scene behind the UI must change by more than this in some channel
/// between the frames for the pair to tell k (`kSceneChange`): three and a
/// half 8-bit steps. Under it the frames' roundings, a step or so, are a
/// large share of the change, and k errs by that share; the half step keeps
/// a change of whole 8-bit steps off it.
pub(super) const SCENE_CHANGE: f32 = 3.5 / 255.0;
/// Under this share of the scene showing through, the UI is laid whole
/// (`kSeeThrough`): four 8-bit steps of the scene's range, which is all that
/// laying it whole can err by there.
pub(super) const SEE_THROUGH: f32 = 4.0 / 255.0;
/// Most a channel of c2 - c1 may stray from k (s2 - s1) for k to tell the
/// pair (`kFitTolerance`): half an 8-bit step of rounding in each UI value
/// and in each colour, and a quarter step for the kept UI's 10 bits. A UI
/// that fades, moves or changes strays further and starts k afresh, so a
/// kept k errs by no more than this over the change behind it.
pub(super) const FIT_TOLERANCE: f32 = 2.5 / 255.0;
/// Largest value of a byte, which the model keeps colours in.
const BYTE: f32 = 255.0;
/// Largest 10-bit value: the generator keeps a frame's UI and k at 10 bits
/// (`kTenBits`).
const TEN_BITS: f32 = 1023.0;
/// Codes a step of the weight's base-2 log (`kWeightSteps`): the weight k
/// was fit with, the sum of |s2 - s1|^2 in 8-bit steps squared, is kept to
/// within a fifth of itself, which is all it needs to share an update.
const WEIGHT_STEPS: f32 = 4.0;
/// Largest weight code (`kWeightCodes`): 6 bits beside k's 10. It stands
/// for 2^(63/4), about 55,000: once there, each pair still moves k by its
/// share of that.
const WEIGHT_CODES: f32 = 63.0;

/// What a composited UI lays over a pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Laid {
    /// The UI as the newest frame shows it, scene and all.
    Whole([f32; 3]),
    /// The UI's own part p and the share k of the scene that shows through.
    Unmixed([f32; 3], f32),
}

impl Laid {
    /// The pixel over generated colour `g`.
    pub(super) fn over(self, g: [f32; 3]) -> [f32; 3] {
        match self {
            Self::Whole(c) => c,
            Self::Unmixed(p, k) => [0, 1, 2].map(|i| p[i] + k * g[i]),
        }
    }
}

/// A kept k (`kUiEstimates`): k at 10 bits and, above it, the code of the
/// weight it was fit with, 0 where none is kept; and whether a later pair
/// confirmed it (`kUiKept`'s top bit).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Estimate(u16, bool);

impl Estimate {
    /// No k kept.
    pub const NONE: Self = Self(0, false);

    /// k and weight `w` as kept: a weight under 1 is kept as 1.
    pub(super) fn new(k: f32, w: f32, confirmed: bool) -> Self {
        // Halves round up, as the kernels' floor(x + 0.5).
        let k = (k.clamp(0.0, 1.0) * TEN_BITS + 0.5).floor() as u16;
        let code = (w.log2() * WEIGHT_STEPS + 0.5)
            .floor()
            .clamp(1.0, WEIGHT_CODES) as u16;
        Self(k | code << 10, confirmed)
    }

    /// The k laid: kept, confirmed, and at least SEE_THROUGH.
    fn laid(self) -> Option<f32> {
        self.get()
            .map(|(k, _)| k)
            .filter(|&k| self.1 && k >= SEE_THROUGH)
    }

    /// k and its weight, if kept.
    fn get(self) -> Option<(f32, f32)> {
        let code = self.0 >> 10;
        (code != 0).then(|| {
            let k = f32::from(self.0 & 0x3ff) / TEN_BITS;
            (k, (f32::from(code) / WEIGHT_STEPS).exp2())
        })
    }
}

/// The last frame at a pixel, when the generator kept that frame's UI.
#[derive(Clone, Copy, Debug)]
pub(super) struct Last {
    /// The UI there.
    pub ui: [f32; 3],
    /// The colour there.
    pub colour: [f32; 3],
    /// Whether the UI covered any pixel of its tile, so that the generator
    /// kept it there; a tile it did not cover was its colour, to within
    /// UI_DIFFERENCE, with no k.
    pub kept: bool,
    /// The k kept there.
    pub estimate: Estimate,
}

/// The output's tiles of GROUP x GROUP pixels in which a frame's UI covers
/// any pixel (`kUiTiles`): where the generator keeps that UI, every pixel
/// of the tile, as faint edges of it can lie within UI_DIFFERENCE of the
/// colour.
pub(super) struct Tiles {
    columns: usize,
    any: Vec<bool>,
}

impl Tiles {
    /// The tiles of a `width` x `height` frame whose UI covers the pixels
    /// `covers` says, row by row.
    pub(super) fn new(width: usize, height: usize, covers: impl Fn(usize) -> bool) -> Self {
        let group = GROUP as usize;
        let columns = width.div_ceil(group);
        let mut any = vec![false; columns * height.div_ceil(group)];
        for at in (0..width * height).filter(|&at| covers(at)) {
            any[(at / width / group) * columns + at % width / group] = true;
        }
        Self { columns, any }
    }

    /// Whether the tile of pixel (x, y) has UI.
    pub(super) fn kept(&self, x: usize, y: usize) -> bool {
        let group = GROUP as usize;
        self.any[(y / group) * self.columns + x / group]
    }
}

/// What a composited UI `c2` lays over the pixel whose newest colour is
/// `s2`, or None where it is no UI, and the k kept there for the next
/// frame. `last` is the last frame there, when the generator kept that
/// frame's UI. k is fit where the UI is not told from the colour too: a
/// faint edge that one frame shows within UI_DIFFERENCE of the colour keeps
/// its k for the next.
pub(super) fn lay(c2: [f32; 3], s2: [f32; 3], last: Option<Last>) -> (Option<Laid>, Estimate) {
    let estimate = last.map_or(Estimate::NONE, |l| {
        let (c1, kept) = if l.kept {
            (kept(l.ui), Some(l.estimate))
        } else {
            (l.colour, None)
        };
        fit(c2, s2, c1, l.colour, kept)
    });
    let laid = match estimate.laid() {
        Some(k) => Laid::Unmixed([0, 1, 2].map(|i| c2[i] - k * s2[i]), k),
        None => Laid::Whole(c2),
    };
    (differs(c2, s2).then_some(laid), estimate)
}

/// A composited UI `current` laid over each pixel of a `width` x `height`
/// output, row by row, whose newest and last colours `colour` and
/// `previous_colour` give, and the k kept there for the next frame.
pub(super) fn lay_all(
    (width, height): (usize, usize),
    current: &[[u8; 4]],
    previous: Option<super::KeptUi<'_>>,
    levels: u16,
    colour: impl Fn(usize) -> [f32; 3],
    previous_colour: impl Fn(usize) -> [f32; 3],
) -> Vec<(Option<Laid>, Estimate)> {
    let tiles = previous.map(|p| {
        Tiles::new(width, height, |q| {
            differs(held(p.ui[q], levels), previous_colour(q))
        })
    });
    (0..width * height)
        .map(|q| {
            let last = previous.zip(tiles.as_ref()).map(|(p, tiles)| Last {
                ui: held(p.ui[q], levels),
                colour: previous_colour(q),
                kept: tiles.kept(q % width, q / width),
                estimate: p.estimates[q],
            });
            lay(held(current[q], levels), colour(q), last)
        })
        .collect()
}

/// Texel `t`'s colour as a texture of `levels` a channel holds it, from
/// the byte the model keeps: the nearest of its levels, as the kernels
/// read it.
pub(super) fn held(t: [u8; 4], levels: u16) -> [f32; 3] {
    let levels = f32::from(levels);
    let at = |v: u8| (f32::from(v) * levels / BYTE).round() / levels;
    [at(t[0]), at(t[1]), at(t[2])]
}

/// Whether UI `c` differs from colour `s` (`isUi`).
pub(super) fn differs(c: [f32; 3], s: [f32; 3]) -> bool {
    (0..3).any(|i| (c[i] - s[i]).abs() > UI_DIFFERENCE)
}

/// `c` as the generator keeps it for the next frame: 10 bits a channel.
fn kept(c: [f32; 3]) -> [f32; 3] {
    c.map(|v| (v.clamp(0.0, 1.0) * TEN_BITS + 0.5).floor() / TEN_BITS)
}

/// k from the UI and the scene in two frames and the k kept, if any
/// (`fit`): the pair's own where it tells k (the scene changed and the UI
/// held still) and the kept k does not predict it, the two fit together
/// where it does, which confirms it; the kept k where the pair cannot tell
/// it but the kept k predicts it; else none. A pair's own k waits for a
/// later pair to confirm it, as a UI that fades while the scene changes
/// along its own colour fits a pair with a k it does not have.
fn fit(c2: [f32; 3], s2: [f32; 3], c1: [f32; 3], s1: [f32; 3], kept: Option<Estimate>) -> Estimate {
    let ds = [0, 1, 2].map(|i| s2[i] - s1[i]);
    let dc = [0, 1, 2].map(|i| c2[i] - c1[i]);
    let predicts = |k: f32| (0..3).all(|i| (dc[i] - k * ds[i]).abs() <= FIT_TOLERANCE);
    let kept = kept.and_then(|e| e.get().map(|(k, w)| (k, w, e)));
    if ds.iter().all(|d| d.abs() <= SCENE_CHANGE) {
        return match kept {
            Some((k, _, e)) if predicts(k) => e,
            _ => Estimate::NONE,
        };
    }
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    // The pair's least-squares k over the three channels, and its weight in
    // 8-bit steps squared.
    let (dcds, dsds) = (dot(dc, ds), dot(ds, ds));
    let k = (dcds / dsds).clamp(0.0, 1.0);
    let w = dsds * BYTE * BYTE;
    if !predicts(k) {
        return Estimate::NONE;
    }
    match kept {
        // Least squares over the frames so far: the kept k's sums, then
        // this pair's.
        Some((kept, weight, _)) if predicts(kept) => Estimate::new(
            (weight * kept + w * k).max(0.0) / (weight + w),
            weight + w,
            true,
        ),
        _ => Estimate::new(k, w, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Grey v in 8-bit steps, as a colour.
    fn grey(v: f32) -> [f32; 3] {
        [v / 255.0; 3]
    }

    /// The UI's own part `p` over the share `k` of scene `s`.
    fn over(p: [f32; 3], k: f32, s: [f32; 3]) -> [f32; 3] {
        [0, 1, 2].map(|i| p[i] + k * s[i])
    }

    /// The last frame's UI `ui` over colour `colour`, in a tile kept.
    fn last(ui: [f32; 3], colour: [f32; 3]) -> Option<Last> {
        Some(Last {
            ui,
            colour,
            kept: true,
            estimate: Estimate::NONE,
        })
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() <= 0.5 / 255.0)
    }

    /// A soft edge's pixel: a quarter of the scene shows through.
    const P: [f32; 3] = [0.6, 0.45, 0.3];
    const K: f32 = 0.25;

    /// The k a pair tells on its own, with none kept: the UI c1 over s1,
    /// then c2 over s2.
    fn told(c2: [f32; 3], s2: [f32; 3], c1: [f32; 3], s1: [f32; 3]) -> Option<f32> {
        lay(c2, s2, last(c1, s1)).1.get().map(|(k, _)| k)
    }

    /// What the UI (P, K) lays over the last of three frames' scenes, the
    /// k the first pair tells kept for the second.
    fn over_three([s0, s1, s2]: [[f32; 3]; 3]) -> Option<Laid> {
        let (c0, c1, c2) = (over(P, K, s0), over(P, K, s1), over(P, K, s2));
        let (_, first) = lay(c1, s1, last(c0, s0));
        lay(c2, s2, kept_with(c1, s1, first)).0
    }

    #[test]
    fn a_still_ui_over_a_moving_scene_goes_back_over_the_generated_one() {
        let laid = over_three([grey(40.0), grey(200.0), grey(90.0)]).expect("UI");
        // Between the last two frames, as the generated scene is.
        let g = grey(150.0);
        assert!(close(laid.over(g), over(P, K, g)), "{laid:?}");
    }

    #[test]
    fn a_pair_s_own_k_waits_for_a_later_pair_to_confirm_it() {
        let (s1, s2) = (grey(40.0), grey(200.0));
        let c2 = over(P, K, s2);
        let (laid, estimate) = lay(c2, s2, last(over(P, K, s1), s1));
        assert_eq!(laid, Some(Laid::Whole(c2)));
        assert_eq!(estimate, Estimate::new(K, weight(160.0), false));
        // A grey UI fading in over a grey scene fits one pair with a k it
        // does not have: 0.41, not 0.25. The next pair, held still, does not
        // confirm it.
        let p = grey(100.0);
        let (s0, s1, s2) = (grey(200.0), grey(40.0), grey(120.0));
        let c0 = over(half(p), 0.5 + K / 2.0, s0);
        let (c1, c2) = (over(p, K, s1), over(p, K, s2));
        let (_, first) = lay(c1, s1, last(c0, s0));
        let k = first.get().expect("the fade fits the pair").0;
        assert!((k - K).abs() > 0.1, "{k}");
        assert_eq!(
            lay(c2, s2, kept_with(c1, s1, first)).0,
            Some(Laid::Whole(c2))
        );
    }

    #[test]
    fn without_the_last_frame_s_ui_it_is_laid_whole() {
        let s2 = grey(200.0);
        let c2 = over(P, K, s2);
        assert_eq!(lay(c2, s2, None).0, Some(Laid::Whole(c2)));
    }

    #[test]
    fn a_ui_that_appears_is_laid_whole() {
        let (s1, s2) = (grey(40.0), grey(200.0));
        let c2 = over(P, K, s2);
        // Not there last frame: that frame's UI was its colour.
        assert_eq!(lay(c2, s2, last(s1, s1)).0, Some(Laid::Whole(c2)));
    }

    /// Half of a UI's own part: the UI at half its alpha.
    fn half(p: [f32; 3]) -> [f32; 3] {
        p.map(|v| v / 2.0)
    }

    #[test]
    fn a_ui_that_fades_in_or_out_is_laid_whole() {
        let (s1, s2) = (grey(40.0), grey(200.0));
        for (before, after) in [
            ((half(P), 0.5 + K / 2.0), (P, K)),
            ((P, K), (half(P), 0.5 + K / 2.0)),
        ] {
            let c1 = over(before.0, before.1, s1);
            let c2 = over(after.0, after.1, s2);
            assert_eq!(lay(c2, s2, last(c1, s1)).0, Some(Laid::Whole(c2)));
        }
    }

    #[test]
    fn under_a_still_scene_it_is_laid_whole() {
        let s = grey(120.0);
        let shift = grey(SCENE_CHANGE * 255.0 - 1.0);
        let moved = [0, 1, 2].map(|i| s[i] + shift[i]);
        let c2 = over(P, K, moved);
        assert_eq!(
            lay(c2, moved, last(over(P, K, s), s)),
            (Some(Laid::Whole(c2)), Estimate::NONE)
        );
        // Just past it, the pair tells k.
        let moved = [0, 1, 2].map(|i| s[i] + shift[i] + 2.0 / 255.0);
        assert!(told(over(P, K, moved), moved, over(P, K, s), s).is_some());
    }

    #[test]
    fn a_ui_the_scene_barely_shows_through_is_laid_whole() {
        let (s1, s2) = (grey(40.0), grey(200.0));
        let laid = |k: f32| {
            let kept = Estimate::new(k, weight(160.0), true);
            lay(over(P, k, s2), s2, kept_with(over(P, k, s1), s1, kept)).0
        };
        let k = SEE_THROUGH * 0.75;
        assert_eq!(laid(k), Some(Laid::Whole(over(P, k, grey(200.0)))));
        assert!(matches!(laid(SEE_THROUGH * 1.5), Some(Laid::Unmixed(..))));
    }

    #[test]
    fn a_ui_within_rounding_of_still_is_unmixed_and_past_it_is_not() {
        let (s1, s2) = (grey(40.0), grey(200.0));
        let c2 = over(P, K, s2);
        let nudged = |by: f32| {
            let mut c1 = over(P, K, s1);
            c1[1] += by / 255.0;
            c1
        };
        assert!(told(c2, s2, nudged(2.0), s1).is_some());
        assert_eq!(told(c2, s2, nudged(4.0), s1), None);
    }

    #[test]
    fn a_faint_edge_the_newest_frame_does_not_tell_from_the_colour_keeps_its_k() {
        // A few hundredths of a dark UI, a step off the colour now.
        let (p, k) = (grey(2.0), 0.98);
        let (s1, s2) = (grey(200.0), grey(40.0));
        let (c1, c2) = (over(p, k, s1), over(p, k, s2));
        assert!(!differs(c2, s2));
        let kept = Estimate::new(k, weight(100.0), true);
        let (laid, estimate) = lay(c2, s2, kept_with(c1, s1, kept));
        assert_eq!(laid, None);
        // Within a 10-bit level: the kept UI's own 10 bits move it by most of
        // one over this change.
        assert!((k_of(estimate) - k).abs() <= 1.0 / TEN_BITS, "{estimate:?}");
    }

    #[test]
    fn where_the_ui_matches_the_colour_it_lays_nothing() {
        let s = grey(100.0);
        assert_eq!(lay(s, s, None).0, None);
        assert_eq!(lay([s[0] + 1.0 / 255.0, s[1], s[2]], s, None).0, None);
        assert!(lay([s[0] + 2.0 / 255.0, s[1], s[2]], s, None).0.is_some());
    }

    #[test]
    fn a_faint_edge_within_rounding_of_the_colour_is_unmixed_where_its_tile_was_kept() {
        // A few hundredths of the UI: within a step of the colour last frame,
        // more over the darker one now.
        let (p, k) = (grey(4.0), 0.97);
        let (s1, s2) = (grey(100.0), grey(40.0));
        let (c1, c2) = (over(p, k, s1), over(p, k, s2));
        assert!(!differs(c1, s1) && differs(c2, s2));
        let told = |kept| {
            let last = Some(Last {
                ui: c1,
                colour: s1,
                kept,
                estimate: Estimate::NONE,
            });
            lay(c2, s2, last).1.get().expect("a k told").0
        };
        assert!((told(true) - k).abs() <= 0.5 / TEN_BITS, "{}", told(true));
        // In a tile not kept the last frame's UI reads as its colour, its
        // step off it a 2% error in k: over a generated colour far from the
        // newest, as in a textured scene, three steps.
        assert!((told(false) - k).abs() > 0.01, "{}", told(false));
    }

    #[test]
    fn a_tile_is_kept_where_any_of_its_pixels_is_ui() {
        let group = GROUP as usize;
        // Two tiles and a part one across, two down; UI at one pixel in
        // the second tile of the second row.
        let (width, height) = (2 * group + 1, group + 1);
        let at = group * width + group + 3;
        let tiles = Tiles::new(width, height, |i| i == at);
        let kept: Vec<(usize, usize)> = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .filter(|&(x, y)| tiles.kept(x, y))
            .collect();
        assert_eq!(
            kept,
            [
                (group, group),
                (group + 1, group),
                (group + 2, group),
                (group + 3, group),
                (group + 4, group),
                (group + 5, group),
                (group + 6, group),
                (group + 7, group)
            ]
        );
    }

    /// The last frame's UI `ui` over colour `colour`, with `estimate` kept.
    fn kept_with(ui: [f32; 3], colour: [f32; 3], estimate: Estimate) -> Option<Last> {
        Some(Last {
            ui,
            colour,
            kept: true,
            estimate,
        })
    }

    /// The k an estimate keeps.
    fn k_of(estimate: Estimate) -> f32 {
        estimate.get().expect("a k kept").0
    }

    /// Weight of a pair whose scene changes by `steps` 8-bit steps in each
    /// channel.
    fn weight(steps: f32) -> f32 {
        3.0 * steps * steps
    }

    #[test]
    fn a_kept_k_lays_the_ui_where_the_scene_behind_it_did_not_change() {
        // The same colour in both frames, as where a texture repeats at the
        // motion's step: the pair cannot tell k, the kept one does.
        let s = grey(120.0);
        let c = over(P, K, s);
        let kept = Estimate::new(K, weight(40.0), true);
        let (laid, estimate) = lay(c, s, kept_with(c, s, kept));
        let g = grey(30.0);
        assert!(close(laid.expect("UI").over(g), over(P, K, g)), "{laid:?}");
        assert_eq!(estimate, kept);
        assert_eq!(
            lay(c, s, last(c, s)),
            (Some(Laid::Whole(c)), Estimate::NONE)
        );
    }

    #[test]
    fn a_ui_that_fades_over_a_still_scene_drops_its_kept_k() {
        let s = grey(120.0);
        let c1 = over(P, K, s);
        // Three steps brighter: past FIT_TOLERANCE with no change behind.
        let c2 = c1.map(|v| v + 3.0 / 255.0);
        let kept = Estimate::new(K, weight(40.0), true);
        assert_eq!(
            lay(c2, s, kept_with(c1, s, kept)),
            (Some(Laid::Whole(c2)), Estimate::NONE)
        );
    }

    #[test]
    fn a_pair_the_kept_k_does_not_predict_starts_it_afresh() {
        let (s1, s2) = (grey(40.0), grey(200.0));
        let (c1, c2) = (over(P, K, s1), over(P, K, s2));
        // Kept far from the pair's: a UI that changed in frames not seen.
        let (_, estimate) = lay(
            c2,
            s2,
            kept_with(c1, s1, Estimate::new(0.6, weight(200.0), true)),
        );
        assert!((k_of(estimate) - K).abs() < 0.5 / TEN_BITS, "{estimate:?}");
        assert_eq!(estimate, Estimate::new(K, weight(160.0), false));
    }

    #[test]
    fn pairs_that_agree_are_fit_together_by_their_weights() {
        let (s1, s2) = (grey(40.0), grey(200.0));
        // This pair's k is a hundredth off the kept one, within FIT_TOLERANCE
        // over its change; the kept one weighs three times as much.
        let k = K + 0.01;
        let (c1, c2) = (over(P, k, s1), over(P, k, s2));
        let kept = Estimate::new(K, 3.0 * weight(160.0), true);
        let (_, estimate) = lay(c2, s2, kept_with(c1, s1, kept));
        let (kept_k, kept_w) = kept.get().expect("kept");
        let w = weight(160.0);
        let fit = (kept_w * kept_k + w * k) / (kept_w + w);
        assert!(
            (k_of(estimate) - fit).abs() <= 0.5 / TEN_BITS,
            "{estimate:?}, {fit}"
        );
        // The kept k alone would not be the fit: the pair moved it.
        assert_ne!(estimate.0 & 0x3ff, kept.0 & 0x3ff);
        // The pair confirms the kept k.
        assert!(estimate.1, "{estimate:?}");
    }

    #[test]
    fn a_pair_weighs_each_channel_by_its_own_change() {
        // Two channels of the scene change by 80 steps, one not at all, then
        // by 40: weights well under the largest code, so each counts.
        let steps = |c: [f32; 3]| c.map(|v| v / 255.0);
        let [s1, s2, s3] = [
            [80.0, 120.0, 160.0],
            [160.0, 120.0, 80.0],
            [120.0, 120.0, 120.0],
        ]
        .map(steps);
        let (_, first) = lay(over(P, K, s2), s2, last(over(P, K, s1), s1));
        // k within two 10-bit levels: the kept UI's own 10 bits, over a
        // change of 80 steps.
        assert!((k_of(first) - K).abs() <= 2.0 / TEN_BITS, "{first:?}");
        let code = |w: f32| Estimate::new(K, w, false).0 >> 10;
        assert_eq!((first.0 >> 10, first.1), (code(2.0 * 80.0 * 80.0), false));
        // The next pair's weight adds to it, and confirms it.
        let (_, next) = lay(over(P, K, s3), s3, kept_with(over(P, K, s2), s2, first));
        assert_eq!(
            (next.0 >> 10, next.1),
            (code(2.0 * (80.0 * 80.0 + 40.0 * 40.0)), true)
        );
    }

    #[test]
    fn each_pixel_reads_the_last_ui_by_its_own_tile() {
        // The faint edge above, a step off the colour last frame, across a
        // row of two tiles; UI past rounding at its first pixel keeps the
        // first tile only.
        let group = GROUP as usize;
        let (width, height) = (2 * group, 1);
        let (p, k) = (grey(4.0), 0.97);
        let (s1, s2) = (grey(100.0), grey(40.0));
        let byte = |c: [f32; 3]| {
            let [r, g, b] = c.map(|v| (v * 255.0).round() as u8);
            [r, g, b, 255]
        };
        let mut previous = vec![byte(over(p, k, s1)); width];
        previous[0] = byte(grey(200.0));
        let current = vec![byte(over(p, k, s2)); width];
        let estimates = vec![Estimate::NONE; width];
        let laid = lay_all(
            (width, height),
            &current,
            Some(super::super::KeptUi {
                ui: &previous,
                estimates: &estimates,
            }),
            255,
            |_| s2,
            |_| s1,
        );
        let from = |kept| {
            let last = Some(Last {
                ui: held(previous[1], 255),
                colour: s1,
                kept,
                estimate: Estimate::NONE,
            });
            lay(held(current[1], 255), s2, last).1
        };
        assert_ne!(from(true), from(false));
        assert_eq!(laid[1].1, from(true));
        assert_eq!(laid[group + 1].1, from(false));
    }

    #[test]
    fn the_frames_roundings_average_down() {
        // A UI over a scene panning through shades, each frame's colours
        // rounded to 8 bits as a game hands them.
        let byte = |c: [f32; 3]| c.map(|v| (v * BYTE).round() / BYTE);
        let (p, k) = ([0.31, 0.22, 0.13], 0.37);
        let scene = |t: u32| {
            let v = |m: u32| ((t * m + 17) % 200 + 20) as f32;
            byte([v(37), v(53), v(71)].map(|v| v / BYTE))
        };
        let mut c1 = byte(over(p, k, scene(0)));
        let mut estimate = Estimate::NONE;
        let mut errors = Vec::new();
        for t in 1..40 {
            let s2 = scene(t);
            let c2 = byte(over(p, k, s2));
            estimate = lay(c2, s2, kept_with(c1, scene(t - 1), estimate)).1;
            errors.push((k_of(estimate) - k).abs());
            c1 = c2;
        }
        let first = errors[0];
        let last = errors[errors.len() - 1];
        assert!(first > 1.0 / TEN_BITS, "{first}");
        assert!(last < first / 2.0, "{errors:?}");
    }

    #[test]
    fn a_ui_whose_alpha_drifts_slowly_stays_within_the_fit_tolerance() {
        // The share showing through grows by a thousandth a frame, under
        // FIT_TOLERANCE each pair, past it over a few dozen. The scene pans
        // through shades; the generated colour lies halfway between.
        let p_at = |k: f32| [0.6, 0.45, 0.3].map(|v| v * (1.0 - k) / (1.0 - K));
        let scene = |t: u32| grey(((t * 47) % 180 + 40) as f32);
        let mut estimate = Estimate::NONE;
        let mut misfits = 0;
        for t in 1..120 {
            let (k1, k2) = (K + (t - 1) as f32 / 1000.0, K + t as f32 / 1000.0);
            let (s1, s2) = (scene(t - 1), scene(t));
            let (c1, c2) = (over(p_at(k1), k1, s1), over(p_at(k2), k2, s2));
            let (laid, next) = lay(c2, s2, kept_with(c1, s1, estimate));
            misfits += usize::from(next == Estimate::NONE);
            let laid = laid.expect("UI");
            // The first pair's k waits for the second's.
            if t == 1 {
                assert_eq!(laid, Laid::Whole(c2));
            } else {
                let g = [0, 1, 2].map(|i| (s1[i] + s2[i]) / 2.0);
                let (made, truth) = (laid.over(g), over(p_at(k2), k2, g));
                let off = (0..3)
                    .map(|i| (made[i] - truth[i]).abs())
                    .fold(0.0, f32::max);
                assert!(off <= FIT_TOLERANCE, "frame {t}: {off}");
            }
            estimate = next;
        }
        // The kept k follows each pair, so none starts it afresh: never laid
        // whole after the first.
        assert_eq!(misfits, 0);
    }

    #[test]
    fn an_estimate_keeps_k_at_ten_bits_and_its_weight_by_quarter_octaves() {
        let (k, w) = Estimate::new(0.25, 100.0, false).get().expect("kept");
        assert_eq!(k, 256.0 / TEN_BITS);
        // 4 log2(100) is 26.6: code 27, 2^6.75.
        assert_eq!(w, 6.75f32.exp2());
        assert_eq!(
            Estimate::new(1.5, 1e9, false).get(),
            Some((1.0, (WEIGHT_CODES / WEIGHT_STEPS).exp2()))
        );
        assert_eq!(
            Estimate::new(-1.0, 0.5, false).get(),
            Some((0.0, 0.25f32.exp2()))
        );
        assert_eq!(Estimate::NONE.get(), None);
    }

    #[test]
    fn a_texel_is_read_at_its_texture_s_levels() {
        assert_eq!(held([0, 51, 255, 7], 255), [0.0, 0.2, 1.0]);
        // 1 and 128 of 255 fall between 10-bit levels: 4.01 and 513.5 of
        // 1023.
        assert_eq!(
            held([1, 128, 255, 0], 1023),
            [4.0 / 1023.0, 514.0 / 1023.0, 1.0]
        );
    }

    #[test]
    fn the_last_frame_s_ui_is_kept_at_ten_bits() {
        assert_eq!(kept([0.0, 1.0, 2.0]), [0.0, 1.0, 1.0]);
        assert_eq!(
            kept([-1.0, 0.4 / 1023.0, 0.6 / 1023.0]),
            [0.0, 0.0, 1.0 / 1023.0]
        );
    }
}

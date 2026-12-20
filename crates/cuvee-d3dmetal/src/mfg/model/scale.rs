//! The scale passes (`scale` and `scale_ui` in interp.metal): every phase
//! brought from the colour's size to a larger output's, as the game takes
//! its own colour there, with the UI laid over it at that size.

use super::upsample::Size;
use super::{Phase, Ui, store, unorm};

/// A composited UI covers a pixel where a channel differs from the scaled
/// colour's by more than this (`kUiDifference`): one and a half 8-bit steps.
const UI_DIFFERENCE: f32 = 1.5 / 255.0;

/// Past this weight, a scaled pixel's source is its second texel's.
const NEARER: f32 = 0.5;

/// `phases`, made at `from`, at `to`, with `ui` (at `to`) laid over them;
/// `colour` is the newest frame's at `from`, against which a composited UI
/// is told. A HUD found is laid before, at `from`, so it lays nothing here.
/// Each pixel's source, and whether it is under a UI or HUD, is that of the
/// texel nearest its centre, or under the UI laid here.
pub fn scale(
    phases: &[Phase],
    from: Size,
    to: Size,
    ui: Option<Ui<'_>>,
    colour: &[[u8; 4]],
) -> Vec<Phase> {
    let mut scaled: Vec<Phase> = phases
        .iter()
        .map(|_| Phase {
            texels: Vec::with_capacity((to.0 * to.1) as usize),
            source: Vec::with_capacity((to.0 * to.1) as usize),
            under_ui: Vec::with_capacity((to.0 * to.1) as usize),
        })
        .collect();
    for y in 0..to.1 {
        for x in 0..to.0 {
            let at = scaled_at(from, to, [x, y]);
            let q = (y * to.0 + x) as usize;
            let (u, alpha) = match ui {
                None | Some(Ui::Found { .. }) => ([0.0; 4], 0.0),
                Some(Ui::Layer(texels)) => (unorm(texels[q]), unorm(texels[q])[3]),
                Some(Ui::Composited(texels)) => {
                    let u = unorm(texels[q]);
                    let c = at.read(colour);
                    let differs = (0..3).any(|i| (u[i] - c[i]).abs() > UI_DIFFERENCE);
                    (u, if differs { 1.0 } else { 0.0 })
                }
            };
            for (phase, out) in phases.iter().zip(&mut scaled) {
                let mut c = at.read(&phase.texels);
                // Where alpha is 0 this leaves c as it is, as the kernel's
                // skipped blend does.
                for i in 0..3 {
                    c[i] += alpha * (u[i] - c[i]);
                }
                out.texels.push(store(c));
                out.source.push(phase.source[at.nearest()]);
                out.under_ui
                    .push(alpha > 0.0 || phase.under_ui[at.nearest()]);
            }
        }
    }
    scaled
}

/// Where an output pixel reads a texture at the colour's size
/// (`scaledAt`): the two texels its centre lies between in each direction,
/// edges clamped, and the weight of the second, eased by smoothstep.
struct Scaled {
    width: usize,
    lo: [usize; 2],
    hi: [usize; 2],
    w: [f32; 2],
}

fn scaled_at(from: Size, to: Size, q: [u32; 2]) -> Scaled {
    let axis = |q: u32, n: u32, m: u32| {
        let at = (q as f32 + 0.5) * n as f32 / m as f32 - 0.5;
        let base = at.floor();
        let f = at - base;
        let clamp = |i: f32| (i as i64).clamp(0, i64::from(n) - 1) as usize;
        (clamp(base), clamp(base + 1.0), f * f * (3.0 - 2.0 * f))
    };
    let (lx, hx, wx) = axis(q[0], from.0, to.0);
    let (ly, hy, wy) = axis(q[1], from.1, to.1);
    Scaled {
        width: from.0 as usize,
        lo: [lx, ly],
        hi: [hx, hy],
        w: [wx, wy],
    }
}

impl Scaled {
    /// The texture's value here, read through a UNORM view, as the kernel
    /// blends it: across, then down.
    fn read(&self, texels: &[[u8; 4]]) -> [f32; 4] {
        let at = |x: usize, y: usize| unorm(texels[y * self.width + x]);
        let across = |y: usize| {
            let (a, b) = (at(self.lo[0], y), at(self.hi[0], y));
            [0, 1, 2, 3].map(|i| a[i] + self.w[0] * (b[i] - a[i]))
        };
        let (top, bottom) = (across(self.lo[1]), across(self.hi[1]));
        [0, 1, 2, 3].map(|i| top[i] + self.w[1] * (bottom[i] - top[i]))
    }

    /// The texel nearest the pixel's centre.
    fn nearest(&self) -> usize {
        let pick = |i: usize| {
            if self.w[i] > NEARER {
                self.hi[i]
            } else {
                self.lo[i]
            }
        };
        pick(1) * self.width + pick(0)
    }
}

#[cfg(test)]
mod tests {
    use super::super::Source;
    use super::*;

    fn phase(texels: Vec<[u8; 4]>) -> Phase {
        let n = texels.len();
        Phase {
            texels,
            source: vec![Source::Blend; n],
            under_ui: vec![false; n],
        }
    }

    fn grey(v: u8) -> [u8; 4] {
        [v, v, v, 255]
    }

    #[test]
    fn a_ramp_scales_with_eased_weights_and_clamped_edges() {
        // 9 texels to 10 pixels, as 1728 to 1920.
        let row: Vec<[u8; 4]> = (0..9).map(|i| grey(i * 20)).collect();
        let out = scale(&[phase(row)], (9, 1), (10, 1), None, &[]);
        let got: Vec<u8> = out[0].texels.iter().map(|t| t[0]).collect();
        // Pixel q's centre is at (q + 0.5) * 0.9 - 0.5 texels: the first
        // lies before texel 0 and clamps; then f = 0.85, 0.75 ... 0.05 over
        // texels 0..8, each eased by 3f^2 - 2f^3.
        let eased = |base: f32, f: f32| {
            let w = f * f * (3.0 - 2.0 * f);
            (20.0 * (base + w)).round() as u8
        };
        let mut want = vec![0];
        want.extend((0..8).map(|i| eased(i as f32, 0.85 - 0.1 * i as f32)));
        want.push(160);
        assert_eq!(got, want);
        assert!(out[0].under_ui.iter().all(|&u| !u));
    }

    #[test]
    fn both_directions_scale_apart() {
        // A 2x2 of four greys to 4x3: corners stay, the middle eases.
        let texels = vec![grey(0), grey(100), grey(200), grey(40)];
        let out = scale(&[phase(texels)], (2, 2), (4, 3), None, &[]);
        let got: Vec<u8> = out[0].texels.iter().map(|t| t[0]).collect();
        // x: centres at -0.25, 0.25, 0.75, 1.25 (weights 0, 0.15625,
        // 0.84375, 1 after clamping); y: -1/6, 0.5, 7/6 (0, 0.5, 1).
        let x = [0.0f32, 0.15625, 0.84375, 1.0];
        let y = [0.0f32, 0.5, 1.0];
        let lerp = |a: f32, b: f32, w: f32| a + w * (b - a);
        let mut want = Vec::new();
        for wy in y {
            for wx in x {
                let top = lerp(0.0, 100.0, wx);
                let bottom = lerp(200.0, 40.0, wx);
                want.push(lerp(top, bottom, wy).round() as u8);
            }
        }
        assert_eq!(got, want);
    }

    #[test]
    fn a_ui_layer_is_laid_over_at_the_output_size_by_its_alpha() {
        let texels = vec![grey(0), grey(0)];
        let ui = [[255, 255, 255, 0], [255, 0, 0, 255], [255, 255, 255, 128]];
        let out = scale(&[phase(texels)], (2, 1), (3, 1), Some(Ui::Layer(&ui)), &[]);
        assert_eq!(out[0].texels[0], grey(0));
        assert_eq!(out[0].texels[1], [255, 0, 0, 255]);
        assert_eq!(out[0].texels[2], grey(128));
        assert_eq!(out[0].under_ui, [false, true, true]);
    }

    #[test]
    fn a_composited_ui_is_where_it_differs_from_the_colour_scaled_alike() {
        // Two texels to three pixels: the middle reads both, half and half.
        let colour = [grey(0), grey(100)];
        let scene = phase(vec![grey(10), grey(10)]);
        let ui = |middle: u8| [grey(0), grey(middle), grey(100)];
        let at = |middle: u8| {
            let ui = ui(middle);
            scale(
                std::slice::from_ref(&scene),
                (2, 1),
                (3, 1),
                Some(Ui::Composited(&ui)),
                &colour,
            )
            .remove(0)
        };
        // The scaled colour is 50 there: one step off is no UI, two are.
        assert_eq!(at(51).under_ui, [false, false, false]);
        assert_eq!(at(51).texels[1], grey(10));
        assert_eq!(at(52).under_ui, [false, true, false]);
        assert_eq!(at(52).texels[1], grey(52));
    }

    #[test]
    fn a_ui_layer_is_read_at_each_pixel_s_own_row() {
        let ui = [
            [0, 0, 0, 0],
            [0, 0, 0, 0],
            [255, 0, 0, 255],
            [255, 0, 0, 255],
        ];
        let out = scale(
            &[phase(vec![grey(0); 4])],
            (2, 2),
            (2, 2),
            Some(Ui::Layer(&ui)),
            &[],
        );
        assert_eq!(out[0].under_ui, [false, false, true, true]);
        assert_eq!(out[0].texels[2], [255, 0, 0, 255]);
    }

    #[test]
    fn a_hud_found_was_laid_before_and_stays_marked() {
        let mut made = phase(vec![grey(0), grey(90)]);
        made.under_ui = vec![false, true];
        let found = [false, true];
        let ui = Ui::Found {
            current: &found,
            previous: &found,
        };
        let out = scale(&[made], (2, 1), (4, 1), Some(ui), &[]);
        let plain = scale(&[phase(vec![grey(0), grey(90)])], (2, 1), (4, 1), None, &[]);
        assert_eq!(out[0].texels, plain[0].texels);
        assert_eq!(out[0].under_ui, [false, false, true, true]);
    }

    #[test]
    fn a_composited_ui_exactly_the_threshold_off_is_no_ui() {
        // The middle reads 1.5 steps from both 0 and 3: exactly the
        // threshold, which is not past it.
        let colour = [grey(0), grey(3)];
        let ui = [grey(0), grey(3), grey(3)];
        let out = scale(
            &[phase(vec![grey(10), grey(10)])],
            (2, 1),
            (3, 1),
            Some(Ui::Composited(&ui)),
            &colour,
        );
        assert_eq!(out[0].under_ui, [false, false, false]);
    }

    #[test]
    fn a_source_halfway_between_two_texels_is_the_first_s_on_both_axes() {
        // 2x2 to 3x3: the middle row and column lie exactly halfway.
        let mut first = phase(vec![grey(0); 4]);
        first.source = vec![
            Source::Previous,
            Source::Current,
            Source::Blend,
            Source::Current,
        ];
        let out = scale(&[first], (2, 2), (3, 3), None, &[]);
        use Source::{Blend, Current, Previous};
        assert_eq!(
            out[0].source,
            [
                Previous, Previous, Current, Previous, Previous, Current, Blend, Blend, Current
            ]
        );
    }

    #[test]
    fn every_phase_is_scaled_and_each_pixel_keeps_its_nearest_source() {
        let mut first = phase(vec![grey(0), grey(90)]);
        first.source = vec![Source::Previous, Source::Current];
        let second = phase(vec![grey(30), grey(30)]);
        let out = scale(&[first, second], (2, 1), (4, 1), None, &[]);
        assert_eq!(out.len(), 2);
        assert_eq!(
            out[0].source,
            [
                Source::Previous,
                Source::Previous,
                Source::Current,
                Source::Current
            ]
        );
        assert!(out[1].texels.iter().all(|&t| t == grey(30)));
    }
}

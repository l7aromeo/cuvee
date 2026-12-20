//! What each generate encodes, from what the generator holds.

use super::{MAX_PHASES, MOST_PHASES, Pass, Refusal};

/// What one generate encodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Generate {
    /// The kernels to run, in order, for the first [`MAX_PHASES`] phases.
    /// None when there is no previous real frame to generate from: this
    /// frame's inputs are only kept.
    pub passes: Option<&'static [Pass]>,
    /// Whether the kept frame came after another of the same run, so that
    /// its vectors point at a real frame: the kernels may curve its samples
    /// through that one. Not after a reset, whose first frame's vectors
    /// point across the cut.
    pub chained: bool,
    /// Whether the HUD finder runs: the frame has no UI layer.
    pub finds_hud: bool,
    /// The half of the tiles' checkerboard the HUD finder's evidence looks
    /// at where they hold nothing, 0 or 1: the frames it ran since it
    /// started afresh, before this one, modulo 2 (`model::hud::Hud`'s).
    pub hud_turn: u32,
    /// The kernels to run again for each later run of up to [`MAX_PHASES`]
    /// phases, in the first run's planes: all but the passes once a frame
    /// ([`Pass::once_a_frame`]), which ran in the first.
    pub again: Option<&'static [Pass]>,
    /// What a composited UI does with what was kept of it (`uiStep`).
    pub ui_step: UiStep,
}

/// What a composited UI does with what the generator kept of it: the UI
/// and the k fit to it, in place (`uiStep`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiStep {
    /// Nothing kept follows on: the first frame with a UI, or after a
    /// frame without one or a reset. It keeps this frame's.
    Afresh = 0,
    /// The last frame's is kept: it fits this frame to it and keeps this
    /// frame's in its place.
    Follows = 1,
    /// This frame's is kept already, by an earlier run over the same
    /// frame: it reads it and writes nothing.
    Again = 2,
}

/// The previous interval over the newest, in the game's time, that second
/// order assumes: equal steps. D3DMetal's deltaTime and present times are
/// no clock of the game's content (they jump where the frame index steps
/// evenly). Reflex's simulation-start markers would replace it once checked
/// against the frame index; a game that sends none keeps equal steps.
const EQUAL_STEPS: f32 = 1.0;

impl Generate {
    /// The kernels' `prevStep`: equal steps (1.0) when chained, else 0, which
    /// keeps the kept frame's samples on first order.
    pub fn prev_step(&self) -> f32 {
        if self.chained { EQUAL_STEPS } else { 0.0 }
    }

    /// The runs of phases `count` phases take, each its first phase's
    /// place and its length.
    pub fn runs(count: usize) -> impl Iterator<Item = (usize, usize)> {
        (0..count)
            .step_by(MAX_PHASES)
            .map(move |first| (first, (count - first).min(MAX_PHASES)))
    }
}

/// `Pass::FINDING_HUD` once the planes have been emptied: without the
/// Clear. Without its first pass too while the HUD finder follows on.
const FINDING_HUD_CLEARED: [Pass; 13] = [
    Pass::HudClear,
    Pass::HudLook,
    Pass::HudEvidence,
    Pass::HudNear,
    Pass::HudMask,
    Pass::NearRows,
    Pass::InvertDepth,
    Pass::InvertIndex,
    Pass::SplatDepth,
    Pass::SplatIndex,
    Pass::Footprint,
    Pass::Resolve,
    Pass::Fill,
];

/// The generator's state between calls.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schedule {
    /// Whether the previous real frame's inputs are kept.
    has_previous: bool,
    /// Whether the kept frame itself came after a kept frame.
    follows: bool,
    /// Whether the depth and index planes have been emptied once.
    cleared: bool,
    /// Phases the last generate made; 0 when it made none.
    made: usize,
    /// Whether the HUD finder's counts and kept HUD follow on from the last
    /// generate: it ran then, with no reset since.
    hud_follows: bool,
    /// Frames the HUD finder ran since it started afresh.
    hud_frames: u32,
    /// Whether the last generate laid a UI.
    laid_ui: bool,
}

/// The passes with a UI layer, finding the HUD, and finding it once the
/// planes are emptied.
type Lists = (&'static [Pass], &'static [Pass], &'static [Pass]);

/// The lists for an output larger than the colour, the phases scaled to it
/// last. A UI layer is laid over them there, by `ScaleUi` in place of the
/// composite. The HUD found is laid by the fill, at the colour's size where
/// it was found, and `Scale` follows.
const SCALED_WITH_UI: [Pass; 10] = with_last(Pass::WITH_UI, Pass::ScaleUi);
const SCALED_FINDING_HUD: [Pass; 15] = appended(Pass::FINDING_HUD, Pass::Scale);
const SCALED_FINDING_HUD_CLEARED: [Pass; 14] = appended(FINDING_HUD_CLEARED, Pass::Scale);

const fn with_last<const N: usize>(mut passes: [Pass; N], last: Pass) -> [Pass; N] {
    passes[N - 1] = last;
    passes
}

const fn appended<const N: usize, const M: usize>(passes: [Pass; N], last: Pass) -> [Pass; M] {
    assert!(M == N + 1, "one pass longer");
    let mut out = [last; M];
    let mut i = 0;
    while i < N {
        out[i] = passes[i];
        i += 1;
    }
    out
}

impl Schedule {
    /// What to encode for `count` phases, given whether this frame has a UI
    /// layer and whether the phases are scaled to a larger output, and the
    /// state after it: this frame's inputs are kept.
    pub fn generate(&mut self, count: usize, ui: bool, scaled: bool) -> Result<Generate, Refusal> {
        if count == 0 || count > MOST_PHASES {
            return Err(Refusal::Mismatch);
        }
        // The planes stay empty after their first emptying: no Clear after.
        // The HUD finder's counts are emptied when they do not follow on;
        // before the planes' first emptying they never do.
        let passes: Option<&'static [Pass]> = self.has_previous.then(|| {
            let (with_ui, finding, finding_cleared): Lists = if scaled {
                (
                    &SCALED_WITH_UI,
                    &SCALED_FINDING_HUD,
                    &SCALED_FINDING_HUD_CLEARED,
                )
            } else {
                (&Pass::WITH_UI, &Pass::FINDING_HUD, &FINDING_HUD_CLEARED)
            };
            match (ui, self.cleared) {
                (true, false) => with_ui,
                (true, true) => &with_ui[1..],
                (false, false) => finding,
                (false, true) if self.hud_follows => &finding_cleared[1..],
                (false, true) => finding_cleared,
            }
        });
        let ran = passes.is_some();
        let finds_hud = ran && !ui;
        let chained = ran && self.follows;
        let ui_step = if ran && ui && self.laid_ui {
            UiStep::Follows
        } else {
            UiStep::Afresh
        };
        self.laid_ui = ran && ui;
        // The finder starts afresh (HudClear) unless it follows on.
        let before = if self.hud_follows { self.hud_frames } else { 0 };
        self.hud_frames = if finds_hud { before.wrapping_add(1) } else { 0 };
        let again = passes.map(|p| &p[p.iter().take_while(|pass| pass.once_a_frame()).count()..]);
        self.cleared |= ran;
        self.made = if ran { count } else { 0 };
        self.follows = self.has_previous;
        self.has_previous = true;
        self.hud_follows = finds_hud;
        Ok(Generate {
            passes,
            chained,
            finds_hud,
            hud_turn: if finds_hud { before % 2 } else { 0 },
            ui_step,
            again,
        })
    }

    /// Whether the last generate made phase `phase` (from 0).
    pub fn check_phase(&self, phase: usize) -> Result<(), Refusal> {
        if phase < self.made {
            Ok(())
        } else {
            Err(Refusal::Mismatch)
        }
    }

    /// Forgets the previous real frame and the phases made from it
    /// (`DLSSG.Reset`, or a frame handed to MetalFX): the next generate
    /// starts over.
    pub fn reset(&mut self) {
        self.has_previous = false;
        self.made = 0;
        self.hud_follows = false;
        self.laid_ui = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Pass::*;

    #[test]
    fn the_first_frame_is_only_kept() {
        let mut s = Schedule::default();
        assert_eq!(
            s.generate(3, false, false),
            Ok(Generate {
                passes: None,
                chained: false,
                finds_hud: false,
                hud_turn: 0,
                ui_step: UiStep::Afresh,
                again: None
            })
        );
        assert_eq!(s.check_phase(0), Err(Refusal::Mismatch));
    }

    #[test]
    fn the_second_frame_clears_once_then_never() {
        let mut s = Schedule::default();
        s.generate(3, false, false).unwrap();
        assert_eq!(
            s.generate(3, false, false).unwrap().passes,
            Some(
                &[
                    HudClear,
                    HudLook,
                    HudEvidence,
                    HudNear,
                    HudMask,
                    Clear,
                    NearRows,
                    InvertDepth,
                    InvertIndex,
                    SplatDepth,
                    SplatIndex,
                    Footprint,
                    Resolve,
                    Fill
                ][..]
            )
        );
        assert_eq!(
            s.generate(3, false, false).unwrap().passes,
            Some(
                &[
                    HudLook,
                    HudEvidence,
                    HudNear,
                    HudMask,
                    NearRows,
                    InvertDepth,
                    InvertIndex,
                    SplatDepth,
                    SplatIndex,
                    Footprint,
                    Resolve,
                    Fill
                ][..]
            )
        );
    }

    #[test]
    fn the_ui_follows_on_from_a_generate_that_laid_one() {
        fn follows(s: &mut Schedule, ui: &[bool]) -> Vec<bool> {
            ui.iter()
                .map(|&ui| s.generate(3, ui, false).unwrap().ui_step == UiStep::Follows)
                .collect()
        }
        let mut s = Schedule::default();
        // Nothing to generate from, then the first UI laid, then one that
        // follows it.
        assert_eq!(follows(&mut s, &[true, true, true]), [false, false, true]);
        // A frame without one breaks it.
        assert_eq!(follows(&mut s, &[false, true, true]), [false, false, true]);
        // So does a reset, which makes nothing on the next frame.
        s.reset();
        assert_eq!(follows(&mut s, &[true, true, true]), [false, false, true]);
    }

    #[test]
    fn the_hud_turn_alternates_from_the_finder_s_fresh_start() {
        fn turns(s: &mut Schedule, ui: &[bool]) -> Vec<u32> {
            ui.iter()
                .map(|&ui| s.generate(3, ui, false).unwrap().hud_turn)
                .collect()
        }
        let mut s = Schedule::default();
        // Nothing to generate from, then three frames of the finder.
        assert_eq!(turns(&mut s, &[false, false, false, false]), [0, 0, 1, 0]);
        // A frame with a UI layer: the finder starts afresh after it.
        assert_eq!(turns(&mut s, &[true, false, false]), [0, 0, 1]);
        s.reset();
        assert_eq!(turns(&mut s, &[false, false, false]), [0, 0, 1]);
    }

    #[test]
    fn the_hud_is_found_only_without_a_ui_layer() {
        let mut s = Schedule::default();
        s.generate(3, true, false).unwrap();
        let with = s.generate(3, true, false).unwrap();
        assert!(!with.finds_hud);
        assert!(!with.passes.unwrap().contains(&HudEvidence));
        let without = s.generate(3, false, false).unwrap();
        assert!(without.finds_hud);
        assert!(without.passes.unwrap().starts_with(&[
            HudClear,
            HudLook,
            HudEvidence,
            HudNear,
            HudMask
        ]));
    }

    fn clears_hud(g: Generate) -> bool {
        g.passes.is_some_and(|p| p.contains(&HudClear))
    }

    #[test]
    fn the_hud_finder_starts_empty_after_a_break() {
        let mut s = Schedule::default();
        let mut clear = |ui| clears_hud(s.generate(3, ui, false).unwrap());
        // Its first generate, then it follows on.
        assert_eq!(
            [clear(false), clear(false), clear(false)],
            [false, true, false]
        );
        // Frames with a UI layer leave its counts behind: empty again after.
        assert_eq!(
            [clear(true), clear(false), clear(false)],
            [false, true, false]
        );
        s.reset();
        // After a reset: the frame only kept, then empty once.
        let mut clear = |ui| clears_hud(s.generate(3, ui, false).unwrap());
        assert_eq!(
            [clear(false), clear(false), clear(false)],
            [false, true, false]
        );
    }

    #[test]
    fn a_ui_layer_adds_the_composite() {
        let mut s = Schedule::default();
        s.generate(2, true, false).unwrap();
        assert_eq!(
            s.generate(2, true, false).unwrap().passes,
            Some(
                &[
                    Clear,
                    NearRows,
                    InvertDepth,
                    InvertIndex,
                    SplatDepth,
                    SplatIndex,
                    Footprint,
                    Resolve,
                    Fill,
                    Composite
                ][..]
            )
        );
        assert_eq!(
            s.generate(2, true, false).unwrap().passes,
            Some(
                &[
                    NearRows,
                    InvertDepth,
                    InvertIndex,
                    SplatDepth,
                    SplatIndex,
                    Footprint,
                    Resolve,
                    Fill,
                    Composite
                ][..]
            )
        );
    }

    #[test]
    fn a_larger_output_scales_the_phases_last_laying_any_ui_there() {
        let mut s = Schedule::default();
        s.generate(3, false, true).unwrap();
        // The HUD found is laid at the colour's size, then all is scaled.
        let first = s.generate(3, false, true).unwrap().passes.unwrap();
        assert_eq!(first, [&Pass::FINDING_HUD[..], &[Scale]].concat());
        assert_eq!(
            s.generate(3, false, true).unwrap().passes,
            Some(&[&FINDING_HUD_CLEARED[1..], &[Scale]].concat()[..])
        );
        // A UI layer is laid at the output's size, in place of the composite.
        let with_ui = s.generate(3, true, true).unwrap().passes.unwrap();
        let (last, made) = with_ui.split_last().unwrap();
        assert_eq!(
            (made, *last),
            (&Pass::WITH_UI[1..Pass::WITH_UI.len() - 1], ScaleUi)
        );
        // The HUD finder starts over after a frame with a UI layer.
        assert_eq!(
            s.generate(3, false, true).unwrap().passes,
            Some(&[&FINDING_HUD_CLEARED[..], &[Scale]].concat()[..])
        );
    }

    #[test]
    fn phases_made_can_be_copied_out() {
        let mut s = Schedule::default();
        s.generate(2, false, false).unwrap();
        s.generate(2, false, false).unwrap();
        assert_eq!(s.check_phase(0), Ok(()));
        assert_eq!(s.check_phase(1), Ok(()));
        assert_eq!(s.check_phase(2), Err(Refusal::Mismatch));
        s.generate(3, false, false).unwrap();
        assert_eq!(s.check_phase(2), Ok(()));
    }

    #[test]
    fn a_refills_fourth_phase_runs_the_phase_passes_again_not_the_frames() {
        // Every pass that makes a phase; a UI layer adds the composite.
        let made = [SplatDepth, SplatIndex, Footprint, Resolve, Fill];
        let with_ui = [SplatDepth, SplatIndex, Footprint, Resolve, Fill, Composite];
        let mut s = Schedule::default();
        s.generate(4, false, false).unwrap();
        // The planes' emptying, the HUD finder and the chain run once, in the
        // first run.
        let first = s.generate(4, false, false).unwrap();
        assert_eq!(first.passes, Some(&Pass::FINDING_HUD[..]));
        assert_eq!(first.again, Some(&made[..]));
        assert_eq!(s.check_phase(3), Ok(()));
        let follows = s.generate(4, false, false).unwrap();
        assert_eq!(follows.passes.map(|p| p[0]), Some(HudLook));
        assert_eq!(follows.again, Some(&made[..]));
        // Scaled, the second run scales its phase too.
        let scaled = s.generate(4, false, true).unwrap();
        assert_eq!(scaled.again, Some(&[&made[..], &[Scale]].concat()[..]));
        // With a UI layer there is no HUD finder; the UI is laid in each run.
        assert_eq!(
            s.generate(4, true, false).unwrap().again,
            Some(&with_ui[..])
        );
        let ui_scaled = s.generate(4, true, true).unwrap().again;
        assert_eq!(ui_scaled, Some(&[&made[..], &[ScaleUi]].concat()[..]));
        assert_eq!(Generate::runs(4).collect::<Vec<_>>(), [(0, 3), (3, 1)]);
        assert_eq!(Generate::runs(3).collect::<Vec<_>>(), [(0, 3)]);
        assert_eq!(Generate::runs(2).collect::<Vec<_>>(), [(0, 2)]);
    }

    #[test]
    fn only_the_planes_emptying_the_hud_finder_the_miss_rows_and_the_chain_are_once_a_frame() {
        let once: Vec<_> = Pass::ALL.into_iter().filter(|p| p.once_a_frame()).collect();
        assert_eq!(
            once,
            [
                HudClear,
                HudLook,
                HudEvidence,
                HudNear,
                HudMask,
                Clear,
                NearRows,
                InvertDepth,
                InvertIndex
            ]
        );
    }

    #[test]
    fn counts_outside_one_to_four_are_refused() {
        let mut s = Schedule::default();
        assert_eq!(s.generate(0, false, false), Err(Refusal::Mismatch));
        assert_eq!(s.generate(5, false, false), Err(Refusal::Mismatch));
        // A refused call keeps nothing.
        assert_eq!(
            s.generate(1, false, false),
            Ok(Generate {
                passes: None,
                chained: false,
                finds_hud: false,
                hud_turn: 0,
                ui_step: UiStep::Afresh,
                again: None
            })
        );
        assert_eq!(
            s.generate(1, false, false)
                .unwrap()
                .passes
                .map(<[Pass]>::len),
            Some(Pass::FINDING_HUD.len())
        );
    }

    #[test]
    fn a_reset_starts_over_without_clearing_again() {
        let mut s = Schedule::default();
        s.generate(3, false, false).unwrap();
        s.generate(3, false, false).unwrap();
        s.reset();
        assert_eq!(s.check_phase(0), Err(Refusal::Mismatch));
        assert_eq!(
            s.generate(3, false, false),
            Ok(Generate {
                passes: None,
                chained: false,
                finds_hud: false,
                hud_turn: 0,
                ui_step: UiStep::Afresh,
                again: None
            })
        );
        assert_eq!(
            s.generate(3, false, false).unwrap().passes,
            Some(&FINDING_HUD_CLEARED[..])
        );
    }

    #[test]
    fn second_order_waits_for_two_kept_frames_in_a_run() {
        let mut s = Schedule::default();
        let mut step = || s.generate(3, false, false).unwrap().prev_step();
        // The first frame is only kept; the second's kept frame has none
        // before it; from the third on, equal steps.
        assert_eq!([step(), step(), step(), step()], [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn a_reset_starts_the_run_over() {
        let mut s = Schedule::default();
        for _ in 0..3 {
            s.generate(3, false, false).unwrap();
        }
        s.reset();
        // The first frame after the reset is only kept, the next generates
        // on first order (its kept frame's vectors cross the cut), then
        // second order again.
        let chained: Vec<_> = (0..3)
            .map(|_| s.generate(3, false, false).unwrap().chained)
            .collect();
        assert_eq!(chained, [false, false, true]);
    }
}

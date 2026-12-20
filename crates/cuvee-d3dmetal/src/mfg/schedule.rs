//! What each generate encodes, from what the generator holds.

use super::{MAX_PHASES, Pass, Refusal};

/// What one generate encodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Generate {
    /// The kernels to run, in order. None when there is no previous real
    /// frame to generate from: this frame's inputs are only kept.
    pub passes: Option<&'static [Pass]>,
    /// Whether the kept frame came after another of the same run, so that
    /// its vectors point at a real frame: the kernels may curve its samples
    /// through that one. Not after a reset, whose first frame's vectors
    /// point across the cut.
    pub chained: bool,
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
}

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
}

/// `Pass::FRAME` for an output larger than the colour: the phases are
/// scaled to it last, with the UI laid over them there when there is one.
const SCALED: [Pass; 8] = scaled(Pass::Scale);
const SCALED_UI: [Pass; 8] = scaled(Pass::ScaleUi);

const fn scaled(last: Pass) -> [Pass; 8] {
    let mut passes = Pass::FRAME;
    passes[passes.len() - 1] = last;
    passes
}

impl Schedule {
    /// What to encode for `count` phases, given whether this frame has a UI
    /// layer and whether the phases are scaled to a larger output, and the
    /// state after it: this frame's inputs are kept.
    pub fn generate(&mut self, count: usize, ui: bool, scaled: bool) -> Result<Generate, Refusal> {
        if count == 0 || count > MAX_PHASES {
            return Err(Refusal::Mismatch);
        }
        let passes = self.has_previous.then(|| {
            let first = usize::from(self.cleared);
            let frame: &'static [Pass] = match (scaled, ui) {
                (false, true) => &Pass::FRAME,
                (false, false) => &Pass::FRAME[..Pass::FRAME.len() - 1],
                (true, false) => &SCALED,
                (true, true) => &SCALED_UI,
            };
            &frame[first..]
        });
        let chained = passes.is_some() && self.follows;
        self.cleared |= passes.is_some();
        self.made = if passes.is_some() { count } else { 0 };
        self.follows = self.has_previous;
        self.has_previous = true;
        Ok(Generate { passes, chained })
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
                chained: false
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
                    Clear,
                    InvertDepth,
                    InvertIndex,
                    SplatDepth,
                    SplatIndex,
                    Resolve,
                    Fill
                ][..]
            )
        );
        assert_eq!(
            s.generate(3, false, false).unwrap().passes,
            Some(
                &[
                    InvertDepth,
                    InvertIndex,
                    SplatDepth,
                    SplatIndex,
                    Resolve,
                    Fill
                ][..]
            )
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
                    InvertDepth,
                    InvertIndex,
                    SplatDepth,
                    SplatIndex,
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
                    InvertDepth,
                    InvertIndex,
                    SplatDepth,
                    SplatIndex,
                    Resolve,
                    Fill,
                    Composite
                ][..]
            )
        );
    }

    #[test]
    fn a_larger_output_scales_the_phases_last_laying_any_ui_there() {
        let made = [
            InvertDepth,
            InvertIndex,
            SplatDepth,
            SplatIndex,
            Resolve,
            Fill,
        ];
        let mut s = Schedule::default();
        s.generate(3, false, true).unwrap();
        let first = s.generate(3, false, true).unwrap().passes.unwrap();
        assert_eq!(first[0], Clear);
        assert_eq!(first[1..], [&made[..], &[Scale]].concat()[..]);
        assert_eq!(
            s.generate(3, false, true).unwrap().passes,
            Some(&[&made[..], &[Scale]].concat()[..])
        );
        assert_eq!(
            s.generate(3, true, true).unwrap().passes,
            Some(&[&made[..], &[ScaleUi]].concat()[..])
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
    fn counts_outside_one_to_three_are_refused() {
        let mut s = Schedule::default();
        assert_eq!(s.generate(0, false, false), Err(Refusal::Mismatch));
        assert_eq!(s.generate(4, false, false), Err(Refusal::Mismatch));
        // A refused call keeps nothing.
        assert_eq!(
            s.generate(1, false, false),
            Ok(Generate {
                passes: None,
                chained: false
            })
        );
        assert_eq!(
            s.generate(1, false, false)
                .unwrap()
                .passes
                .map(<[Pass]>::len),
            Some(7)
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
                chained: false
            })
        );
        assert_eq!(
            s.generate(3, false, false).unwrap().passes,
            Some(
                &[
                    InvertDepth,
                    InvertIndex,
                    SplatDepth,
                    SplatIndex,
                    Resolve,
                    Fill
                ][..]
            )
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

//! What each generate encodes, from what the generator holds.

use super::{MAX_PHASES, Pass, Refusal};

/// What one generate encodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Generate {
    /// The kernels to run, in order. None when there is no previous real
    /// frame to generate from: this frame's inputs are only kept.
    pub passes: Option<&'static [Pass]>,
}

/// The generator's state between calls.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schedule {
    /// Whether the previous real frame's inputs are kept.
    has_previous: bool,
    /// Whether the depth and index planes have been emptied once.
    cleared: bool,
    /// Phases the last generate made; 0 when it made none.
    made: usize,
}

impl Schedule {
    /// What to encode for `count` phases, given whether this frame has a UI
    /// layer, and the state after it: this frame's inputs are kept.
    pub fn generate(&mut self, count: usize, ui: bool) -> Result<Generate, Refusal> {
        if count == 0 || count > MAX_PHASES {
            return Err(Refusal::Mismatch);
        }
        let passes = self.has_previous.then(|| {
            let first = usize::from(self.cleared);
            let last = if ui {
                Pass::FRAME.len()
            } else {
                Pass::FRAME.len() - 1
            };
            &Pass::FRAME[first..last]
        });
        self.cleared |= passes.is_some();
        self.made = if passes.is_some() { count } else { 0 };
        self.has_previous = true;
        Ok(Generate { passes })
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
        assert_eq!(s.generate(3, false), Ok(Generate { passes: None }));
        assert_eq!(s.check_phase(0), Err(Refusal::Mismatch));
    }

    #[test]
    fn the_second_frame_clears_once_then_never() {
        let mut s = Schedule::default();
        s.generate(3, false).unwrap();
        assert_eq!(
            s.generate(3, false).unwrap().passes,
            Some(&[Clear, SplatDepth, SplatIndex, Resolve, Fill][..])
        );
        assert_eq!(
            s.generate(3, false).unwrap().passes,
            Some(&[SplatDepth, SplatIndex, Resolve, Fill][..])
        );
    }

    #[test]
    fn a_ui_layer_adds_the_composite() {
        let mut s = Schedule::default();
        s.generate(2, true).unwrap();
        assert_eq!(
            s.generate(2, true).unwrap().passes,
            Some(&[Clear, SplatDepth, SplatIndex, Resolve, Fill, Composite][..])
        );
        assert_eq!(
            s.generate(2, true).unwrap().passes,
            Some(&[SplatDepth, SplatIndex, Resolve, Fill, Composite][..])
        );
    }

    #[test]
    fn phases_made_can_be_copied_out() {
        let mut s = Schedule::default();
        s.generate(2, false).unwrap();
        s.generate(2, false).unwrap();
        assert_eq!(s.check_phase(0), Ok(()));
        assert_eq!(s.check_phase(1), Ok(()));
        assert_eq!(s.check_phase(2), Err(Refusal::Mismatch));
        s.generate(3, false).unwrap();
        assert_eq!(s.check_phase(2), Ok(()));
    }

    #[test]
    fn counts_outside_one_to_three_are_refused() {
        let mut s = Schedule::default();
        assert_eq!(s.generate(0, false), Err(Refusal::Mismatch));
        assert_eq!(s.generate(4, false), Err(Refusal::Mismatch));
        // A refused call keeps nothing.
        assert_eq!(s.generate(1, false), Ok(Generate { passes: None }));
        assert_eq!(
            s.generate(1, false).unwrap().passes.map(<[Pass]>::len),
            Some(5)
        );
    }

    #[test]
    fn a_reset_starts_over_without_clearing_again() {
        let mut s = Schedule::default();
        s.generate(3, false).unwrap();
        s.generate(3, false).unwrap();
        s.reset();
        assert_eq!(s.check_phase(0), Err(Refusal::Mismatch));
        assert_eq!(s.generate(3, false), Ok(Generate { passes: None }));
        assert_eq!(
            s.generate(3, false).unwrap().passes,
            Some(&[SplatDepth, SplatIndex, Resolve, Fill][..])
        );
    }
}

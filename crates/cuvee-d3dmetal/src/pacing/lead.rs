//! How far ahead of its slot a frame's copy-out starts: long enough for
//! the copy and its present to end before the slot's vblank, never so long
//! that they end before the vblank a refresh earlier. With the layer's
//! vsync on a copy-out flips at the first vblank after it ends, so one
//! ending between the two flips at its slot, every time.
//!
//! The lead is measured: the slowest of the last copy-outs (their 99th
//! percentile, start to the GPU's end) plus a margin, held under a refresh.
//! A fixed share of a refresh fits one display and one GPU load only:
//! half a refresh is 3.5 ms at 144 Hz but 2.1 ms at 240, and a copy behind
//! the game's own GPU work can take longer. Until enough copy-outs are
//! measured the lead is half a refresh.

#[cfg(test)]
mod tests;

use std::collections::VecDeque;

/// The lead until it is measured, in refreshes: half of one, the middle of
/// the refresh before the slot, as far from both vblanks as can be.
pub const FIRST_LEAD: f64 = 0.5;

/// Added to the slowest copy-out, in seconds: the presenter waking late
/// (at most 0.13 ms measured), Core Animation taking the drawable to the
/// display after the GPU ends, and the refresh grid's phase, which is a
/// shown time.
pub const MARGIN: f64 = 0.001;

/// Copy-outs measured: the last this many.
pub const SAMPLES: usize = 256;

/// Copy-outs measured before the lead follows them: under this, the 99th
/// percentile is the slowest of too few.
pub const FEWEST: usize = 32;

/// The share of copy-outs the lead covers: all but one in a hundred.
pub const COVERED: f64 = 0.99;

/// The copy-outs of one layer, and the lead they need.
#[derive(Clone, Debug, Default)]
pub struct Lead {
    took: VecDeque<f64>,
    /// The 99th percentile of `took`, kept as each copy-out is measured;
    /// None while fewer than [`FEWEST`].
    slowest: Option<f64>,
}

impl Lead {
    /// A copy-out took `seconds`, from its start to the GPU's end. A time
    /// below 0 or not finite is no measurement.
    pub fn copied(&mut self, seconds: f64) {
        if !(seconds.is_finite() && seconds >= 0.0) {
            return;
        }
        self.took.push_back(seconds);
        if self.took.len() > SAMPLES {
            self.took.pop_front();
        }
        self.slowest = (self.took.len() >= FEWEST).then(|| {
            let mut sorted: Vec<f64> = self.took.iter().copied().collect();
            sorted.sort_by(f64::total_cmp);
            let rank = (COVERED * sorted.len() as f64).ceil() as usize;
            sorted[rank.clamp(1, sorted.len()) - 1]
        });
    }

    /// The 99th percentile copy-out, None while too few are measured.
    pub fn slowest(&self) -> Option<f64> {
        self.slowest
    }

    /// How far before its slot a copy-out starts, with refreshes of
    /// `refresh` seconds: half a refresh until measured, then the slowest
    /// copy-out and the margin, at most [`most`].
    pub fn ahead(&self, refresh: f64) -> f64 {
        match self.slowest {
            None => FIRST_LEAD * refresh,
            Some(slowest) => (slowest + MARGIN).min(most(refresh)),
        }
    }

    /// Whether the copy-outs need more than the most a lead may be: some
    /// then miss their vblank, whatever the lead.
    pub fn short(&self, refresh: f64) -> bool {
        self.slowest
            .is_some_and(|slowest| slowest + MARGIN > most(refresh))
    }
}

/// The longest lead: a refresh less the margin, so a copy-out never starts
/// before the vblank a refresh ahead of its slot (it would flip there,
/// early); never under half a refresh, on a display too fast for the
/// margin.
pub fn most(refresh: f64) -> f64 {
    (refresh - MARGIN).max(FIRST_LEAD * refresh)
}

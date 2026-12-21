//! Draining Core Animation's queue. A frame is shown one refresh after its
//! slot when Core Animation has nothing queued: its own pipeline. A window
//! server stall (no flip for a refresh or two, about once a second in the
//! owner's runs) puts the display behind the slots, and since every slot
//! holds a frame the queue never shrinks again: Core Animation's drawables
//! fill and frames reach the screen up to 3 refreshes later.
//!
//! The presenter tells the drain when each scheduled frame reached the
//! screen. A frame that lands refreshes later than [`Drain::floor`] and
//! the spare (below) allow starts a round of as many drains. Each drains one batch: the generator
//! retimes its generated frames to split the gap one fewer ways (at 4x,
//! thirds instead of quarters) and its last generated frame is not shown.
//! The batch then leaves one slot empty, Core Animation shows its queued
//! frame there, and the display catches up a refresh with no repeat and no
//! motion skipped. The round's drains go to batches in a row, right after
//! the stall; the next round starts only once a frame placed after the
//! round's last drop has been shown, so frames seen late during a round,
//! a second stall's included, never add drains to it.
//!
//! The schedule leaves slots empty too, when the game misses a refresh;
//! Core Animation shows a queued frame there just as at a drain's. Each
//! such slot after the frame read takes a drain off what the round owes,
//! or a drain would find the queue empty and show a repeat.
//!
//! So the drain keeps [`SPARE`] frame queued past Core Animation's own
//! ([`Depth::Spare`]): an empty slot of the game's then shows that frame,
//! not a repeat. A frame read with the spare used up starts a round of one
//! refill: the generator splits a batch's gap one more way (at 4x, fifths),
//! Cuvee presents the extra frame itself on the slot of the frame before
//! it, and Core Animation, given two frames for one refresh, queues one
//! more: the spare is back with no repeat and no motion skipped, the
//! batch's real frame on its own slot. A round is a drain's
//! or a refill's, never both, and frames read during either start nothing.
//! [`Depth::Full`] drains to Core Animation alone and never refills: the
//! least latency, each empty slot of the game's shown as a repeat.
//! [`DRAIN_ENV`] picks the depth.
//!
//! [`Spacing`] says whether a round's drains go to batches in a row (the
//! catch-up done soonest) or with a batch at normal speed between them
//! (softer to the eye, a batch slower); [`SPACING_ENV`] picks it.
//!
//! The floor starts at Core Animation's one refresh. A drain whose empty
//! slot leaves the frames either side of it as late as each other drained
//! nothing: the slot showed the frame before it again. Two such in a row
//! mean Core Animation takes longer here, and the floor rises a refresh.
//! One alone could be a stall of a refresh between those two frames.

use std::cmp::Ordering;

#[cfg(test)]
mod tests;

/// Refreshes from a frame's slot to the screen with nothing queued in Core
/// Animation: presented before its slot's vblank, shown at the next (copy
/// to shown 8.6 ms at 144 Hz, runs 044818 and 145049).
pub const FLOOR: u32 = 1;
/// The most the floor rises: Core Animation's 3 drawables past its own
/// refresh, the deepest its queue goes.
pub const MOST_FLOOR: u32 = 4;
/// Drains in a row whose empty slot showed a repeat, after which the floor
/// rises.
pub const MISSES: u32 = 2;
/// Frames kept queued past Core Animation's own with [`Depth::Spare`]: one
/// covers an empty slot of the game's, the most seen between two stalls
/// in the owner's runs (044818, 145049: +63 repeats a minute drained to
/// Core Animation alone, +36 with one frame kept and no refill).
pub const SPARE: u32 = 1;
/// The environment variable that picks the [`Depth`]: `spare` or `full`,
/// the spare when absent.
pub const DRAIN_ENV: &str = "CUVEE_MFG_DRAIN";
/// The environment variable that picks the [`Spacing`]: `in-a-row` or
/// `spaced`, in a row when absent.
pub const SPACING_ENV: &str = "CUVEE_MFG_DRAIN_SPACING";

/// How deep the drain leaves Core Animation's queue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Depth {
    /// [`SPARE`] frame past Core Animation's own, refilled when the game
    /// uses it up.
    #[default]
    Spare,
    /// Core Animation's own alone, never refilled.
    Full,
}

impl Depth {
    /// The depth a [`DRAIN_ENV`] value names: the spare when there is
    /// none, None for a value that names none.
    pub fn from_setting(value: Option<&str>) -> Option<Self> {
        match value {
            None | Some("spare") => Some(Self::Spare),
            Some("full") => Some(Self::Full),
            Some(_) => None,
        }
    }

    /// Frames kept queued past Core Animation's own.
    fn spare(self) -> u32 {
        match self {
            Self::Spare => SPARE,
            Self::Full => 0,
        }
    }
}

/// What the generator is asked to do with its next batch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ask {
    /// Nothing: split its gap as always.
    #[default]
    Nothing,
    /// Split it one fewer way and drop its last generated frame.
    Drain,
    /// Split it one more way and show the extra frame.
    Refill,
}

/// How a round's drains are spread over the batches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Spacing {
    /// Batches in a row, right after the stall.
    #[default]
    InARow,
    /// A batch at normal speed between two drained ones.
    Spaced,
}

impl Spacing {
    /// The spacing a [`SPACING_ENV`] value names: in a row when there is
    /// none, None for a value that names none.
    pub fn from_setting(value: Option<&str>) -> Option<Self> {
        match value {
            None | Some("in-a-row") => Some(Self::InARow),
            Some("spaced") => Some(Self::Spaced),
            Some(_) => None,
        }
    }

    /// Batches left at normal speed after each drained one.
    fn rest(self) -> u32 {
        match self {
            Self::InARow => 0,
            Self::Spaced => 1,
        }
    }
}

/// Empty slots of the schedule's own remembered, to set against the next
/// frame read: a few batches' worth.
const MOST_GAPS: usize = 16;

/// An empty slot a drain left: the slots of the frames placed either side,
/// and how late the one before was shown.
#[derive(Clone, Copy, Debug)]
struct Hole {
    before: f64,
    after: f64,
    late_before: Option<f64>,
}

/// The drain of one swap chain.
#[derive(Clone, Debug)]
pub struct Drain {
    depth: Depth,
    spacing: Spacing,
    /// Batches still to begin before the next can be drained.
    rest: u32,
    floor: u32,
    /// How late, in refreshes past its slot, the last frame read was.
    late: f64,
    /// What this round's batches are asked: drains or a refill.
    kind: Ask,
    /// Batches this round still owes.
    owed: u32,
    /// The generator was asked for its next batch, and has not answered
    /// yet.
    told: bool,
    /// A round is under way: batches owed or taken, and no frame placed
    /// after its mark shown yet.
    round: bool,
    /// Batches taken whose frame is not dropped or placed yet.
    pending: u32,
    /// The round's mark: the slot of the last frame placed before its
    /// latest drop, or of its extra frame. The round ends once a frame
    /// placed after it is shown.
    mark: Option<f64>,
    /// Empty slots whose frames are not both shown yet, oldest first.
    holes: Vec<Hole>,
    /// The slot of the frame read that began the round.
    read: f64,
    /// Empty slots the schedule left of its own, by the slot after them,
    /// and how many, oldest first.
    gaps: std::collections::VecDeque<(f64, u32)>,
    /// Drains in a row whose empty slot showed a repeat.
    missed: u32,
    drains: u64,
    refills: u64,
    rises: u32,
}

impl Default for Drain {
    fn default() -> Self {
        Self {
            depth: Depth::default(),
            spacing: Spacing::default(),
            rest: 0,
            floor: FLOOR,
            late: 0.0,
            kind: Ask::Nothing,
            owed: 0,
            told: false,
            round: false,
            pending: 0,
            mark: None,
            holes: Vec::new(),
            read: f64::MIN,
            gaps: std::collections::VecDeque::new(),
            missed: 0,
            drains: 0,
            refills: 0,
            rises: 0,
        }
    }
}

impl Drain {
    /// A scheduled frame of slot `slot` reached the screen at `presented`,
    /// on a display refreshing every `refresh` seconds.
    pub fn reached(&mut self, slot: f64, presented: f64, refresh: f64) {
        if presented <= 0.0 || refresh <= 0.0 {
            return;
        }
        let late = refreshes(slot, presented, refresh);
        self.judge(slot, late, refresh);
        let after_mark = self.owed == 0
            && self.pending == 0
            && self
                .mark
                .is_some_and(|mark| refreshes(mark, slot, refresh) > 0.0);
        if after_mark {
            self.mark = None;
            self.round = false;
        }
        self.late = late;
        if !self.round {
            self.start(slot, late, refresh);
        }
    }

    /// Starts a round from the frame of `slot`, shown `late` refreshes past
    /// it: drains for each refresh deeper than the floor and the spare, a
    /// refill for a spare used up. The empty slots placed after this frame
    /// have drained it further already.
    fn start(&mut self, slot: f64, late: f64, refresh: f64) {
        self.gaps
            .retain(|&(after, _)| refreshes(slot, after, refresh) > 0.0);
        let gaps: u32 = self.gaps.iter().map(|&(_, n)| n).sum();
        let target = f64::from(self.floor + self.depth.spare());
        let depth = late - f64::from(gaps);
        // Whole refreshes, at most Core Animation's queue.
        let over = (depth - target).clamp(0.0, f64::from(MOST_FLOOR)) as u32;
        let under = (target - depth).clamp(0.0, f64::from(self.depth.spare())) as u32;
        // At the target, a refill of none: nothing is owed.
        (self.kind, self.owed) = if over > 0 {
            (Ask::Drain, over)
        } else {
            (Ask::Refill, under)
        };
        self.read = slot;
        self.round = self.owed > 0;
    }

    /// The schedule left `empty` slots of its own before the frame placed
    /// at `after`.
    pub fn gap(&mut self, after: f64, empty: u32) {
        if self.gaps.len() == MOST_GAPS {
            self.gaps.pop_front();
        }
        self.gaps.push_back((after, empty));
        // A refill's round leaves the queue shallower still: the next round
        // reads it.
        if !self.round || self.kind != Ask::Drain || after <= self.read {
            return;
        }
        self.owed = self.owed.saturating_sub(empty);
        // Nothing drained or awaited: the round is over.
        if self.owed == 0 && self.pending == 0 && self.mark.is_none() {
            self.round = false;
        }
    }

    /// Reads the frame of `slot`, shown `late` refreshes past it, for the
    /// empty slots it borders.
    fn judge(&mut self, slot: f64, late: f64, refresh: f64) {
        let mut i = 0;
        while let Some(hole) = self.holes.get_mut(i) {
            if refreshes(hole.before, slot, refresh) == 0.0 {
                hole.late_before = Some(late);
            }
            match refreshes(hole.after, slot, refresh).partial_cmp(&0.0) {
                Some(Ordering::Equal) => {}
                // Its frame after was never seen shown: the hole is left.
                Some(Ordering::Greater) => {
                    self.holes.remove(i);
                    continue;
                }
                Some(Ordering::Less) | None => {
                    i += 1;
                    continue;
                }
            }
            // Exactly as late: the empty slot repeated the frame before. A
            // stall of two refreshes or more between them leaves this one
            // later, and is no miss.
            let repeat = hole.late_before == Some(late);
            self.holes.remove(i);
            if !repeat {
                self.missed = 0;
                continue;
            }
            self.missed += 1;
            if self.missed >= MISSES && self.floor < MOST_FLOOR {
                self.floor += 1;
                self.rises += 1;
                self.missed = 0;
            }
        }
    }

    /// What the next batch that can be asked should be.
    pub fn wants(&self) -> Ask {
        if self.owed > 0 && self.rest == 0 {
            self.kind
        } else {
            Ask::Nothing
        }
    }

    pub fn set_depth(&mut self, depth: Depth) {
        self.depth = depth;
    }

    pub fn set_spacing(&mut self, spacing: Spacing) {
        self.spacing = spacing;
    }

    /// A batch began.
    pub fn batch(&mut self) {
        self.rest = self.rest.saturating_sub(1);
    }

    /// What to set the generator's ask for its next batch to: raised to
    /// the round's kind once for each batch owed, until the generator
    /// answers ([`Self::taken`], [`Self::refused`], [`Self::cancelled`]);
    /// lowered to [`Ask::Nothing`] when the batch asked for is no longer
    /// owed; None leaves it.
    pub fn signal(&mut self) -> Option<Ask> {
        match (self.wants(), self.told) {
            (Ask::Nothing, true) => {
                self.told = false;
                Some(Ask::Nothing)
            }
            (Ask::Nothing, false) | (_, true) => None,
            (ask, false) => {
                self.told = true;
                Some(ask)
            }
        }
    }

    /// The batch asked for cannot be (too few frames, its frame to drop
    /// already presented, or no room for an extra frame): the next is
    /// asked again.
    pub fn refused(&mut self) {
        self.told = false;
    }

    /// A batch was retimed as `ask`ed. When that is what this round asks,
    /// one fewer is owed and its drop or extra frame is awaited. A batch
    /// retimed another way is none of the round's (its ask was a round's
    /// before this one, or a layer's drawn on before): counted, the round
    /// would wait for a drop or an extra frame that never comes, and
    /// nothing would be drained or refilled after it.
    pub fn taken(&mut self, ask: Ask) {
        if ask != self.kind {
            return;
        }
        self.told = false;
        self.owed = self.owed.saturating_sub(1);
        // Counted from the next batch's beginning: this one's has come.
        self.rest = self.spacing.rest();
        self.pending += 1;
        match self.kind {
            Ask::Drain => self.drains += 1,
            Ask::Refill => self.refills += 1,
            Ask::Nothing => {}
        }
    }

    /// A drained batch left the slot between `before` and `after` empty:
    /// the slots of the frames placed either side of it.
    pub fn hole(&mut self, before: f64, after: f64) {
        if self.holes.len() < MOST_FLOOR as usize {
            self.holes.push(Hole {
                before,
                after,
                late_before: None,
            });
        }
    }

    /// A drained batch's frame was dropped; `before` is the slot of the
    /// last frame placed ahead of it (None: none, and the next frame shown
    /// may end the round).
    pub fn dropped(&mut self, before: Option<f64>) {
        if self.kind == Ask::Drain && self.pending > 0 {
            self.pending -= 1;
            self.mark = Some(before.unwrap_or(f64::MIN));
        }
    }

    /// A refilled batch's extra frame was placed at slot `at`.
    pub fn added(&mut self, at: f64) {
        if self.kind == Ask::Refill && self.pending > 0 {
            self.pending -= 1;
            self.mark = Some(at);
        }
    }

    /// The latest batch taken could not be retimed (the generator handed
    /// it to MetalFX), so it is split as always after all: it is owed
    /// again.
    pub fn cancelled(&mut self) {
        if self.pending > 0 {
            self.pending -= 1;
            self.owed += 1;
            self.told = false;
            match self.kind {
                Ask::Drain => self.drains = self.drains.saturating_sub(1),
                Ask::Refill => self.refills = self.refills.saturating_sub(1),
                Ask::Nothing => {}
            }
        }
    }

    /// Frame generation ended, or its batches were lost: no batch is
    /// drained or awaited.
    pub fn reset(&mut self) {
        *self = Self {
            depth: self.depth,
            spacing: self.spacing,
            floor: self.floor,
            drains: self.drains,
            refills: self.refills,
            rises: self.rises,
            ..Self::default()
        };
    }

    /// Refreshes from a slot to the screen taken as Core Animation's own.
    pub fn floor(&self) -> u32 {
        self.floor
    }

    /// Batches drained so far.
    pub fn drains(&self) -> u64 {
        self.drains
    }

    /// Batches refilled so far.
    pub fn refills(&self) -> u64 {
        self.refills
    }

    /// Times the floor rose.
    pub fn rises(&self) -> u32 {
        self.rises
    }
}

/// Whole refreshes from `from` to `to`, on a display refreshing every
/// `refresh` seconds: 0 is the same slot.
fn refreshes(from: f64, to: f64, refresh: f64) -> f64 {
    ((to - from) / refresh).round()
}

//! Draining Core Animation's queue. A frame is shown one refresh after its
//! slot when Core Animation has nothing queued: its own pipeline. A window
//! server stall (no flip for a refresh or two, 5 to 60 times a minute in
//! traced runs) puts the display behind the slots, and since every slot
//! holds a frame the queue never shrinks again: Core Animation's drawables
//! fill and frames reach the screen up to 3 refreshes later.
//!
//! The presenter tells the drain when each scheduled frame reached the
//! screen. Once [`STEADY`] frames in a row have each landed refreshes later
//! than [`Drain::floor`] and the spare (below) allow, a round starts of as
//! many drains as the least late of them is over. Each drains one batch: the generator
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
//! or a drain would find the queue empty and show a repeat. A slot left
//! empty and another given two frames leave the queue as it was, and
//! neither counts ([`skips`](super::skips)).
//!
//! So the drain keeps [`SPARE`] frame queued past Core Animation's own
//! ([`Depth::Spare`]): an empty slot of the game's then shows that frame,
//! not a repeat. Frames shown with the spare used up start a round of one
//! refill: the generator splits a batch's gap one more way (at 4x, fifths),
//! Cuvee presents the extra frame itself on the slot of the frame before
//! it, and Core Animation, given two frames for one refresh, queues one
//! more: the spare is back with no repeat and no motion skipped, the
//! batch's real frame on its own slot. A round is a drain's
//! or a refill's, never both, and frames read during either start nothing.
//!
//! A frame of the game's that comes more than a refresh late uses up as many
//! queued ones, and the game catches up: they are queued again, more than
//! the spare. The drain leaves them there, to hide the next, while the game
//! goes on having such frames ([`late`](super::late)).
//!
//! A game that begins one frame late mostly begins the next on time: that
//! one shares a slot, and the spare the late frame used up is back by
//! itself. So a refill waits for [`BARE`] frames in a row shown without it.
//! A game a little slower than the display uses it up for good, again and
//! again, and each refill puts a new frame where a repeat would be. One so
//! slow that a frame more in every batch would still leave slots empty gets
//! no refill: the spare would be gone before the next one, and the extra
//! frame shown off its own moment.
//!
//! At 2x a batch has one generated frame, MetalFX's own, and none that
//! could be retimed or left out. There a round goes to the game's clock
//! instead ([`Drain::by_clock`]): Reflex's `Sleep` has its next frames begin
//! a little later each until they come a refresh later than they would have
//! ([`Sleep::shift`](super::sleep::Sleep::shift)), which leaves the empty
//! slot, or a little earlier, which has two frames share one. No frame is
//! dropped, repeated or retimed, and each still shows its own moment. The
//! floor rises there as it does after a drained batch.
//!
//! One frame's lateness need not last. The schedule places a frame a
//! refresh or two past its content slot for a few batches at a time and
//! then on it again, and only so long is the queue that much deeper. A
//! round started from one such frame drains the spare away, the next
//! frame on its slot reads the spare used up, the refill puts it back,
//! and the next frame pushed reads too deep: a drain or a refill every few
//! batches for as long as the game runs, each drain a frame not shown. So a
//! drain waits for [`STEADY`] frames in a row of which even the least late
//! is too deep. A push only ever makes a frame later: one shown without the
//! spare tells of the queue at once. Every round reads its frames anew.
//! [`Depth::Full`] drains to Core Animation alone and never refills: the
//! least latency, each empty slot of the game's shown as a repeat.
//! [`DRAIN_ENV`] picks the depth; on a screen that takes fewer frames than
//! macOS tells the spare is kept all the same, as it shows that the screen
//! still does ([`screen`](super::screen)).
//!
//! [`Spacing`] says whether a round's drains go to batches in a row (the
//! catch-up done soonest) or with a batch at normal speed between them
//! (softer to the eye, a batch slower); [`SPACING_ENV`] picks it.
//!
//! The floor starts at Core Animation's one refresh. A drain whose empty
//! slot leaves the frames either side of it as late as each other drained
//! nothing: the slot showed the frame before it again. Two such in a row
//! mean Core Animation takes longer here, and the floor rises a refresh.
//! One alone could be a stall of a refresh between those two frames. Frames
//! shown earlier than the floor for [`FALL_SPAN`] mean Core Animation is
//! quicker again (a banner over the window gone), and the floor falls a
//! refresh; another span below it lowers it one more.
//!
//! A floor one refresh too high is never seen below: the drain itself keeps
//! the queue at the floor and the spare. So after a rise the drain probes:
//! once the floor has held for [`PROBE_WAIT`] it lowers it a refresh, and
//! again each [`FALL_SPAN`] a lowered floor holds. A rise after a probe
//! means the floor was right; the next probe then waits twice as long, at
//! most [`PROBE_MOST_WAIT`]; a fall starts the wait over. A start-up that
//! raised the floor heals in a second a refresh; where Core Animation truly takes longer, each probe
//! costs the [`MISSES`] repeats that raise the floor back.
//!
//! Lateness counts from a frame's content slot, not the refresh it was
//! placed at. It is the refresh its content time and the pacing delay give
//! it, or the first it could make when it was asked for, where that is
//! later, and after that of the batch's frame before it
//! ([`Meter::pushed`](super::meter::Meter::pushed)). A schedule running
//! behind places a drained batch's frames on the slots in a row, and the
//! drop shortens that backlog instead of leaving an empty refresh. From the
//! content slot both read the same way, and frames shown nearer their
//! content. A game ahead of the display is brought back by the same
//! measure: its presents wait for the refreshes before them, and every
//! frame is shown that long past the slot it could have made. A frame placed
//! past its content slot, behind another, is copied out for the refresh it
//! was let go for all the same
//! ([`Meter::copy_at`](super::meter::Meter::copy_at)), so the spare counted
//! is one Core Animation has to show.
//! A drop that brings no frame nearer its content (the window server
//! compositing the window, which adds refreshes no drop removes) is a
//! repeat by that measure, and two raise the floor; once frames show
//! nearer again it falls. When frame generation stops (Streamline stops
//! evaluating while the window is not active) the drain starts over from
//! Core Animation's own refresh.

use std::cmp::Ordering;

use super::meter::MOST_QUEUED;

#[cfg(test)]
mod tests;

/// Refreshes from a frame's slot to the screen with nothing queued in Core
/// Animation: presented before its slot's vblank, shown at the next (copy
/// to shown 8.6 ms at 144 Hz in traced runs).
pub const FLOOR: u32 = 1;
/// Core Animation's drawables per layer (`maximumDrawableCount`, as D3DMetal
/// leaves it): the most frames it has queued.
pub const DRAWABLES: u32 = 3;
/// The most the floor rises: all the drawables past Core Animation's own
/// refresh, the deepest its queue goes.
pub const MOST_FLOOR: u32 = FLOOR + DRAWABLES;
/// Drains in a row whose empty slot showed a repeat, after which the floor
/// rises.
pub const MISSES: u32 = 2;
/// Seconds every frame must be shown earlier than the floor before it
/// falls a refresh: a second of frames, far longer than a stall or a
/// drain's catch-up, so the floor never swings against a rise.
pub const FALL_SPAN: f64 = 1.0;
/// Seconds a risen floor holds before the drain first probes a refresh
/// lower: as long as a fall's span, so a start-up's floor heals in a
/// second a refresh.
pub const PROBE_WAIT: f64 = 1.0;
/// The longest wait between probes, after rises that proved the floor
/// right: a failed probe's [`MISSES`] repeats every half-minute, about four
/// a minute.
pub const PROBE_MOST_WAIT: f64 = 32.0;
/// Frames kept queued past Core Animation's own with [`Depth::Spare`]: one
/// covers an empty slot of the game's, the most seen between two stalls
/// in traced runs (+63 repeats a minute drained to Core Animation alone,
/// +36 with one frame kept and no refill).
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

/// Frames in a row that must read the queue too deep before a round of
/// drains starts: 0.22 s of them at 144 Hz. A frame's push past its content
/// slot lasts about 12 frames at 4x: read over 16 frames, two traced runs
/// would still start 0.4 and 2.5 drains a second, over 32 frames 0.02 and
/// 0.5, against a window server stall about once a second in them.
pub const STEADY: usize = 32;

/// Frames in a row that must be shown with the spare used up before a
/// refill: two batches at 4x. After a late frame the spare is back within a
/// batch or so by itself, and one refilled sooner would only be drained
/// again. Longer, and a game a little slower than the display shows more
/// refreshes without a new frame.
pub const BARE: usize = 8;

/// Batches reported after one drained or refilled by which its dropped or
/// extra frame has come, if it ever does: with [`MOST_QUEUED`] waiting
/// behind it, the next one reported has the meter leave it. A game can cut a
/// batch short, and its real frame can go untold.
const OVERDUE: usize = MOST_QUEUED + 1;

/// Empty slots of the schedule's own remembered, to set against the next
/// frame read: a few batches' worth.
const MOST_GAPS: usize = 16;

/// Frames read remembered with their lateness, for a hole set down once
/// the frame before it is shown: a few batches' worth.
const MOST_SEEN: usize = 16;

/// What a frame read of Core Animation's queue, in refreshes.
#[derive(Clone, Copy, Debug)]
struct Reading {
    /// How late it was shown past its content slot.
    late: f64,
    /// That, less the schedule's own empty slots placed after it.
    depth: f64,
}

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
    /// When the frames began to be shown earlier than the floor, all of
    /// them since; None while one is not.
    below_since: Option<f64>,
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
    /// Batches reported since the last one taken.
    since: usize,
    /// The round's mark: the slot of the last frame placed before its
    /// latest drop, or of its extra frame. The round ends once a frame
    /// placed after it is shown.
    mark: Option<f64>,
    /// Empty slots whose frames are not both shown yet, oldest first.
    holes: Vec<Hole>,
    /// The latest frames read: their slots and lateness, oldest first.
    seen: std::collections::VecDeque<(f64, f64)>,
    /// The slot of the frame read that began the round.
    read: f64,
    /// What each frame since the last round read, oldest first; at most
    /// [`STEADY`].
    steady: std::collections::VecDeque<Reading>,
    /// Frames the game's late ones used up lately ([`Self::keep`]).
    kept: u32,
    /// Whether an extra frame in every batch would leave no slot empty:
    /// a slower game keeps no spare, and gets no refill.
    fills: bool,
    /// Empty slots the schedule left of its own, by the slot after them,
    /// and how many, oldest first.
    gaps: std::collections::VecDeque<(f64, u32)>,
    /// Refreshes the game's clock was last moved later by whose empty slots
    /// are not placed yet; 0 once [`STEADY`] frames were read since.
    moved: u32,
    /// Drains in a row whose empty slot showed a repeat.
    missed: u32,
    /// When the floor last changed; None at the start.
    changed: Option<f64>,
    /// The floor was last lowered by a probe, not yet proved wrong.
    probed: bool,
    /// Seconds a risen floor holds before the next probe.
    wait: f64,
    /// The display's refresh in seconds, as last read; 0 before.
    refresh: f64,
    drains: u64,
    refills: u64,
    /// Refreshes the game's clock was moved later and earlier, in all.
    later: u64,
    earlier: u64,
    rises: u32,
    falls: u32,
    probes: u32,
}

impl Default for Drain {
    fn default() -> Self {
        Self {
            depth: Depth::default(),
            spacing: Spacing::default(),
            below_since: None,
            rest: 0,
            floor: FLOOR,
            late: 0.0,
            kind: Ask::Nothing,
            owed: 0,
            told: false,
            round: false,
            pending: 0,
            since: 0,
            mark: None,
            holes: Vec::new(),
            seen: std::collections::VecDeque::new(),
            read: f64::MIN,
            gaps: std::collections::VecDeque::new(),
            moved: 0,
            missed: 0,
            changed: None,
            probed: false,
            wait: PROBE_WAIT,
            steady: std::collections::VecDeque::new(),
            kept: 0,
            fills: true,
            refresh: 0.0,
            drains: 0,
            refills: 0,
            later: 0,
            earlier: 0,
            rises: 0,
            falls: 0,
            probes: 0,
        }
    }
}

impl Drain {
    /// A scheduled frame of content slot `slot` reached the screen at
    /// `presented`, on a display refreshing every `refresh` seconds.
    pub fn reached(&mut self, slot: f64, presented: f64, refresh: f64) {
        if presented <= 0.0 || refresh <= 0.0 {
            return;
        }
        let late = refreshes(slot, presented, refresh);
        if self.seen.len() == MOST_SEEN {
            self.seen.pop_front();
        }
        self.seen.push_back((slot, late));
        self.refresh = refresh;
        self.judge(slot, late, presented, refresh);
        self.fall(slot, late, presented, refresh);
        self.probe(presented);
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

    /// Reads the frame of `slot`, shown `late` refreshes past it, and starts
    /// a round: drains when the last frames read too deep, a refill when
    /// they were shown with the spare used up.
    fn start(&mut self, slot: f64, late: f64, refresh: f64) {
        let depth = self.depth_at(slot, late, refresh);
        if self.steady.len() == STEADY {
            self.steady.pop_front();
        }
        self.steady.push_back(Reading { late, depth });
        if self.steady.len() == STEADY {
            // The clock's empty slots are placed by now: a later one is the
            // game's own.
            self.moved = 0;
        }
        let target = f64::from(self.floor + self.depth.spare());
        let left = match self.depth {
            Depth::Spare => SPARE.max(self.kept),
            Depth::Full => 0,
        };
        let over = self.over(f64::from(self.floor + left));
        // At the target, or either side of it, a refill of none: nothing
        // is owed.
        (self.kind, self.owed) = if over > 0 {
            (Ask::Drain, over)
        } else {
            (Ask::Refill, self.under(target))
        };
        self.read = slot;
        self.round = self.owed > 0;
        // The round changes the depth: the next reads its frames anew.
        if self.round {
            self.steady.clear();
        }
    }

    /// The refreshes by which even the shallowest of the last [`STEADY`]
    /// frames read the queue deeper than `target`, at most Core Animation's
    /// queue. The empty slots placed after a frame have drained what it
    /// read further already.
    fn over(&self, target: f64) -> u32 {
        if self.steady.len() < STEADY {
            return 0;
        }
        let least = self
            .steady
            .iter()
            .map(|read| read.depth)
            .fold(f64::INFINITY, f64::min);
        (least - target).clamp(0.0, f64::from(MOST_FLOOR)) as u32
    }

    /// The refreshes by which even the latest of the last [`BARE`] frames
    /// was shown sooner than `target`, at most the spare; none where the
    /// game keeps no spare. As shown: the empty slot of a late frame still
    /// queued is mostly made up for by the game's next.
    fn under(&self, target: f64) -> u32 {
        if !self.fills || self.steady.len() < BARE {
            return 0;
        }
        let most = self
            .steady
            .iter()
            .rev()
            .take(BARE)
            .map(|read| read.late)
            .fold(f64::NEG_INFINITY, f64::max);
        (target - most).clamp(0.0, f64::from(self.depth.spare())) as u32
    }

    /// The refreshes of Core Animation's queue the frame of `slot`, shown
    /// `late` refreshes past it, read: its lateness less the empty slots
    /// placed after it, which have drained it further already.
    fn depth_at(&mut self, slot: f64, late: f64, refresh: f64) -> f64 {
        self.gaps
            .retain(|&(after, _)| refreshes(slot, after, refresh) > 0.0);
        let gaps: u32 = self.gaps.iter().map(|&(_, n)| n).sum();
        late - f64::from(gaps)
    }

    /// Lowers the floor a refresh once every frame for [`FALL_SPAN`] was
    /// shown earlier than it, the frame of `slot` shown `late` refreshes
    /// past it at `presented` the latest.
    fn fall(&mut self, slot: f64, late: f64, presented: f64, refresh: f64) {
        if self.depth_at(slot, late, refresh) >= f64::from(self.floor) {
            self.below_since = None;
            return;
        }
        let since = *self.below_since.get_or_insert(presented);
        if presented - since >= FALL_SPAN && self.floor > FLOOR {
            self.floor -= 1;
            self.falls += 1;
            self.missed = 0;
            self.changed = Some(presented);
            // Frames seen below it: whatever raised the floor is gone, and
            // the waits its probes earned with it.
            self.wait = PROBE_WAIT;
            self.probed = false;
            // The next refresh down needs a span of its own.
            self.below_since = None;
        }
    }

    /// Lowers a risen floor a refresh at `presented` once it has held for
    /// the wait, or a probed one for [`FALL_SPAN`]. Frames shown earlier
    /// than the floor do not hold it off: a stall's frames at the floor
    /// can break every span of them a fall needs.
    fn probe(&mut self, presented: f64) {
        let Some(changed) = self.changed else {
            return;
        };
        let wait = if self.probed { FALL_SPAN } else { self.wait };
        if self.floor > FLOOR && presented - changed >= wait {
            self.floor -= 1;
            self.probes += 1;
            self.missed = 0;
            self.below_since = None;
            self.probed = true;
            self.changed = Some(presented);
        }
    }

    /// Frame generation ended, or its batches were lost: back to the
    /// start, the floor at Core Animation's own, no round, no hole or gap
    /// remembered. An ask the generator was told stays told, so the next
    /// [`Self::signal`] lowers it.
    pub fn reset(&mut self) {
        *self = Self {
            depth: self.depth,
            spacing: self.spacing,
            told: self.told,
            drains: self.drains,
            refills: self.refills,
            later: self.later,
            earlier: self.earlier,
            rises: self.rises,
            falls: self.falls,
            probes: self.probes,
            ..Self::default()
        };
    }

    /// The schedule left `empty` slots of its own between the frames placed
    /// at `before` and `after`, for good
    /// ([`Skips::lasting`](super::skips::Skips::lasting)). Those the game's
    /// clock was moved for are judged as a drained batch's is.
    pub fn gap(&mut self, before: f64, after: f64, empty: u32) {
        if self.moved > 0 {
            self.moved = self.moved.saturating_sub(empty);
            self.hole(before, after);
        }
        if self.gaps.len() == MOST_GAPS {
            self.gaps.pop_front();
        }
        self.gaps.push_back((after, empty));
        // Every frame read was placed before it: it drains what they read.
        for read in &mut self.steady {
            read.depth -= f64::from(empty);
        }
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

    /// Reads the frame of `slot`, shown `late` refreshes past it at
    /// `presented`, for the empty slots it borders.
    fn judge(&mut self, slot: f64, late: f64, presented: f64, refresh: f64) {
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
                // A probe proved wrong: the next waits twice as long.
                if self.probed {
                    self.wait = (2.0 * self.wait).min(PROBE_MOST_WAIT);
                    self.probed = false;
                }
                self.changed = Some(presented);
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

    /// The game's late frames used up `frames` queued ones lately
    /// ([`Late::most`](super::late::Late::most)): with the spare kept, the
    /// drains leave as many queued, to hide the next.
    pub fn keep(&mut self, frames: u32) {
        self.kept = frames;
    }

    pub fn set_depth(&mut self, depth: Depth) {
        self.depth = depth;
    }

    pub fn set_spacing(&mut self, spacing: Spacing) {
        self.spacing = spacing;
    }

    /// A batch began. `fills`: whether an extra frame in every batch would
    /// leave no slot empty ([`Meter::fills`](super::meter::Meter::fills)).
    /// A round awaits no frame past `OVERDUE`: it would never end, and
    /// nothing would be drained or refilled after it.
    pub fn batch(&mut self, fills: bool) {
        self.rest = self.rest.saturating_sub(1);
        self.fills = fills;
        self.since = self.since.saturating_add(1);
        if self.since >= OVERDUE {
            self.pending = 0;
            self.round = self.owed > 0 || self.mark.is_some();
        }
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

    /// Hands the round just begun to the game's clock, of a game whose
    /// batches cannot be retimed: how many refreshes later its frames are
    /// to come (a drain's; below 0 earlier, a refill's), 0 when no round is
    /// owed or its batches are taken already. The round is over with that,
    /// and the next reads its frames anew.
    pub fn by_clock(&mut self) -> i32 {
        if self.owed == 0 || self.pending > 0 {
            return 0;
        }
        let owed = std::mem::take(&mut self.owed);
        self.round = false;
        // A refill leaves no slot empty.
        self.moved = 0;
        let refreshes = i32::try_from(owed).unwrap_or(i32::MAX);
        if self.kind == Ask::Drain {
            self.moved = owed;
            self.later += u64::from(owed);
            refreshes
        } else {
            self.earlier += u64::from(owed);
            -refreshes
        }
    }

    /// The game's clock moved a step: the frames read before it no longer
    /// tell what the queue will be.
    pub fn read_anew(&mut self) {
        self.steady.clear();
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
        self.since = 0;
        match self.kind {
            Ask::Drain => self.drains += 1,
            Ask::Refill => self.refills += 1,
            Ask::Nothing => {}
        }
    }

    /// A drained batch left a slot between `before` and `after` empty: the
    /// slots of the frames either side of it. The frame before may have
    /// been shown already.
    pub fn hole(&mut self, before: f64, after: f64) {
        if self.holes.len() < MOST_FLOOR as usize {
            let refresh = self.refresh;
            let late_before = self
                .seen
                .iter()
                .rev()
                .find(|&&(slot, _)| refreshes(before, slot, refresh) == 0.0)
                .map(|&(_, late)| late);
            self.holes.push(Hole {
                before,
                after,
                late_before,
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

    /// Refreshes the game's clock was moved later so far, in place of
    /// drained batches.
    pub fn later(&self) -> u64 {
        self.later
    }

    /// Refreshes it was moved earlier, in place of refilled batches.
    pub fn earlier(&self) -> u64 {
        self.earlier
    }

    /// Times the floor rose.
    pub fn rises(&self) -> u32 {
        self.rises
    }

    /// Times the floor fell, frames seen shown earlier than it.
    pub fn falls(&self) -> u32 {
        self.falls
    }

    /// Times the floor was lowered to probe.
    pub fn probes(&self) -> u32 {
        self.probes
    }

    /// Whether the floor was last lowered by a probe not yet proved wrong.
    pub fn probed(&self) -> bool {
        self.probed
    }

    /// Seconds a risen floor holds before the next probe.
    pub fn probe_wait(&self) -> f64 {
        self.wait
    }

    /// What the round under way asks, and how many batches it still owes
    /// and awaits: Nothing and none with no round.
    pub fn round_state(&self) -> (Ask, u32, u32) {
        if self.round {
            (self.kind, self.owed, self.pending)
        } else {
            (Ask::Nothing, 0, 0)
        }
    }
}

/// Whole refreshes from `from` to `to`, on a display refreshing every
/// `refresh` seconds: 0 is the same slot.
fn refreshes(from: f64, to: f64, refresh: f64) -> f64 {
    ((to - from) / refresh).round()
}

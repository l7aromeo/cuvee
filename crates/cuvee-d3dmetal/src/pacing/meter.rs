//! Flip metering: each frame of a batch at its content time plus one steady
//! delay, on the display's refresh.
//!
//! A batch is one real frame and the `generated` frames presented before
//! it. Every frame has a content time on the game's clock: the real
//! frame's `SIMULATION_START`, generated frame k's the previous real
//! frame's plus k / (generated + 1) of the gap. Each is shown at its
//! content time plus one steady delay L, rounded up to the display's next
//! refresh, so even content means even motion on screen.
//!
//! A batch goes by the number of its real frame's `PRESENT_START`
//! ([`Numbers`](super::reflex::Numbers)), which the game makes before the
//! batch is evaluated, so the frame's content time is known at the batch's
//! first present. Where a marker does not come, or comes later, the real
//! frame's time is estimated as the batch before's plus the last gap
//! measured between named frames, so every present is placed by the same
//! rule, named or not, and none waits for its name. Every frame is shown
//! after every frame presented before it.
//!
//! No frame is dropped to make room: a batch of N frames takes N refreshes, so a
//! game faster than refresh / N is held instead ([`Meter::room_at`]), as
//! NVIDIA's driver holds it under frame generation on Windows. Dropping
//! to make room was tried: at 3x on 144 Hz with a 66 a second game it
//! dropped the second generated frame of nearly every batch, a lopsided
//! 2x, measured in a sample scene. A scheduled frame waits in one of the ring's
//! textures from its present until its copy-out, shortly before its slot
//! ([`lead`](super::lead)), so the game is held until a slot is free.
//!
//! A frame whose own refresh is taken by the one before it goes on the
//! refresh after that one, but is copied out for its own already
//! ([`Meter::copy_at`]). Core Animation shows one frame a refresh, in the
//! order they came, so it shows this one no sooner for that. Until then it
//! waits in Core Animation's queue, where a spare frame counts: with none
//! there, a sample scene at 144 Hz missed 16 refreshes a minute though every
//! frame was copied out in time, and 5 with one.
//!
//! The batch's count comes from the generator, which makes the frames, so
//! it is never guessed from what Streamline announces or from the presents.
//!
//! A drained batch ([`drain`](super::drain)) shows one generated frame
//! fewer: the generator retimes the others to split the gap evenly among
//! them (at 4x, thirds), they are placed at those times, and its last
//! generated frame is not shown ([`What::Dropped`]). A refilled batch has
//! one more: the generator splits the gap one more way (at 4x, fifths) and
//! Cuvee presents the extra frame after D3DMetal's last generated one, so
//! the meter takes it as a batch of one more generated frame. The extra
//! frame shares the slot of the frame before it: Core Animation queues it
//! and shows it a refresh later, and every frame after it one refresh
//! later than its slot, the spare queued again. Its real frame keeps its
//! slot.
//!
//! Which present is which is told by what the frame generation hands over
//! ([`handed`](super::handed), [`Meter::handed`]): the batch, by its number,
//! and the frame's place in it. A game running late leaves generated frames
//! out, so a batch can bring fewer presents than its count, and presents
//! counted alone would be a frame out from there on.
//!
//! A present told nothing is a plain one while the batch waits for its
//! first frame: one the game made before the batch, still on its way when
//! frame generation was switched on, or one after it was switched off. It
//! has no place in a batch. After the batch's first frame it is the real
//! one, which can come from a texture not known yet; a generated one never
//! does.
//!
//! Where nothing is told, presents are counted by the generator's encodes:
//! D3DMetal presents a batch's generated frames, each after its own encode,
//! then its real frame, then the next batch's. So one is a generated frame
//! while the batch has one encoded and not yet presented, and its real frame
//! otherwise. The encodes run ahead of the presents while the game is held,
//! so the next batch can begin before this one's real frame is presented: it
//! waits ([`Meter::batch`]).

use std::collections::{BTreeMap, VecDeque};

use super::drain::{Ask, DRAWABLES};
use super::handed::Handed;
use super::late::{LATELY, Late};
use super::lead::FIRST_LEAD;
use super::reflex::MOST_STARTS;
use super::ring::FEWEST_SLOTS;
use super::{copy_start, nearest_refresh, next_refresh, past};

#[cfg(test)]
mod tests;

/// Frames whose need sets the steady delay (`Meter::need`), so L moves
/// seldom.
pub const WINDOW: usize = 256;
/// Frames whose least need tells a hitch: a fifth of a second at 144 Hz,
/// longer than a hitch's own frames, and short enough to follow a game
/// whose frames take longer from then on.
pub const RECENT: usize = 32;
/// Real frames in a row whose gaps tell how long the game's own frame
/// takes: the shortest of them, so that one or a few that took longer, a
/// hitch, never pass for it.
pub const GAPS: usize = 8;
/// Real frames whose content time is remembered, for a batch that starts a
/// few markers after its frame's `SIMULATION_START`.
pub const FRAMES: usize = 64;
/// How far ahead of its present call a frame may be scheduled, in batch
/// spans: the refreshes a batch takes on screen, or the game's own frame
/// where that is longer. A steady batch waits at most one, all the ring
/// holds. Past this L starts again and the frame takes the earliest free
/// refresh, so the lead never grows (with no limit it was seen to grow to
/// 590 ms after a hitch).
pub const MOST_BATCHES: f64 = 2.0;
/// The least time between two frames under a frame cap, in paces, in a game
/// Reflex's `Sleep` holds to the cap: a frame that came late moves the ones
/// after it, and each then comes a twentieth of a pace sooner after the last
/// until they are at their own times again. Too little to see; a whole pace
/// apart, they would stay late for good.
pub const CATCH_UP: f64 = 0.95;
/// Batches that may wait for the real frame of the one before. Streamline
/// sets the swap chain's frame latency to a batch's presents, so the
/// generator's encodes run about one batch ahead of D3DMetal's presents;
/// past this many a real frame was lost, and the oldest batch begins.
pub const MOST_QUEUED: usize = 3;
/// Presents told nothing in a row that may be the game's own from before a
/// batch, after it was reported: as many as DXGI lets a game queue, its
/// default maximum frame latency.
pub const MOST_PLAIN: u32 = 3;

/// What becomes of one present.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    /// Shown as soon as it is ready, unpaced.
    PassThrough,
    /// Shown at this refresh.
    PresentAt(f64),
    /// Not shown: a drained batch's last generated frame, whose time the
    /// batch's other generated frames were retimed to cover.
    Dropped,
}

/// The meter's decision for one present.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decision {
    pub what: What,
    /// Whether it is the batch's real frame (its last present).
    pub real: bool,
    /// Its place in the batch, from 1; 0 for a plain one, which has none.
    pub index: u32,
    /// The batch's generated frames.
    pub generated: u32,
    /// The batch's real frame (its `SIMULATION_START` frame id), 0 for none.
    pub frame: u64,
}

/// A batch as it was reported at its first encode.
#[derive(Clone, Copy, Debug)]
struct Reported {
    /// Its number, which its frames are told by.
    number: u64,
    /// The `PRESENT_START` that names its real frame, 0 for none.
    start: u64,
    generated: u32,
    /// Its generated frames encoded so far.
    encoded: u32,
    /// What the drain asked of it.
    ask: Ask,
    /// When it was reported: from then on its frames come as fast as the
    /// presents before them let them.
    ready: f64,
    /// How long presents were held for a ring slot since then, in seconds.
    held: f64,
}

/// A frame waiting in the ring.
#[derive(Clone, Copy, Debug)]
struct Waiting {
    /// When its copy-out starts at the latest, its lead before its slot. A
    /// frame copied out sooner ([`Meter::copy_at`]) counts as waiting until
    /// then all the same: the game is not to run further ahead for it.
    copied: f64,
    /// Whether it is a refilled batch's extra frame, Cuvee's own.
    extra: bool,
}

/// What a present's hand-over told the meter that its count did not
/// ([`Meter::handed`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lost {
    /// Frames D3DMetal was to present before this one that never came.
    pub generated: u32,
    /// Refilled batches whose last generated frame never came: their extra
    /// frame is not shown, and they count their own frames alone.
    pub extras: u32,
    /// Drained batches whose frame to drop never came.
    pub drops: u32,
}

/// Whether the game's frames are told as they come ([`Meter::handed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tells {
    /// None was yet, or the last batch waited for never came.
    Unknown,
    Yes,
    /// They have to be counted.
    No,
}

/// The delay a frame needed.
#[derive(Clone, Copy, Debug)]
struct Need {
    /// From its content time to the earliest it could be shown, were a
    /// refresh right then, in seconds.
    late: f64,
    /// Its batch, by its real frame.
    batch: u64,
    /// A hitch made it: it asks nothing of L.
    hitch: bool,
}

/// The meter of one swap chain.
#[derive(Clone, Debug)]
pub struct Meter {
    refresh: f64,
    /// How long before the refresh it is for a copy-out starts.
    ahead: f64,
    /// A time a frame reached the display: the refresh grid's phase.
    anchor: Option<f64>,
    /// The latest slot scheduled.
    last: Option<f64>,
    /// When its frame's copy-out starts ([`Meter::copy_at`]); 0 before the
    /// first.
    copy_at: f64,
    /// The last frame the vsync queue placed, until one of the meter's goes
    /// after it: its refresh and its copy-out's start. Both are later than
    /// the meter's last: a frame due no later than that one, the meter places
    /// itself.
    queue: Option<(f64, f64)>,
    /// The latest frame's time before it was rounded to its refresh, so a
    /// pace between refreshes never drifts.
    ideal: Option<f64>,
    /// Frames a second asked for (Reflex), when below the refresh.
    target: Option<f64>,
    /// Whether Reflex's `Sleep` holds the game to its pace.
    sleeps: bool,
    delay: f64,
    /// Content times of the batch before (named or estimated) and of this
    /// batch's real frame, once named.
    previous: Option<f64>,
    current: Option<f64>,
    /// Whether `previous` is a named frame's time, not an estimate.
    previous_named: bool,
    /// This batch's real frame's estimated content time until it is named:
    /// `previous` plus `gap`.
    estimate: Option<f64>,
    /// The last gap between the content times of two named real frames in a
    /// row.
    gap: Option<f64>,
    /// The last [`GAPS`] such gaps, oldest first.
    gaps: VecDeque<f64>,
    /// This batch's number, 0 for none.
    number: u64,
    /// The `PRESENT_START` that names this batch's real frame, 0 for none.
    start: u64,
    /// This batch's real frame, once its start has come.
    frame: Option<u64>,
    /// Whether this batch has a count: one without passes through.
    counted: bool,
    generated: u32,
    /// This batch's generated frames encoded so far.
    encoded: u32,
    /// The count the lead limit is taken from: the larger of this batch's
    /// and the one before.
    lead_count: u32,
    /// Presents seen in this batch.
    seen: u32,
    /// Whether the last batch's real frame was the frame shown before this
    /// batch's: no plain one came between.
    follows: bool,
    tells: Tells,
    /// Plain presents that came while this batch waited for its first frame.
    early: u32,
    /// Whether the present to come is a plain one.
    plain: bool,
    /// Whether this batch passes through (no count, or no usable times).
    broken: bool,
    /// Batches reported while this one waits for its real frame, oldest
    /// first.
    queued: VecDeque<Reported>,
    /// What the drain asked of this batch: drained, its last generated
    /// frame is dropped; refilled, it has one generated frame more.
    ask: Ask,
    ring: usize,
    pending: u32,
    overflow: u32,
    restarts: u32,
    most_in_ring: usize,
    /// The frames waiting in the ring, in slot order.
    copies: VecDeque<Waiting>,
    /// This batch's [`Reported::ready`] and [`Reported::held`].
    ready: f64,
    held: f64,
    /// How long the present to come was held for a ring slot, in seconds.
    own_hold: f64,
    /// The refresh the last frame of this batch could have had, had no frame
    /// of the batches before it been in the way; None before its first.
    could: Option<f64>,
    /// [`Meter::pushed`] of the last scheduled frame.
    pushed: f64,
    /// Whether the refresh changed, with no frame scheduled since.
    changed: bool,
    /// Until when the game's lead is taken for one left from before the last
    /// change of refresh; 0 before any.
    left_until: f64,
    times: BTreeMap<u64, f64>,
    /// The frames of the last [`MOST_STARTS`] `PRESENT_START`s, by number.
    starts: BTreeMap<u64, u64>,
    /// The delays the last [`WINDOW`] frames needed, hitches included.
    needs: VecDeque<Need>,
    late: Late,
}

impl Default for Meter {
    fn default() -> Self {
        Self {
            refresh: 0.0,
            ahead: 0.0,
            anchor: None,
            last: None,
            copy_at: 0.0,
            queue: None,
            ideal: None,
            target: None,
            sleeps: false,
            delay: 0.0,
            previous: None,
            current: None,
            previous_named: false,
            estimate: None,
            gap: None,
            gaps: VecDeque::new(),
            number: 0,
            start: 0,
            frame: None,
            counted: false,
            generated: 0,
            encoded: 0,
            lead_count: 0,
            seen: 0,
            follows: false,
            tells: Tells::Unknown,
            early: 0,
            plain: false,
            broken: true,
            queued: VecDeque::new(),
            ask: Ask::Nothing,
            ring: FEWEST_SLOTS,
            pending: 0,
            overflow: 0,
            restarts: 0,
            most_in_ring: 0,
            copies: VecDeque::new(),
            ready: 0.0,
            held: 0.0,
            own_hold: 0.0,
            could: None,
            pushed: 0.0,
            changed: false,
            left_until: 0.0,
            times: BTreeMap::new(),
            starts: BTreeMap::new(),
            needs: VecDeque::new(),
            late: Late::default(),
        }
    }
}

impl Meter {
    /// The display's refresh in seconds (0 while unknown); copy-outs start
    /// half a refresh ahead until [`Meter::set_ahead`]. How many refreshes of
    /// another length the game's frames were late by tells nothing, and its
    /// lead is one left from there ([`Meter::pushed`]).
    pub fn display(&mut self, refresh: f64) {
        if refresh.to_bits() != self.refresh.to_bits() {
            self.late.clear();
            self.changed |= self.refresh > 0.0;
        }
        self.refresh = refresh;
        self.ahead = FIRST_LEAD * refresh;
    }

    /// Copy-outs start `ahead` seconds before the refresh they are for.
    pub fn set_ahead(&mut self, ahead: f64) {
        self.ahead = ahead;
    }

    /// Frames a second asked for, None or not above 0 for none.
    pub fn set_target(&mut self, rate: Option<f64>) {
        self.target = rate.filter(|r| r.is_finite() && *r > 0.0);
    }

    /// The game is held to its pace in Reflex's `Sleep`, so its frames'
    /// own times keep it. One held only at its presents keeps it by the
    /// times the meter gives them.
    pub fn set_sleeps(&mut self) {
        self.sleeps = true;
    }

    /// The time between frames: a refresh, or the target's interval when
    /// that is longer.
    pub fn pace(&self) -> f64 {
        match self.target {
            Some(rate) => self.refresh.max(1.0 / rate),
            None => self.refresh,
        }
    }

    /// The least time between two frames: the pace, or a little less where
    /// late frames may catch up ([`CATCH_UP`]).
    fn apart(&self) -> f64 {
        let least = if self.sleeps { CATCH_UP } else { 1.0 };
        self.refresh.max(least * self.pace())
    }

    /// The ring's slots: how many frames can wait at once.
    pub fn set_ring(&mut self, slots: usize) {
        self.ring = slots;
    }

    /// Whether presents are scheduled: the refresh and its phase are known.
    /// Until then every present passes through.
    pub fn active(&self) -> bool {
        self.refresh > 0.0 && self.anchor.is_some()
    }

    /// The steady delay L, in seconds.
    pub fn delay(&self) -> f64 {
        self.delay
    }

    pub fn refresh(&self) -> f64 {
        self.refresh
    }

    /// The current batch's number, 0 for none.
    pub fn number(&self) -> u64 {
        self.number
    }

    /// The current batch's generated frames: what the ring is sized for.
    pub fn generated(&self) -> u32 {
        self.generated
    }

    /// The current batch's generated frames that take a refresh each: a
    /// refilled batch's extra frame, which shares one, is left out.
    pub fn own_generated(&self) -> u32 {
        self.generated
            .saturating_sub(u32::from(self.ask == Ask::Refill))
    }

    /// The current batch's real frame's content time, when known: where
    /// its delay to the display is measured from.
    pub fn current(&self) -> Option<f64> {
        self.current
    }

    /// Frames that found every ring slot holding a frame: the game was not
    /// held for a slot (the wait for one ran out).
    pub fn overflow(&self) -> u32 {
        self.overflow
    }

    /// The most frames ever waiting in the ring at once.
    pub fn most_in_ring(&self) -> usize {
        self.most_in_ring
    }

    /// Scheduled frames not yet shown.
    pub fn pending(&self) -> u32 {
        self.pending
    }

    /// Times L started again because a frame's slot was past
    /// [`most_lead`](Self::most_lead).
    pub fn restarts(&self) -> u32 {
        self.restarts
    }

    /// Whether this batch is paced: frames scheduled, the game held to
    /// the display. False without generation and for a batch that passes
    /// through.
    pub fn pacing(&self) -> bool {
        self.active() && !self.broken && self.generating()
    }

    /// Whether there is a batch: false without generation, and once a
    /// present comes past the last batch's real frame with no batch after
    /// it, or in place of a batch that never came (the game stopped frame
    /// generation: a menu, a pause).
    pub fn generating(&self) -> bool {
        self.generated >= 1 && self.seen <= self.encoded + 1
    }

    /// When the next frame may be presented, at or after `now`: at once
    /// while fewer than a batch (generated + 1) of the game's own wait in
    /// the ring, else at the copy-out that brings them under it. The game
    /// is held until then, so at most one batch is queued, and the ring's
    /// other slot is the one the next frame is rendered into. A refilled
    /// batch's extra frame is Cuvee's, in a slot kept for it
    /// ([`ring`](super::ring)): counted, it would hold the game a refresh
    /// longer, and one held that long leaves a generated frame out to
    /// catch up.
    pub fn room_at(&mut self, now: f64) -> f64 {
        self.in_ring(now);
        let most = self.ring.min(self.own_generated() as usize + 1).max(1);
        let mut own = self.copies.iter().filter(|w| !w.extra);
        let waiting = own.clone().count();
        if waiting < most {
            return now;
        }
        // Copy-outs are in slot order: the first of the frames beyond the
        // limit less one frees room.
        own.nth(waiting - most).map_or(now, |w| w.copied)
    }

    /// Real frame `frame`'s `SIMULATION_START` at `t`.
    pub fn content(&mut self, frame: u64, t: f64) {
        self.times.insert(frame, t);
        // One insert adds at most one entry.
        if self.times.len() > FRAMES {
            self.times.pop_first();
        }
    }

    /// `PRESENT_START` number `number` presented real frame `frame`. Should
    /// the marker come after its batch began, it names the batch then.
    pub fn start(&mut self, number: u64, frame: u64) {
        self.starts.insert(number, frame);
        // One insert adds at most one entry.
        if self.starts.len() > MOST_STARTS {
            self.starts.pop_first();
        }
        if number == self.start {
            self.name();
        }
    }

    /// Batch `number`, named by `PRESENT_START` number `start` (0: none),
    /// was reported at its first encode, at `ready`, with `generated` frames
    /// before its real frame, as the generator makes them. It waits behind
    /// the batches reported before it and begins once the real frame of the
    /// one before is presented, at once when it is, or once one of its own
    /// is told. Its real frame is looked up from its start as it begins, or
    /// as the start comes, which can be after the report.
    pub fn batch(&mut self, number: u64, start: u64, generated: u32, ready: f64) {
        if self.queued.len() == MOST_QUEUED
            && let Some(oldest) = self.queued.pop_front()
        {
            self.begin(oldest, true);
        }
        // Behind the batches already waiting: one reported after the
        // current batch's real frame, with an older one still waiting, is
        // not next.
        self.queued.push_back(Reported {
            number,
            start,
            generated,
            encoded: generated.min(1),
            ask: Ask::Nothing,
            ready,
            held: 0.0,
        });
        self.advance();
    }

    /// Frame generation ended, or the batches are not known: the batches
    /// waiting are dropped, and presents pass through until the next one.
    pub fn ended(&mut self) {
        self.queued.clear();
        let none = Reported {
            number: 0,
            start: 0,
            generated: 0,
            encoded: 0,
            ask: Ask::Nothing,
            ready: 0.0,
            held: 0.0,
        };
        self.begin(none, false);
    }

    /// The latest batch reported is drained, refilled, or neither after
    /// all ([`Ask::Nothing`]: the generator could not retime it); whether
    /// it is now as asked. Only a [`drainable`] batch is drained, and only
    /// one whose last generated frame is still to be presented is drained
    /// or refilled. A refilled batch counts the extra frame as one more
    /// generated frame; called off, it counts it no longer.
    pub fn ask(&mut self, ask: Ask) -> bool {
        let (count, encoded, now, seen) = match self.queued.back_mut() {
            Some(batch) => (&mut batch.generated, &mut batch.encoded, &mut batch.ask, 0),
            None => (
                &mut self.generated,
                &mut self.encoded,
                &mut self.ask,
                self.seen,
            ),
        };
        let original = *count - u32::from(*now == Ask::Refill);
        let able = match ask {
            Ask::Nothing => true,
            Ask::Drain => drainable(original) && seen < original,
            Ask::Refill => original >= 1 && seen < original,
        };
        // A batch is asked once: a second ask leaves it as it is.
        if !able || (*now != Ask::Nothing && ask != Ask::Nothing) {
            return *now == ask && ask != Ask::Nothing;
        }
        *count = original + u32::from(ask == Ask::Refill);
        *encoded = (*encoded).min(*count);
        *now = ask;
        ask != Ask::Nothing
    }

    /// Whether the current batch is drained.
    pub fn drained(&self) -> bool {
        self.ask == Ask::Drain
    }

    /// Whether generated frames of batch `number` are still to be presented.
    pub fn to_come(&self, number: u64) -> bool {
        self.queued.iter().any(|batch| batch.number == number)
            || (number == self.number && self.waits() && self.seen < self.generated)
    }

    /// Whether the current batch is refilled.
    pub fn refilled(&self) -> bool {
        self.ask == Ask::Refill
    }

    /// The current batch's extra frame will not be presented (it was not
    /// kept for this layer, or was let go since): the batch counts its own
    /// frames alone again, so the present after its last generated frame
    /// is its real one. A batch that waited one present more than comes
    /// would take the next batch's first frame for its real one, and every
    /// batch after it would be counted a present late. Whether the batch
    /// was refilled.
    pub fn extra_lost(&mut self) -> bool {
        if self.ask != Ask::Refill {
            return false;
        }
        self.ask = Ask::Nothing;
        self.generated -= 1;
        self.encoded = self.encoded.min(self.generated);
        true
    }

    /// The refresh the last scheduled frame was placed at.
    pub fn last(&self) -> Option<f64> {
        self.last
    }

    /// The vsync queue ([`fifo`](super::fifo)) placed a frame at the refresh
    /// at `slot`, copied out at `copy_at`.
    pub fn queue_placed(&mut self, slot: f64, copy_at: f64) {
        self.queue = Some((slot, copy_at));
    }

    /// The meter's next frame goes after the vsync queue's, on screen and in
    /// its copy-out: every paced one, and one passed through once the game
    /// has turned vsync off. With vsync on, the queue places that one.
    pub fn follow_queue(&mut self) {
        if let Some((slot, copy_at)) = self.queue.take() {
            self.last = Some(slot);
            self.copy_at = copy_at;
        }
    }

    /// When the last scheduled frame's copy-out starts: its lead before its
    /// slot, or before the refresh its delay gave it where the frame before
    /// it takes the refresh right before its slot. It then waits behind that
    /// one in Core Animation's queue.
    pub fn copy_at(&self) -> f64 {
        self.copy_at
    }

    /// The copy-out of the frame just placed starts its lead before the
    /// refresh at `refresh`, and never before the one placed before it:
    /// frames are shown in the order they are copied out, and the lead can
    /// grow between two frames for one refresh.
    fn copy_out_for(&mut self, refresh: f64) {
        self.copy_at = self.copy_at.max(copy_start(refresh, self.ahead));
    }

    /// The latest batch reported had another generated frame encoded.
    pub fn encoded(&mut self) {
        match self.queued.back_mut() {
            Some(batch) => batch.encoded = (batch.encoded + 1).min(batch.generated),
            None => self.encoded = (self.encoded + 1).min(self.generated),
        }
    }

    /// The present of D3DMetal's about to come shows `handed`, as the frame
    /// generation's hand-overs say ([`super::handed`]), or was told nothing.
    ///
    /// A frame told takes its own place in its own batch, whatever was
    /// counted before it: batches before that one are over, and frames
    /// skipped never came. One of a batch not known here takes none.
    ///
    /// One told nothing is a plain present while a batch waits for its first
    /// frame, up to [`MOST_PLAIN`] of them. One more, and the batch is not
    /// coming, as when frame generation was switched off right after it was
    /// reported: it is over, and holds the game no longer. Unless frames are
    /// not told at all: then those were the batch's, and all are counted.
    /// After the batch's first frame, one told nothing is its real frame.
    pub fn handed(&mut self, handed: Option<Handed>) -> Lost {
        let mut lost = Lost::default();
        self.plain = false;
        match handed {
            Some(Handed::Generated { batch, index }) => {
                self.tells = Tells::Yes;
                if self.go_to(batch, &mut lost) && index >= 1 && index <= self.own_generated() {
                    lost.generated += (index - 1).saturating_sub(self.seen);
                    self.seen = index - 1;
                    self.encoded = self.encoded.max(index);
                }
            }
            Some(Handed::Real { batch }) => {
                self.tells = Tells::Yes;
                if self.go_to(batch, &mut lost) {
                    self.real_next(&mut lost);
                }
            }
            None => self.untold(&mut lost),
        }
        lost
    }

    /// Goes on to batch `number`, one waiting or the current one, leaving
    /// those before it. Whether it is there: a frame of another batch is a
    /// plain present.
    fn go_to(&mut self, number: u64, lost: &mut Lost) -> bool {
        if number == self.number {
            return true;
        }
        let Some(ahead) = self.queued.iter().position(|b| b.number == number) else {
            self.plain = true;
            return false;
        };
        for _ in 0..=ahead {
            self.cut(lost);
            if let Some(next) = self.queued.pop_front() {
                self.begin(next, true);
            }
        }
        true
    }

    /// No more frames come before this batch's real one, when that is still
    /// to be presented: what of it never came is `lost`.
    fn cut(&mut self, lost: &mut Lost) {
        if !self.waits() || self.seen >= self.generated {
            return;
        }
        lost.extras += u32::from(self.extra_lost());
        lost.drops += u32::from(self.ask == Ask::Drain);
        lost.generated += self.generated - self.seen;
    }

    /// The present to come shows this batch's real frame.
    fn real_next(&mut self, lost: &mut Lost) {
        self.cut(lost);
        self.seen = self.seen.min(self.encoded);
        self.encoded = self.seen;
    }

    /// The present to come was told nothing.
    fn untold(&mut self, lost: &mut Lost) {
        self.advance();
        if self.tells == Tells::No || self.generated == 0 {
            return;
        }
        if self.seen > 0 {
            if self.tells == Tells::Yes && self.waits() {
                self.real_next(lost);
            }
            return;
        }
        if self.early < MOST_PLAIN {
            self.early += 1;
            self.plain = true;
        } else if self.tells == Tells::Yes {
            self.tells = Tells::Unknown;
            self.plain = true;
            self.cut(lost);
            // Past the place after its real frame.
            self.seen = self.encoded + 2;
        } else {
            self.tells = Tells::No;
            for _ in 0..self.early {
                self.advance();
                self.seen += 1;
            }
        }
    }

    /// Whether this batch's real frame is still to be presented.
    fn waits(&self) -> bool {
        self.generated >= 1 && self.seen <= self.encoded
    }

    /// Begins the next batch waiting once this one's real frame is
    /// presented.
    fn advance(&mut self) {
        if !self.waits()
            && let Some(next) = self.queued.pop_front()
        {
            self.begin(next, true);
        }
        self.name();
    }

    /// Begins `batch`; one not `counted` has no count, and passes through.
    fn begin(&mut self, batch: Reported, counted: bool) {
        // The counts the generator gave, without a refill's extra frame.
        let was = self.generated - u32::from(self.ask == Ask::Refill);
        let given = batch.generated - u32::from(batch.ask == Ask::Refill);
        self.follows = self.counted && self.seen <= self.encoded + 1;
        self.number = batch.number;
        self.start = batch.start;
        self.ask = batch.ask;
        self.ready = batch.ready;
        self.held = batch.held;
        self.frame = None;
        self.counted = counted;
        self.encoded = batch.encoded;
        // The frame shown before this batch's, whose batch was the last or
        // which had none; where it is not known, only the last batch's own.
        let before = self.time_before(batch.start);
        self.previous_named = before.is_some() || (self.follows && self.current.is_some());
        self.previous = before.or(self.current.or(self.estimate).filter(|_| self.follows));
        self.current = None;
        self.estimate = self.previous.zip(self.gap).map(|(p, gap)| p + gap);
        // Paced from its first present when its time can be estimated;
        // otherwise once named ([`Self::name`]).
        self.broken = !(counted && self.estimate.is_some());
        // A new count is a new pace: the old L (4x at 36: 38 ms) can exceed
        // the new limit (2x: 27.8 ms) and would start L again on every real
        // frame until WINDOW frames had aged it out.
        if given != was {
            self.needs.clear();
            self.delay = 0.0;
        }
        // Nor does how early the frames of the old pace came, or came before
        // a pause, tell which of the new ones are late.
        if given != was || !self.follows {
            self.late.clear();
        }
        // The frames the old pace scheduled are still ahead, and this
        // batch's real frame goes after them: under the smaller count's
        // limit it would start L again (4x at 36 to 2x at 72: 20 ms of a
        // 27.8 ms limit already taken).
        self.lead_count = self.generated.max(batch.generated);
        self.generated = batch.generated;
        self.seen = 0;
        self.early = 0;
        self.could = None;
        self.name();
    }

    /// The content time of the frame presented before `PRESENT_START` number
    /// `start`, when both are known.
    fn time_before(&self, start: u64) -> Option<f64> {
        let before = self.starts.get(&start.checked_sub(1)?)?;
        self.times.get(before).copied()
    }

    /// Names this batch's real frame once its start has come, with that
    /// frame's content time: a batch with a count is paced when it has a
    /// gap after the batch before's to divide.
    fn name(&mut self) {
        if self.frame.is_some() {
            return;
        }
        let Some(&frame) = self.starts.get(&self.start) else {
            return;
        };
        self.frame = Some(frame);
        // A frame whose content time is not known keeps its estimate.
        let Some(current) = self.times.get(&frame).copied() else {
            return;
        };
        self.current = Some(current);
        self.broken = match (self.counted, self.previous) {
            (true, Some(previous)) => current <= previous,
            _ => true,
        };
        // The time from a plain frame is no batch's.
        if self.broken || !self.previous_named || !self.follows {
            return;
        }
        if let Some(previous) = self.previous {
            let gap = current - previous;
            self.gap = Some(gap);
            if self.gaps.len() == GAPS {
                self.gaps.pop_front();
            }
            self.gaps.push_back(gap);
        }
    }

    /// A drawable reached the display at `presented` (0: dropped). One the
    /// meter scheduled frees its pending place; any shown one sets the
    /// refresh grid's phase.
    pub fn shown(&mut self, presented: f64, scheduled: bool) {
        if scheduled {
            self.pending = self.pending.saturating_sub(1);
        }
        if presented > 0.0 {
            self.anchor = Some(presented);
        }
    }

    /// The furthest ahead of its present call a frame of this batch may be
    /// scheduled: [`MOST_BATCHES`] batch spans, of the larger count in the
    /// first batch after a change.
    pub fn most_lead(&self) -> f64 {
        MOST_BATCHES * self.span(self.lead_count)
    }

    /// How long a batch of `generated` frames lasts: the refreshes it takes
    /// on screen, or the game's own frame where that is longer, as on a
    /// display faster than the game fills. Its frames are spread over that
    /// long in content and come together, so the delays they need differ by
    /// most of it.
    fn span(&self, generated: u32) -> f64 {
        (f64::from(generated + 1) * self.pace()).max(self.game())
    }

    /// How long the game's own frame takes, as the last [`GAPS`] tell; 0
    /// before any does.
    fn game(&self) -> f64 {
        self.gaps.iter().copied().reduce(f64::min).unwrap_or(0.0)
    }

    /// Whether one frame more in every batch of `generated` would leave no
    /// refresh without a new frame. Not in a game slower than that, nor
    /// under a frame cap below the refresh rate, which leaves refreshes
    /// empty on purpose.
    pub fn fills(&self, generated: u32) -> bool {
        self.pace() <= self.refresh && self.game() <= f64::from(generated + 2) * self.refresh
    }

    /// A present passed through without the meter's schedule, or one that
    /// bypasses the ring (it had no slot): it takes its place in the
    /// batch, and nothing is scheduled.
    pub fn pass(&mut self) -> Decision {
        if std::mem::take(&mut self.plain) {
            return self.beside(What::PassThrough);
        }
        self.advance();
        self.seen += 1;
        let real = self.seen == self.encoded + 1;
        let what = if self.dropped(self.seen, real) {
            What::Dropped
        } else {
            What::PassThrough
        };
        Decision {
            what,
            real,
            index: self.seen,
            generated: self.generated,
            frame: self.frame.unwrap_or(0),
        }
    }

    /// What becomes of a plain present: `what`, with no place in the batch.
    fn beside(&self, what: What) -> Decision {
        Decision {
            what,
            real: false,
            index: 0,
            generated: self.generated,
            frame: 0,
        }
    }

    /// Whether present `index` of this batch is a drained batch's dropped
    /// frame: its last generated one.
    fn dropped(&self, index: u32, real: bool) -> bool {
        self.ask == Ask::Drain && !real && index == self.generated
    }

    /// How far past its own refresh the last scheduled frame went, as the
    /// refreshes before it were taken, in seconds: the game's lead over the
    /// display, when every frame shows one. Its own refresh is the one its
    /// delay gives it, or the first it could make when it was asked for,
    /// where that is later; and it comes after that of the batch's frame
    /// before it, as a batch's frames come nearly together and go one a
    /// refresh.
    ///
    /// Asked for, not presented: a present is held for the very lead it
    /// shows. At 2x two frames may wait in the ring, and one held until the
    /// first of them is copied out finds a single refresh taken before it,
    /// however far ahead the game is: in a sample scene frames came a
    /// refresh or two late for seconds with nothing seen of it. The holds of
    /// the presents before it are left out: how much sooner it would have
    /// come without those is not known, as its batch is made meanwhile.
    ///
    /// For [`LATELY`] after a change of refresh those count too, all since
    /// its batch was reported. The lead a game had at the other refresh is of
    /// no use at this one, and at 2x no frame tells of it by itself: each is
    /// asked for only once the one before it is let go, about a refresh
    /// before its turn. After a change from 60 to 120 Hz a simulated game
    /// stayed four refreshes too far ahead for good. Counted always, they
    /// would take away the frames that hide a game's hitches: with one on the
    /// GPU every 150 frames, 17 refreshes a minute got no new frame instead
    /// of 3.
    pub fn pushed(&self) -> f64 {
        self.pushed
    }

    /// The most refreshes one of the game's frames was late by lately
    /// ([`Late::most`]).
    pub fn latest(&self) -> u32 {
        self.late.most()
    }

    /// A present was held for a ring slot from `from` until `until`: it,
    /// and every frame behind it of the batches reported by then, could
    /// have come that much sooner.
    pub fn held(&mut self, from: f64, until: f64) {
        self.own_hold = until - from;
        let since = |ready: f64| (until - from.max(ready)).max(0.0);
        self.held += since(self.ready);
        for batch in &mut self.queued {
            batch.held += since(batch.ready);
        }
    }

    /// A present call at `now`: pass it through, or present it at a
    /// refresh of its own, after every frame scheduled before it.
    pub fn present(&mut self, now: f64) -> Decision {
        let asked = now - std::mem::take(&mut self.own_hold);
        if std::mem::take(&mut self.plain) {
            let what = self.behind_scheduled(now);
            return self.beside(what);
        }
        self.advance();
        self.seen += 1;
        let index = self.seen;
        let generated = self.generated;
        let real = index == self.encoded + 1;
        let frame = self.frame.unwrap_or(0);
        let decision = |what| Decision {
            what,
            real,
            index,
            generated,
            frame,
        };
        if self.dropped(index, real) {
            return decision(What::Dropped);
        }
        let Some(anchor) = self.anchor else {
            return decision(What::PassThrough);
        };
        if self.refresh <= 0.0 {
            return decision(What::PassThrough);
        }
        let Some((content, named)) = self.content_of(index, real) else {
            return decision(self.after_scheduled(anchor, now));
        };
        self.follow_queue();
        // The earliest refresh whose copy-out has not begun.
        let earliest = self.slot(anchor, now + self.ahead);
        let ((last, ideal), refresh) = (self.last_on_grid(anchor), self.refresh);
        // An estimated time is no measure of the delay a frame needs.
        if named {
            // From the present as it would have come with none held since
            // the batch was reported: a hold for a slot is the wait L itself
            // makes (frames waiting in the ring for their delay). Counted in
            // L, it would keep L, and the game a batch ahead, for good.
            //
            // To the instant, not the refresh after it: content time and L
            // are rounded up to a refresh together, below. With the need
            // rounded up too, L would put the frame that begins soonest after
            // a refresh right on one, and all the others, begun a little
            // later, a refresh further on: in a sample scene held to the
            // display, nearly every frame a refresh late.
            let need = now - self.held + self.ahead - content;
            // In time for the refresh after the last frame's, it leaves none
            // without a new frame, and more delay would only show every
            // frame later.
            let in_time = last.is_some_and(|last| !past(earliest - last, refresh));
            let need = if in_time && !self.needs.is_empty() {
                need.min(self.delay)
            } else {
                need
            };
            self.need(need, frame);
        }
        // The frame's time: no earlier than it can be shown, and about a
        // pace after the last frame's time; then the first refresh at or
        // after it, never one already taken.
        let apart = self.apart();
        let place = |t: f64| {
            let t = ideal.map_or(t, |i| t.max(i + apart));
            let at = next_refresh(anchor, refresh, t);
            (t, last.map_or(at, |last| at.max(last + refresh)))
        };
        let due = (content + self.delay).max(earliest);
        let (mut time, mut at) = place(due);
        if past(at - now, self.most_lead()) {
            self.needs.clear();
            self.delay = 0.0;
            self.restarts += 1;
            (time, at) = place(earliest);
        }
        // A refilled batch's extra frame goes on the slot before it: two
        // frames for one refresh queue one more. The frames after it are
        // placed from the frame before it, so its real frame keeps its slot.
        let extra = self.ask == Ask::Refill && !real && index == generated;
        if let Some(last) = last {
            if extra {
                at = last;
                time = ideal.unwrap_or(time);
            } else {
                let soonest = self.slot(anchor, asked + self.ahead);
                let early = ((last - soonest) / refresh).round() as i64;
                self.late.came(now, early, self.ring as u32 + DRAWABLES);
            }
        }
        let own = self.slot(anchor, due);
        if std::mem::take(&mut self.changed) {
            self.left_until = now + LATELY;
        }
        let asked = if now < self.left_until {
            now - self.held
        } else {
            asked
        };
        let unheld = self.slot(anchor, (content + self.delay).max(asked + self.ahead));
        // The batch's frames before it go first, one a refresh.
        let could = self.could.map_or(unheld, |before| {
            unheld.max(if extra { before } else { before + refresh })
        });
        self.pushed = at - could;
        self.could = Some(could);
        // With a refresh free before its slot, it would be shown there if it
        // came sooner.
        let behind = last.is_some_and(|last| !past(at - last, refresh));
        self.copy_out_for(if behind { own.min(at) } else { at });
        if self.in_ring(now) >= self.ring {
            self.overflow += 1;
        }
        self.copies.push_back(Waiting {
            copied: copy_start(at, self.ahead),
            extra,
        });
        self.most_in_ring = self.most_in_ring.max(self.copies.len());
        self.last = Some(at);
        self.ideal = Some(time);
        self.pending += 1;
        decision(What::PresentAt(at))
    }

    /// The content time of this batch's present `index` and whether it is
    /// from named frames alone; None when the batch is not paced (no count,
    /// no time to estimate, generation off, or a present past its real
    /// frame).
    fn content_of(&self, index: u32, real: bool) -> Option<(f64, bool)> {
        if self.broken || self.generated == 0 || index > self.encoded + 1 {
            return None;
        }
        let previous = self.previous?;
        let (current, named) = match self.current {
            Some(current) => (current, self.previous_named),
            None => (self.estimate?, false),
        };
        // A drained batch's shown generated frames split the gap one fewer
        // ways (the generator's retimed phases); a refilled batch's count
        // has its extra frame already.
        let ways = self.generated + u32::from(self.ask != Ask::Drain);
        let content = if real {
            current
        } else {
            previous + (current - previous) * f64::from(index) / f64::from(ways)
        };
        Some((content, named))
    }

    /// A present passed through at `now` (the window looks hidden): at once,
    /// unless frames scheduled before it are still to be shown; then on the
    /// refresh after the last of them, so it never overtakes one. Without
    /// a known refresh there is no grid to place it on, and it goes at once.
    pub fn behind_scheduled(&mut self, now: f64) -> What {
        match self.anchor {
            Some(anchor) if self.refresh > 0.0 => self.after_scheduled(anchor, now),
            _ => What::PassThrough,
        }
    }

    /// When a frame shown at once, outside the ring, no longer overtakes
    /// one scheduled before it: the start of a copy-out for the last slot
    /// scheduled, while it is still ahead of `now`; else `now`.
    pub fn overtakes_until(&mut self, now: f64) -> f64 {
        self.in_ring(now);
        self.copies.back().map_or(now, |last| last.copied.max(now))
    }

    /// A present the meter does not pace at `now`: through at once, unless
    /// that would put it on or before a refresh a frame is already
    /// scheduled for; then on the refresh after the last scheduled, so no
    /// frame is ever shown before one presented ahead of it.
    fn after_scheduled(&mut self, anchor: f64, now: f64) -> What {
        let earliest = self.slot(anchor, now + self.ahead);
        let (last, _) = self.last_on_grid(anchor);
        let Some(last) = last.filter(|&last| earliest <= last) else {
            return What::PassThrough;
        };
        let at = last + self.refresh;
        self.copies.push_back(Waiting {
            copied: copy_start(at, self.ahead),
            extra: false,
        });
        self.most_in_ring = self.most_in_ring.max(self.copies.len());
        self.last = Some(at);
        self.pushed = 0.0;
        self.copy_out_for(at);
        self.ideal = Some(at);
        self.pending += 1;
        What::PresentAt(at)
    }

    /// Frames waiting in the ring at `now`: those whose copy-out, its lead
    /// before their slot, is still ahead.
    fn in_ring(&mut self, now: f64) -> usize {
        while self.copies.front().is_some_and(|w| w.copied <= now) {
            self.copies.pop_front();
        }
        self.copies.len()
    }

    /// The last slot, and the last frame's time with it, moved onto the
    /// refreshes as the newest shown frame puts them.
    ///
    /// The display's refresh is not quite the one told: 3 millionths shorter,
    /// measured at 144 Hz. Slots each counted on from the last leave the
    /// display's, by 0.2 ms in a minute, and take that from every copy-out's
    /// lead. And a time that was on a refresh comes to be past it: rounded
    /// up, it would leave that refresh empty.
    fn last_on_grid(&self, anchor: f64) -> (Option<f64>, Option<f64>) {
        let Some(last) = self.last else {
            return (None, self.ideal);
        };
        let on = nearest_refresh(anchor, self.refresh, last);
        (Some(on), self.ideal.map(|ideal| ideal + (on - last)))
    }

    /// The first refresh at or after `t`.
    fn slot(&self, anchor: f64, t: f64) -> f64 {
        next_refresh(anchor, self.refresh, t)
    }

    /// Records how late a frame of `batch` would be if shown at its content
    /// time, and sets L by the last [`WINDOW`] frames: raised to what two of
    /// their batches had, and kept while one still does. One batch alone is
    /// late whatever L becomes, and L raised for it would show every frame
    /// of the window later. Lowered while a batch like the two is still
    /// remembered, L would go up again with the next, over and over in a
    /// game that has such frames now and then, and each time it grows a
    /// refresh gets no new frame.
    ///
    /// A hitch's are left out: more than a batch's span ([`Meter::span`])
    /// past the least that any of the last [`RECENT`] frames needed. The
    /// ring holds a batch, so no steady delay is longer than that past it.
    /// How long a frame takes from its start to its present is the game's
    /// own, and tells no hitch: at 4x on a 36 base in a sample scene, a
    /// batch and a half.
    ///
    /// Left out once, a frame stays out. That least moves a refresh up and
    /// down from frame to frame, and a hitch's frame near the limit, let
    /// back in and left out again, would move L each time for as long as it
    /// is remembered. Only where the least itself is one left out does the
    /// game take that long for good, and the last [`RECENT`] are judged
    /// anew.
    fn need(&mut self, late: f64, batch: u64) {
        let new = Need {
            late,
            batch,
            hitch: false,
        };
        self.needs.push_back(new);
        if self.needs.len() > WINDOW {
            self.needs.pop_front();
        }
        let recent = self.needs.len().saturating_sub(RECENT)..;
        let least = self
            .needs
            .range(recent.clone())
            .copied()
            .reduce(|a, b| if b.late < a.late { b } else { a })
            .unwrap_or(new);
        if least.hitch {
            for need in self.needs.range_mut(recent) {
                need.hitch = false;
            }
        }
        let most = least.late + self.span(self.own_generated());
        for need in &mut self.needs {
            need.hitch |= past(need.late, most);
        }
        let steady = || self.needs.iter().filter(|need| !need.hitch);
        let most = steady()
            .max_by(|a, b| a.late.total_cmp(&b.late))
            .copied()
            .unwrap_or(least);
        // One batch alone known, its own.
        let two = steady()
            .filter(|need| need.batch != most.batch)
            .map(|need| need.late)
            .reduce(f64::max)
            .unwrap_or(most.late);
        self.delay = self.delay.min(most.late).max(two);
    }
}

/// The fewest generated frames a drained batch has: with one, its real
/// frame alone would be left.
pub const DRAINED_LEAST: u32 = 2;

/// Whether a batch of `generated` frames before its real frame can be
/// drained. The generator asks it before it retimes a batch, so it never
/// drains one the meter places as it comes.
pub fn drainable(generated: u32) -> bool {
    generated >= DRAINED_LEAST
}

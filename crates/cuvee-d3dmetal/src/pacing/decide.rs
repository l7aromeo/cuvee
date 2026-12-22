//! One swap chain's pacing: the meter and the vsync queue together, and
//! the fate of each frame D3DMetal presents.
//!
//! The meter places paced frames, whatever present interval the game
//! passes: games turn their own vsync off while frame generation is on and
//! leave pacing to the driver, which under D3DMetal nothing else does.
//! With vsync (a present interval of 1 or more) a frame the meter passes
//! through gets the queue's next slot instead; a slot the meter placed
//! counts as queued.
//!
//! A window that is covered or minimized confirms no slot: its frames come
//! back never shown (presentedTime 0), or not at all. Holding the game
//! there would only stall it, so the pacer passes every present through
//! until a frame is shown again.

#[cfg(test)]
mod tests;

use super::drain::{Ask, Depth, Drain, Spacing};
use super::fifo::Fifo;
use super::handed::Handed;
use super::lead::Lead;
use super::meter::{Decision, Lost, Meter, What, drainable};
use super::ring::{MOST_SLOTS, SYNCED_WAIT, full_wait};
use super::screen::Screen;
use super::skips::Skips;
use super::sleep::Sleep;
use super::{copy_start, refresh_or_default};
use std::collections::VecDeque;
use std::fmt::{self, Display, Formatter};

/// Scheduled frames in a row shown with presentedTime 0 after which the
/// window counts as covered: a whole ring at 8x ([`MOST_SLOTS`]), so a few
/// frames lost in a hitch never turn pacing off.
pub const HIDDEN_AFTER: u32 = MOST_SLOTS as u32;
/// Presents since the last report of a shown frame past which the window
/// counts as minimized (Core Animation reports none): twice the most a
/// steady run has in flight, a full ring at 8x plus the layer's drawables.
pub const SILENT_MOST: usize = 2 * MOST_SLOTS;
/// How long a hold is at least for the game to have waited for the display,
/// in seconds: more than it takes to let one that need not wait go on.
const LEAST_WAIT: f64 = 0.0005;
/// Placed frames remembered with their content slots until shown: as many
/// as can be in flight, a full ring at 8x and Core Animation's queue.
const MOST_PLACED: usize = 2 * MOST_SLOTS;
/// The environment variable that picks the [`Mode`] until the app's
/// setting comes: `paced` or `uncapped`, paced when absent.
pub const PACING_ENV: &str = "CUVEE_MFG_PACING";

/// How frames are shown while frame generation is on: the player's choice,
/// as V-Sync is in NVIDIA's settings on Windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Every frame on a refresh of its own, none dropped, the game held to
    /// N frames a refresh (or to its Reflex target).
    #[default]
    Paced,
    /// Every present goes out as made, never held: V-Sync off. Under
    /// D3DMetal it costs real frames (60 at 2x fell to 41 at 4x in a game
    /// on 144 Hz), and frames tear.
    Uncapped,
}

impl Mode {
    /// The mode a [`PACING_ENV`] value names: paced when there is none,
    /// None for a value that names no mode.
    pub fn from_setting(value: Option<&str>) -> Option<Self> {
        match value {
            None | Some("paced") => Some(Self::Paced),
            Some("uncapped") => Some(Self::Uncapped),
            Some(_) => None,
        }
    }
}

/// What becomes of one frame D3DMetal presented.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fate {
    /// Copy it out and present it as soon as it is rendered, behind the
    /// frames still to be copied out ([`Go`](super::presenter::Go)).
    CopyNow,
    /// Copy it out at `copy_at` ([`Meter::copy_at`]), to be shown at the
    /// refresh at `slot`.
    CopyAt { copy_at: f64, slot: f64 },
    /// Not shown: a drained batch's dropped frame ([`Drain`]). Its ring
    /// drawable is free at once.
    Drop,
}

/// Whether pacing holds a layer's game, and why not: what the trace says of
/// the layer, once each time it changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// Held, in Reflex's `Sleep` or at its presents, for `generated` frames
    /// before each real one.
    Holds {
        generated: u32,
        sleeps: bool,
    },
    NoBatch,
    Uncapped,
    NoRefresh,
    Hidden,
    Settling,
}

impl Display for Said {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let why = match self {
            Self::Holds { generated, sleeps } => {
                let at = if *sleeps {
                    "held in Reflex's sleep"
                } else {
                    "no Reflex sleep: holding at present"
                };
                return write!(
                    f,
                    "pacing holds the game: {generated} generated frames per real frame, each on a refresh of its own; {at}"
                );
            }
            Self::NoBatch => "no frame generation batch yet",
            Self::Uncapped => "uncapped",
            Self::NoRefresh => "the screen's refresh rate is not known",
            Self::Hidden => "the window shows nothing",
            Self::Settling => "the batches are not steady yet",
        };
        write!(f, "pacing passes frames through: {why}")
    }
}

/// The pacing of one swap chain.
#[derive(Clone, Debug, Default)]
pub struct Pacer {
    meter: Meter,
    fifo: Fifo,
    lead: Lead,
    sleep: Sleep,
    interval: u32,
    screen: Screen,
    mode: Mode,
    /// Scheduled frames in a row shown with presentedTime 0.
    unseen: u32,
    /// Presents since the last report of a shown frame.
    silent: usize,
    drain: Drain,
    /// The drain's depth as set.
    depth: Depth,
    /// The frames placed and not yet shown, oldest first: the slot each
    /// was placed at and its content slot, [`Meter::pushed`] before it,
    /// which the drain counts lateness from.
    placed: VecDeque<(f64, f64)>,
    /// The drained batch under way, by its number, and the content slot of
    /// the frame before it.
    drained_from: Option<(u64, f64)>,
    skips: Skips,
    /// Whether there was a batch at the last present ([`Meter::generating`]).
    generating: bool,
    /// Presents since the game last had to wait for the display.
    unheld: usize,
}

impl Pacer {
    /// macOS tells `refresh` of the window's screen, in seconds, or None:
    /// the refresh pacing goes by, unless the screen is seen to take fewer
    /// frames ([`Screen`]).
    pub fn display(&mut self, refresh: Option<f64>) {
        self.screen.tell(refresh);
        self.refresh_changed();
    }

    /// The refresh macOS tells, and the one the screen takes frames at.
    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    /// The refresh to pace by may be another.
    fn refresh_changed(&mut self) {
        // With none known nothing is active, and slots are placed by 60 Hz.
        let refresh = self.screen.refresh().unwrap_or(0.0);
        if refresh.to_bits() != self.meter.refresh().to_bits() {
            self.start_over();
        }
        self.depth_changed();
        self.meter.display(refresh);
        self.fifo.display(refresh);
        self.lead_changed();
    }

    /// A scheduled copy-out took `seconds`
    /// ([`copy_time`](super::lead::copy_time)): later ones start as far
    /// ahead as the slowest needs.
    pub fn copied(&mut self, seconds: f64) {
        self.lead.copied(seconds);
        self.lead_changed();
    }

    /// How far before the refresh it is for a copy-out starts, in seconds.
    pub fn ahead(&self) -> f64 {
        self.lead.ahead(refresh_or_default(self.screen.refresh()))
    }

    /// The copy-outs' lead and whether they need more than a lead may be.
    pub fn lead(&self) -> &Lead {
        &self.lead
    }

    fn lead_changed(&mut self) {
        let ahead = self.ahead();
        self.meter.set_ahead(ahead);
        self.fifo.set_ahead(ahead);
    }

    /// The game's present interval: 0 without vsync.
    pub fn set_interval(&mut self, interval: u32) {
        self.interval = interval;
    }

    pub fn interval(&self) -> u32 {
        self.interval
    }

    /// The swap chain's `SetMaximumFrameLatency`.
    pub fn set_latency(&mut self, frames: u32) {
        self.fifo.set_latency(frames);
    }

    pub fn latency(&self) -> u32 {
        self.fifo.latency()
    }

    /// The ring's slots.
    pub fn set_ring(&mut self, slots: usize) {
        self.meter.set_ring(slots);
    }

    /// Real frame `frame`'s `SIMULATION_START` at `t`: its content time,
    /// and where the frame [`Pacer::wake_at`] gave a time began.
    pub fn content(&mut self, frame: u64, t: f64) {
        self.sleep.began(t, self.meter.refresh());
        self.meter.content(frame, t);
    }

    /// `PRESENT_START` number `number` presented real frame `frame`.
    pub fn start(&mut self, number: u64, frame: u64) {
        self.meter.start(number, frame);
    }

    /// Batch `number`, named by `PRESENT_START` number `start`, was reported
    /// at `ready`, its first encode, with `generated` frames before its real
    /// frame, as the generator makes them.
    pub fn batch(&mut self, number: u64, start: u64, generated: u32, ready: f64) {
        self.meter.batch(number, start, generated, ready);
        self.drain.batch(self.meter.fills(generated));
    }

    /// Frame generation stopped (its feature was let go), or its batches
    /// were lost: nothing is paced until the next batch.
    pub fn ended(&mut self) {
        self.meter.ended();
        self.start_over();
    }

    /// The drain starts over from Core Animation's own refresh: what it read
    /// and asked for tells nothing of the frames that come once frame
    /// generation is back, or at refreshes of another length.
    fn start_over(&mut self) {
        self.drain.reset();
        self.skips = Skips::default();
        self.drained_from = None;
        self.generating = false;
    }

    /// A present was decided. Past the last batch, frame generation has
    /// stopped without a word, as when a game switches it off in a menu or
    /// Streamline stops evaluating while the window is not active.
    fn decided(&mut self) {
        let generating = self.meter.generating();
        if self.generating && !generating {
            self.start_over();
        }
        self.generating = generating;
    }

    /// What to set the generator's ask for its next batch to
    /// ([`Drain::signal`]): a drain while frames reach the screen later
    /// than Core Animation and the spare make them, a refill while the
    /// spare is used up. Where the game's clock does either, the generator
    /// is asked nothing.
    pub fn drain_signal(&mut self) -> Option<Ask> {
        if self.clocked() {
            let refreshes = self.drain.by_clock();
            if refreshes != 0 {
                self.sleep.shift(refreshes);
            }
        }
        self.drain.signal()
    }

    /// Whether the game's clock drains and refills ([`Drain::by_clock`]):
    /// that of a game held in Reflex's `Sleep` whose batches cannot be
    /// retimed. Not under a frame cap below the refresh rate: that leaves
    /// slots empty all the time, so nothing stays queued, and a refill
    /// would have the game run past its cap.
    fn clocked(&self) -> bool {
        self.holds()
            && self.sleeps()
            && !drainable(self.meter.own_generated())
            && self.meter.pace() <= self.meter.refresh()
    }

    /// The generator retimed the latest batch reported as `ask`ed: drained
    /// or refilled. Whether the batch is, or was too short for it.
    pub fn asked(&mut self, ask: Ask) -> bool {
        let taken = self.meter.ask(ask);
        if taken {
            self.drain.taken(ask);
        } else {
            self.drain.refused();
        }
        taken
    }

    /// The latest batch's drain or refill is called off: the generator
    /// could not retime it, so its frames are shown as always.
    pub fn called_off(&mut self) {
        let _ = self.meter.ask(Ask::Nothing);
        self.drain.cancelled();
    }

    /// A scheduled frame for `slot` reached the screen at `presented`: the
    /// drain reads it from its content slot.
    pub fn reached(&mut self, slot: f64, presented: f64) {
        let content = match self
            .placed
            .iter()
            .position(|&(at, _)| at.to_bits() == slot.to_bits())
        {
            Some(i) => {
                let content = self.placed[i].1;
                // Frames placed before it and not reported are never shown.
                self.placed.drain(..=i);
                content
            }
            None => slot,
        };
        self.drain.reached(content, presented, self.meter.refresh());
    }

    /// The content slot of the frame placed at `at`, the latest such; `at`
    /// itself when none is remembered.
    fn content_slot(&self, at: f64) -> f64 {
        self.placed
            .iter()
            .rev()
            .find(|&&(placed, _)| placed.to_bits() == at.to_bits())
            .map_or(at, |&(_, content)| content)
    }

    /// The latest frame placed: its slot and its content slot.
    pub fn placed_last(&self) -> Option<(f64, f64)> {
        self.placed.back().copied()
    }

    /// Remembers a frame placed at `at` with content slot `content`.
    fn place(&mut self, at: f64, content: f64) {
        if self.placed.len() == MOST_PLACED {
            self.placed.pop_front();
        }
        self.placed.push_back((at, content));
    }

    pub fn drain(&self) -> &Drain {
        &self.drain
    }

    pub fn set_drain_spacing(&mut self, spacing: Spacing) {
        self.drain.set_spacing(spacing);
    }

    pub fn set_drain_depth(&mut self, depth: Depth) {
        self.depth = depth;
        self.depth_changed();
    }

    /// The drain goes as deep as set, but on a held screen it always leaves
    /// the spare: by the frames that wait there the screen shows that it
    /// still is held ([`Screen`]).
    fn depth_changed(&mut self) {
        let held = self.screen.held().is_some();
        self.drain
            .set_depth(if held { Depth::Spare } else { self.depth });
    }

    /// The latest batch had another generated frame encoded.
    pub fn encoded(&mut self) {
        self.meter.encoded();
    }

    /// The current batch's extra frame is not there to present after its
    /// last generated frame ([`Meter::extra_lost`]): the batch ends on its
    /// real frame, and its refill is owed again.
    pub fn extra_lost(&mut self) {
        if self.meter.extra_lost() {
            self.drain.cancelled();
        }
    }

    /// The present of D3DMetal's about to be decided shows `handed`, or was
    /// told nothing ([`Meter::handed`]). A refilled batch that loses its
    /// extra frame is owed its refill again, and a drained batch whose frame
    /// to drop never came has had its drop: the frame is not shown either
    /// way.
    pub fn handed(&mut self, handed: Option<Handed>) -> Lost {
        let lost = self.meter.handed(handed);
        for _ in 0..lost.extras {
            self.drain.cancelled();
        }
        for _ in 0..lost.drops {
            self.drain
                .dropped(self.meter.last().map(|at| self.content_slot(at)));
        }
        lost
    }

    /// A present that bypasses the ring. At a drained batch's dropped
    /// place it is shown all the same, and the drain is told its batch is
    /// done: a round that waited for a drop that never came would never
    /// end, and nothing would be drained after it.
    pub fn skip(&mut self) {
        if self.meter.pass().what == What::Dropped {
            self.drain.dropped(self.meter.last());
        }
        self.decided();
    }

    /// Tells the drain where a refilled batch's extra frame went, once the
    /// meter has placed `decision`: its last generated frame, which Cuvee
    /// presents. The meter's last slot is the one it went to, or where the
    /// last scheduled frame is when it goes at once.
    fn note_extra(&mut self, decision: Decision) {
        if self.meter.refilled() && !decision.real && decision.index == decision.generated {
            let at = self
                .meter
                .last()
                .map_or(f64::MIN, |at| self.content_slot(at));
            self.drain.added(at);
        }
    }

    /// D3DMetal presented a frame of the ring at `now`.
    pub fn present(&mut self, now: f64) -> (Fate, Decision) {
        let decided = self.decide(now);
        self.decided();
        decided
    }

    fn decide(&mut self, now: f64) -> (Fate, Decision) {
        self.silent = self.silent.saturating_add(1);
        self.unheld = self.unheld.saturating_add(1);
        if self.interval == 0 {
            self.meter.follow_queue();
        }
        if self.passes() {
            let mut decision = self.meter.pass();
            if decision.what == What::Dropped {
                self.drain
                    .dropped(self.meter.last().map(|at| self.content_slot(at)));
                return (Fate::Drop, decision);
            }
            decision.what = self.meter.behind_scheduled(now);
            if let What::PresentAt(at) = decision.what {
                self.place(at, at);
            }
            self.note_extra(decision);
            let fate = match decision.what {
                What::PassThrough => Fate::CopyNow,
                What::PresentAt(slot) => Fate::CopyAt {
                    copy_at: self.meter.copy_at(),
                    slot,
                },
                What::Dropped => Fate::Drop,
            };
            return (fate, decision);
        }
        let before = self.meter.last().map(|at| self.content_slot(at));
        let decision = self.meter.present(now);
        if let What::PresentAt(at) = decision.what {
            self.place(at, at - self.meter.pushed());
            self.drain.keep(self.meter.latest());
        }
        if let (What::PresentAt(at), Some(before)) = (decision.what, before) {
            self.placed_after(before, self.content_slot(at), decision);
        }
        if decision.what == What::Dropped {
            self.drain
                .dropped(self.meter.last().map(|at| self.content_slot(at)));
        }
        self.note_extra(decision);
        let (copy_at, ahead) = (self.meter.copy_at(), self.ahead());
        let fate = settle(decision, copy_at, &mut self.fifo, self.interval, now, ahead);
        if let (What::PassThrough, Fate::CopyAt { copy_at, slot }) = (decision.what, fate) {
            self.meter.queue_placed(slot, copy_at);
        }
        (fate, decision)
    }

    /// Tells the drain what the frame of `decision`, placed with content
    /// slot `content` after one with `before`, makes of the slots between
    /// them: those left empty for good, and the hole of a drained batch. A
    /// plain one goes right after the last scheduled, and leaves none.
    fn placed_after(&mut self, before: f64, content: f64, decision: Decision) {
        if decision.index == 0 {
            return;
        }
        let (drained, number) = (self.meter.drained(), self.meter.number());
        // Its first frame shown, which is not its first when that never
        // came.
        if drained && !decision.real && self.drained_from.is_none_or(|(of, _)| of != number) {
            self.drained_from = Some((number, before));
        }
        if decision.real
            && let Some((of, from)) = self.drained_from.take()
            && of == number
        {
            self.drain.hole(from, content);
        }
        self.skips
            .placed(((content - before) / self.meter.refresh()).round() as i64);
        // A drained batch leaves one slot empty among its frames, and a
        // refilled batch's extra frame shares one: the drain's own, set
        // right at the batch's real frame.
        let own = i64::from(drained) - i64::from(self.meter.refilled());
        if own != 0 && !decision.real {
            return;
        }
        self.skips.own(own);
        let empty = self.skips.lasting();
        if empty > 0 {
            self.drain.gap(before, content, empty);
        }
    }

    /// A drawable reached the display at `presented` (0: dropped);
    /// `scheduled` when the presenter placed it, and its copy-out ended at
    /// `ready`, None where that is not known. Only one that was placed tells
    /// by its wait what the screen takes: any other went out behind however
    /// many there were.
    pub fn shown(&mut self, presented: f64, scheduled: bool, ready: Option<f64>) {
        self.silent = 0;
        if presented > 0.0 {
            self.unseen = 0;
        } else if scheduled {
            self.unseen = self.unseen.saturating_add(1);
        }
        let ready = ready.filter(|_| scheduled);
        if self.screen.shown(ready, presented, self.waits()) {
            self.refresh_changed();
        }
        let refreshed = self.screen.refreshed().unwrap_or(0.0);
        self.meter.shown(refreshed, scheduled);
        self.fifo.shown(refreshed);
    }

    /// Whether the game had to wait for the display within its last two
    /// frames, in Reflex's `Sleep` or at a present: it makes them faster than
    /// they are shown.
    fn waits(&self) -> bool {
        self.unheld <= 2 * (self.meter.own_generated() as usize + 1)
    }

    /// The game is let go at `until`, asked to go on at `from`.
    fn let_go(&mut self, from: f64, until: f64) {
        if until - from > LEAST_WAIT {
            self.unheld = 0;
        }
    }

    /// Whether the window confirms no slot: covered (frames shown with
    /// presentedTime 0) or minimized (no frame reported).
    pub fn hidden(&self) -> bool {
        self.unseen >= HIDDEN_AFTER || self.silent > SILENT_MOST
    }

    /// Whether the game is held to the display: frame generation paced in
    /// a window that shows its frames.
    pub fn holds(&self) -> bool {
        self.mode == Mode::Paced && !self.hidden() && self.meter.pacing()
    }

    /// What the trace says of the layer now. A refilled batch is said as
    /// the batches around it: its extra frame has no refresh of its own.
    pub fn said(&self) -> Said {
        let generated = self.meter.own_generated();
        if self.holds() {
            Said::Holds {
                generated,
                sleeps: self.sleeps(),
            }
        } else if generated == 0 {
            Said::NoBatch
        } else if self.mode == Mode::Uncapped {
            Said::Uncapped
        } else if self.screen.refresh().is_none() {
            Said::NoRefresh
        } else if self.hidden() {
            Said::Hidden
        } else {
            Said::Settling
        }
    }

    /// Whether presents go out as made, without the meter or the queue: in
    /// a window that shows nothing, and for frame generation uncapped. A
    /// frame the meter scheduled before still goes first.
    fn passes(&self) -> bool {
        self.hidden() || (self.mode == Mode::Uncapped && self.meter.pacing())
    }

    /// When a frame shown at once outside the ring (Core Animation's own
    /// drawable, handed out when no slot frees) no longer overtakes a frame
    /// scheduled before it, at or after `now`.
    pub fn own_drawable_at(&mut self, now: f64) -> f64 {
        self.meter.overtakes_until(now)
    }

    /// When a `nextDrawable` asked at `asked` stops waiting for a ring slot
    /// and hands out Core Animation's own drawable, as seen at `now`: after
    /// the full wait ([`full_wait`]), and not while a frame scheduled
    /// before it still waits to be copied out, which that drawable,
    /// shown as soon as it is presented, would overtake. The scheduled
    /// times are on the clock, so a copy-out that never starts (a GPU
    /// hang, a window closed) does not count here; and the game never waits
    /// for a slot past [`SYNCED_WAIT`], however far ahead a frame was
    /// scheduled. A copy-out that runs late is waited for after that, before
    /// the drawable is handed out ([`Go`](super::presenter::Go)).
    pub fn slot_deadline(&mut self, asked: f64, now: f64) -> f64 {
        let held = self.holds() || self.interval >= 1;
        let scheduled = self.own_drawable_at(now).min(asked + SYNCED_WAIT);
        (asked + full_wait(held, self.screen.refresh())).max(scheduled)
    }

    /// When the game's next present at `now` may go on: while frame
    /// generation is paced, once a ring slot is free, so N frames a batch
    /// never outrun the display; with vsync, also once the queue holds
    /// fewer than the latency; at once otherwise.
    ///
    /// Without both, a frame still goes behind those scheduled before it,
    /// the last of frame generation's or of a vsync turned off. The one
    /// after it waits until its copy-out starts. A game faster than the
    /// display, let on, would put each frame behind the one before and stay
    /// the whole ring behind for as long as it was that fast.
    pub fn free_at(&mut self, now: f64) -> f64 {
        if self.passes() {
            return now;
        }
        let mut free = now;
        if self.interval >= 1 {
            free = self.fifo.free_at(now);
        }
        if self.meter.pacing() {
            free = free.max(self.meter.room_at(now));
        } else if self.interval == 0 && !self.meter.generating() {
            free = self.own_drawable_at(now);
        }
        free
    }

    /// The game asks at `now`, in Reflex's `Sleep`, when its next frame
    /// may begin: while it is held, a batch span on screen (N frames at
    /// the pace) after its last one began, so each frame of every batch
    /// gets a refresh of its own; at once otherwise (uncapped, a hidden
    /// window, no steady batches). A refilled batch's extra frame shares
    /// a refresh and adds none to the span: held a refresh longer, the
    /// game would leave the slot empty that uses the refill's spare up.
    pub fn wake_at(&mut self, now: f64) -> f64 {
        let span = self
            .holds()
            .then(|| f64::from(self.meter.own_generated() + 1) * self.meter.pace());
        if !self.sleeps() {
            // Held at its presents until now, the game made up for every
            // frame dropped, and the drain took its lead for the floor.
            self.drain.reset();
        }
        if self.sleep.shifting() {
            self.drain.read_anew();
        }
        self.meter.set_sleeps();
        let wake = self.sleep.wake(now, span, self.meter.refresh());
        // Under a cap below the refresh rate the game waits for that.
        if self.meter.pace() <= self.meter.refresh() {
            self.let_go(now, wake);
        }
        wake
    }

    /// A present was held for a ring slot from `from` until `until`: the
    /// meter's delay leaves the hold out ([`Meter::held`]).
    pub fn held(&mut self, from: f64, until: f64) {
        self.meter.held(from, until);
        self.let_go(from, until);
    }

    /// Whether the game holds itself through Reflex's `Sleep`: one that
    /// never asked is held at its presents alone.
    pub fn sleeps(&self) -> bool {
        self.sleep.asked()
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The frame rate Streamline asks for in `SetReflexSync` (a game's cap
    /// through Reflex), None or 0 for none: paced frames are shown at the
    /// lower of it and the refresh, as a driver does.
    pub fn set_target(&mut self, rate: Option<f64>) {
        self.meter.set_target(rate);
    }

    pub fn meter(&self) -> &Meter {
        &self.meter
    }

    pub fn fifo(&self) -> &Fifo {
        &self.fifo
    }
}

/// The fate of a frame the meter decided on at `now`, copied out at
/// `copy_at` where it scheduled it, with the queue at `interval` and
/// copy-outs `ahead` of their slots.
fn settle(
    decision: Decision,
    mut copy_at: f64,
    fifo: &mut Fifo,
    interval: u32,
    now: f64,
    ahead: f64,
) -> Fate {
    let mut what = decision.what;
    if interval >= 1 {
        let unpaced = match what {
            What::PresentAt(at) => {
                fifo.placed(at);
                false
            }
            What::PassThrough => true,
            What::Dropped => false,
        };
        if unpaced && let Some(at) = fifo.place(now + ahead, interval) {
            what = What::PresentAt(at);
            copy_at = copy_start(at, ahead);
        }
    }
    match what {
        What::Dropped => Fate::Drop,
        What::PassThrough => Fate::CopyNow,
        What::PresentAt(slot) => Fate::CopyAt { copy_at, slot },
    }
}

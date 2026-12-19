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

use super::fifo::Fifo;
use super::lead::Lead;
use super::meter::{Decision, Meter, What};
use super::ring::MOST_SLOTS;
use super::sleep::Sleep;
use super::{copy_start, refresh_or_default};

/// Scheduled frames in a row shown with presentedTime 0 after which the
/// window counts as covered: a whole ring at 8x ([`MOST_SLOTS`]), so a few
/// frames lost in a hitch never turn pacing off.
pub const HIDDEN_AFTER: u32 = MOST_SLOTS as u32;
/// Presents since the last report of a shown frame past which the window
/// counts as minimized (Core Animation reports none): twice the most a
/// steady run has in flight, a full ring at 8x plus the layer's drawables.
pub const SILENT_MOST: usize = 2 * MOST_SLOTS;
/// The longest a batch's first present waits for the marker that names
/// it, in refreshes past when it could go on otherwise (its ring slot
/// free): one. The marker comes as the game goes into its next `Sleep`, up
/// to 4.8 ms after the slot freed in a sample scene at 144 Hz (6.9 ms a
/// refresh), and the frame waits in the ring for its copy-out anyway.
pub const NAME_WAIT: f64 = 1.0;
/// How often a present waiting for its batch's name looks again, in
/// seconds: a quarter of a millisecond, small beside a refresh (6.9 ms at
/// 144 Hz) and the copy-out's lead.
pub const NAME_LOOK: f64 = 0.000_25;
/// Batches in a row whose first present came before their name after
/// which presents stop waiting for names: three, so one late marker in a
/// hitch never turns the wait off, while a game that stops sending markers
/// (or sends them late every frame) is held a refresh on three batches at
/// most. A batch named by its first present turns the wait back on.
pub const NAME_MISSES: u32 = 3;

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
    /// Copy it out and present it as soon as it is rendered.
    CopyNow,
    /// Copy it out at `copy_at`, its lead ([`Lead`]) before the refresh at
    /// `slot` it is to be shown at.
    CopyAt { copy_at: f64, slot: f64 },
}

/// The pacing of one swap chain.
#[derive(Clone, Debug, Default)]
pub struct Pacer {
    meter: Meter,
    fifo: Fifo,
    lead: Lead,
    sleep: Sleep,
    interval: u32,
    screen: Option<f64>,
    mode: Mode,
    /// Scheduled frames in a row shown with presentedTime 0.
    unseen: u32,
    /// Presents since the last report of a shown frame.
    silent: usize,
    /// The batch whose first present waits for its name, by start, and
    /// until when.
    naming: Option<(u64, f64)>,
    /// Batches in a row whose first present came before their name.
    unnamed: u32,
}

impl Pacer {
    /// The refresh of the window's screen in seconds, None while unknown.
    pub fn display(&mut self, screen_refresh: Option<f64>) {
        // A refresh of 0 or less is no screen: nothing is active, and slots
        // are placed by 60 Hz.
        self.screen = screen_refresh;
        let refresh = screen_refresh.unwrap_or(0.0);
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

    /// How far before its slot a copy-out starts, in seconds.
    pub fn ahead(&self) -> f64 {
        self.lead.ahead(refresh_or_default(self.screen))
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

    /// Real frame `frame`'s `SIMULATION_START` at `t`.
    pub fn content(&mut self, frame: u64, t: f64) {
        self.meter.content(frame, t);
    }

    /// `PRESENT_START` number `number` presented real frame `frame`.
    pub fn start(&mut self, number: u64, frame: u64) {
        self.meter.start(number, frame);
    }

    /// The batch named by `PRESENT_START` number `start` begins, with
    /// `generated` frames before its real frame, as the generator makes
    /// them (None: not known).
    pub fn batch(&mut self, start: u64, generated: Option<u32>) {
        self.meter.batch(start, generated);
    }

    /// The latest batch had another generated frame encoded.
    pub fn encoded(&mut self) {
        self.meter.encoded();
    }

    /// A present at `now` that bypasses the ring.
    pub fn skip(&mut self) {
        self.meter.skip();
    }

    /// D3DMetal presented a frame of the ring at `now`.
    pub fn present(&mut self, now: f64) -> (Fate, Decision) {
        self.silent = self.silent.saturating_add(1);
        if self.passes() {
            return (Fate::CopyNow, self.meter.pass());
        }
        match self.meter.named_first() {
            Some(true) => self.unnamed = 0,
            Some(false) => self.unnamed = self.unnamed.saturating_add(1),
            None => {}
        }
        let decision = self.meter.present(now);
        if matches!(decision.what, What::PresentAt(_)) {
            // A frame's refresh rounds its time up, and the pace between
            // frames can take the refresh after: one refresh of push is
            // steady, not a lead.
            self.sleep
                .pushed(self.meter.pushed() - self.meter.refresh());
        }
        let ahead = self.ahead();
        let fate = settle(decision, &mut self.fifo, self.interval, now, ahead);
        (fate, decision)
    }

    /// A drawable reached the display at `presented` (0: dropped);
    /// `scheduled` when the presenter placed it.
    pub fn shown(&mut self, presented: f64, scheduled: bool) {
        self.silent = 0;
        if presented > 0.0 {
            self.unseen = 0;
        } else if scheduled {
            self.unseen = self.unseen.saturating_add(1);
        }
        self.meter.shown(presented, scheduled);
        self.fifo.shown(presented);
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

    /// Whether presents go out as made, without the meter or the queue: in
    /// a window that shows nothing, and for frame generation uncapped.
    fn passes(&self) -> bool {
        self.hidden() || (self.mode == Mode::Uncapped && self.meter.pacing())
    }

    /// When the game's next present at `now` may go on: while frame
    /// generation is paced, once a ring slot is free, so N frames a batch
    /// never outrun the display; with vsync, also once the queue holds
    /// fewer than the latency; at once otherwise.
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
        }
        if let Some(until) = self.name_wait(now, free) {
            free = free.max(until);
        }
        free
    }

    /// Whether the next present waits for the marker that names its batch
    /// (see [`Meter::awaits_name`]).
    pub fn awaits_name(&self) -> bool {
        self.mode == Mode::Paced && !self.hidden() && !self.names_lost() && self.meter.awaits_name()
    }

    /// Whether presents stopped waiting for names: [`NAME_MISSES`]
    /// batches in a row came before theirs. Those batches pass through:
    /// with no name there is no content time to place their frames by.
    pub fn names_lost(&self) -> bool {
        self.unnamed >= NAME_MISSES
    }

    /// While the next present waits for its batch's name: when to look
    /// again, at most [`NAME_WAIT`] refreshes past `free`, when it could
    /// go on otherwise, as first asked. Named in time the batch is paced;
    /// unnamed it passes through, a skip and repeats on screen.
    fn name_wait(&mut self, now: f64, free: f64) -> Option<f64> {
        if !self.awaits_name() {
            return None;
        }
        let start = self.meter.coming_start();
        let deadline = match self.naming {
            Some((named, deadline)) if named == start => deadline,
            _ => {
                let deadline = free.max(now) + NAME_WAIT * self.meter.refresh();
                self.naming = Some((start, deadline));
                deadline
            }
        };
        (now < deadline).then(|| (now + NAME_LOOK).min(deadline))
    }

    /// The game asks at `now`, in Reflex's `Sleep`, when its next frame
    /// may begin: while it is held, a batch span on screen (N frames at
    /// the pace) after its last one began, so each frame of every batch
    /// gets a refresh of its own; at once otherwise (uncapped, a hidden
    /// window, no steady batches).
    pub fn wake_at(&mut self, now: f64) -> f64 {
        let span = self
            .holds()
            .then(|| f64::from(self.meter.generated() + 1) * self.meter.pace());
        self.sleep.wake(now, span, self.meter.refresh())
    }

    /// The next present was held `seconds` for a ring slot, 0 when it was
    /// not: the meter's delay leaves the hold out.
    pub fn held(&mut self, seconds: f64) {
        self.meter.held(seconds);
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

/// The fate of a frame the meter decided on at `now`, with the queue at
/// `interval` and copy-outs `ahead` of their slots.
fn settle(decision: Decision, fifo: &mut Fifo, interval: u32, now: f64, ahead: f64) -> Fate {
    let mut what = decision.what;
    if interval >= 1 {
        let unpaced = match what {
            What::PresentAt(at) => {
                fifo.placed(at);
                false
            }
            What::PassThrough => true,
        };
        if unpaced && let Some(at) = fifo.place(now + ahead, interval) {
            what = What::PresentAt(at);
        }
    }
    match what {
        What::PassThrough => Fate::CopyNow,
        What::PresentAt(slot) => Fate::CopyAt {
            copy_at: copy_start(slot, ahead),
            slot,
        },
    }
}

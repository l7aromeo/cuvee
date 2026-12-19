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
//! A scheduled frame waits in one of the ring's textures from its present
//! until its copy-out, a refresh before its slot; so the frames waiting at
//! once are held to the ring's size, and a generated frame that finds the
//! ring full is dropped. A real frame is never dropped for that.
//!
//! The batch's count comes from the generator, which makes the frames, so
//! it is never guessed from what Streamline announces or from the presents.

use std::collections::{BTreeMap, VecDeque};

use super::ring::FEWEST_SLOTS;
use super::{next_refresh, past};

#[cfg(test)]
mod tests;

/// Frames whose need sets the steady delay: the largest over this many, so
/// L moves seldom.
pub const WINDOW: usize = 256;
/// Real frames whose content time is remembered, for a batch that starts a
/// few markers after its frame's `SIMULATION_START`.
pub const FRAMES: usize = 64;
/// Time from the present call to the earliest refresh it can still make,
/// in seconds: the hop to the compositor. A refresh closer than this is
/// counted as missed.
pub const LEAD: f64 = 0.001;
/// How far ahead of its present call a frame may be scheduled, in batch
/// spans on screen (generated + 1 refreshes). Steady batches need at most
/// about 1.5 (4x at a 36 base: 40 ms of 55.6). Past it the content comes
/// faster than the display can show it (an uncapped base) or L ran away
/// after a hitch, and the frame is dropped rather than queued: with no
/// limit the lead was seen to grow to 590 ms.
pub const MOST_BATCHES: f64 = 2.0;

/// What becomes of one present.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    /// Shown as soon as it is ready, unpaced.
    PassThrough,
    /// Shown at this refresh.
    PresentAt(f64),
    /// Never shown.
    Drop,
}

/// The meter's decision for one present.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decision {
    pub what: What,
    /// Whether it is the batch's real frame (its last present).
    pub real: bool,
    /// Its place in the batch, from 1.
    pub index: u32,
    /// The batch's generated frames.
    pub generated: u32,
}

/// The meter of one swap chain.
#[derive(Clone, Debug)]
pub struct Meter {
    refresh: f64,
    /// A time a frame reached the display: the refresh grid's phase.
    anchor: Option<f64>,
    /// The latest slot scheduled.
    last: Option<f64>,
    delay: f64,
    /// Content times of the batch before and of this batch's real frame.
    previous: Option<f64>,
    current: Option<f64>,
    generated: u32,
    /// The count the lead limit is taken from: the larger of this batch's
    /// and the one before.
    lead_count: u32,
    /// Presents seen in this batch.
    seen: u32,
    /// Whether this batch passes through (no count, or no usable times).
    broken: bool,
    ring: usize,
    pending: u32,
    overflow: u32,
    most_in_ring: usize,
    /// Copy-out times of frames waiting in the ring, in slot order.
    copies: VecDeque<f64>,
    times: BTreeMap<u64, f64>,
    needs: VecDeque<f64>,
}

impl Default for Meter {
    fn default() -> Self {
        Self {
            refresh: 0.0,
            anchor: None,
            last: None,
            delay: 0.0,
            previous: None,
            current: None,
            generated: 0,
            lead_count: 0,
            seen: 0,
            broken: true,
            ring: FEWEST_SLOTS,
            pending: 0,
            overflow: 0,
            most_in_ring: 0,
            copies: VecDeque::new(),
            times: BTreeMap::new(),
            needs: VecDeque::new(),
        }
    }
}

impl Meter {
    /// The display's refresh in seconds; 0 while unknown.
    pub fn display(&mut self, refresh: f64) {
        self.refresh = refresh;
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

    /// Real frames that found every ring slot holding a frame (they wait
    /// for one).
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

    /// Real frame `frame`'s `SIMULATION_START` at `t`.
    pub fn content(&mut self, frame: u64, t: f64) {
        self.times.insert(frame, t);
        // One insert adds at most one entry.
        if self.times.len() > FRAMES {
            self.times.pop_first();
        }
    }

    /// Real frame `frame`'s batch begins, with `generated` frames before
    /// it, as the generator makes them; None (generation not known) passes
    /// the batch through.
    pub fn batch(&mut self, frame: u64, generated: Option<u32>) {
        self.previous = self.current;
        self.current = self.times.get(&frame).copied();
        let count = generated.unwrap_or(0);
        // A new count is a new pace: the old L (4x at 36: 38 ms) can exceed
        // the new limit (2x: 27.8 ms) and would drop real frames until
        // WINDOW frames had aged it out.
        if count != self.generated {
            self.needs.clear();
            self.delay = 0.0;
        }
        // The frames the old pace scheduled are still ahead, and this
        // batch's real frame goes after them: under the smaller count's
        // limit it would be dropped (4x at 36 to 2x at 72: 20 ms of a
        // 27.8 ms limit already taken).
        self.lead_count = self.generated.max(count);
        self.generated = count;
        self.seen = 0;
        self.broken = match (generated, self.previous, self.current) {
            (Some(_), Some(previous), Some(current)) => current <= previous,
            _ => true,
        };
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
        MOST_BATCHES * f64::from(self.lead_count + 1) * self.refresh
    }

    /// A present that bypasses the ring (it had no slot): it takes its
    /// place in the batch, and nothing is scheduled.
    pub fn skip(&mut self) {
        self.seen += 1;
    }

    /// A present call at `now`: pass it through, present it at a refresh,
    /// or drop it. A real frame drops only when the content outruns the
    /// display (its slot past [`most_lead`](Self::most_lead)).
    pub fn present(&mut self, now: f64) -> Decision {
        self.seen += 1;
        let index = self.seen;
        let generated = self.generated;
        let real = index == generated + 1;
        let decision = |what| Decision {
            what,
            real,
            index,
            generated,
        };
        let (Some(anchor), Some(previous), Some(current)) =
            (self.anchor, self.previous, self.current)
        else {
            return decision(What::PassThrough);
        };
        if self.refresh <= 0.0 || self.broken || index > generated + 1 {
            return decision(What::PassThrough);
        }
        // Generation off: nothing to space out, once no scheduled frame is
        // still ahead, so order holds.
        if generated == 0 && self.last.is_none_or(|last| last <= now) {
            return decision(What::PassThrough);
        }
        let content = if real {
            current
        } else {
            previous + (current - previous) * f64::from(index) / f64::from(generated + 1)
        };
        let earliest = self.slot(anchor, now + LEAD);
        // A frame later than the limit allows is a hitch, not the steady
        // need: it slips, and L ignores it. The limit is this count's alone,
        // so L is the new pace's.
        let steady_lead = MOST_BATCHES * f64::from(generated + 1) * self.refresh;
        if earliest - content <= steady_lead - self.refresh {
            self.need(earliest - content);
        }
        // The real frame's own slot: generated frames never take it or
        // anything after it.
        let real_slot = self.slot(anchor, current + self.delay).max(earliest);
        let mut at = self.slot(anchor, content + self.delay).max(earliest);
        if let Some(last) = self.last {
            at = at.max(last + self.refresh);
        }
        if past(at - now, self.most_lead()) {
            return decision(What::Drop);
        }
        let full = self.in_ring(now) >= self.ring;
        if !real && (at >= real_slot - self.refresh / 2.0 || full) {
            return decision(What::Drop);
        }
        if full {
            self.overflow += 1;
        }
        self.copies.push_back(at - self.refresh);
        self.most_in_ring = self.most_in_ring.max(self.copies.len());
        self.last = Some(at);
        self.pending += 1;
        decision(What::PresentAt(at))
    }

    /// Frames waiting in the ring at `now`: those whose copy-out, a refresh
    /// before their slot, is still ahead.
    fn in_ring(&mut self, now: f64) -> usize {
        while self.copies.front().is_some_and(|&c| c <= now) {
            self.copies.pop_front();
        }
        self.copies.len()
    }

    /// The first refresh at or after `t`.
    fn slot(&self, anchor: f64, t: f64) -> f64 {
        next_refresh(anchor, self.refresh, t)
    }

    /// Records how late a frame would be if shown at its content time, and
    /// keeps L at the largest of the last [`WINDOW`]: steady, and enough
    /// for each of them to make its refresh.
    fn need(&mut self, late: f64) {
        self.needs.push_back(late);
        if self.needs.len() > WINDOW {
            self.needs.pop_front();
        }
        self.delay = self.needs.iter().copied().fold(f64::MIN, f64::max);
    }
}

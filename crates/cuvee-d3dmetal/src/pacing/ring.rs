//! The ring: the library's own textures D3DMetal renders into in place of
//! Core Animation's drawables, so a frame can wait for its refresh without
//! holding one of the layer's three drawables.
//!
//! Here are the ring's rules, on slot numbers; the shim holds a texture
//! and a shared event per slot. A slot's event orders its uses on the GPU:
//! for use k, D3DMetal renders after value 2k ([`Use::render_after`]) and
//! signals 2k + 1 when rendered ([`Use::rendered`]), and the copy-out
//! waits for 2k + 1 and signals 2k + 2 ([`Use::copied`]), the next use's
//! start. So a use may be handed out only once a committed command
//! promises its start value: one that waits for a value nothing will
//! signal holds D3DMetal's queue until Metal gives the wait up, 4 s later.
//! A use handed out but never given to D3DMetal is given back
//! ([`Ring::give_back`]), not freed: nothing will signal its values.
//!
//! Size: one slot per frame of a batch plus one being shown, more with
//! vsync for the frame latency's queued presents, between [`FEWEST_SLOTS`]
//! and [`MOST_SLOTS`], within [`MOST_RING_BYTES`]. Where those limits leave
//! room, a batch that can be refilled gets one slot more, for the extra
//! frame ([`Need::extra`]). A larger need is refused: the layer's own drawables are handed out instead, so pacing
//! turns itself off for that layer (frames are shown as they come) until
//! the need fits again, and the refusal is told once, not every frame. The
//! ring grows at once and shrinks only after a smaller need has held for
//! [`SHRINK_HOLD`], by its last slots once they hold no frame: dynamic
//! frame generation changes the count every batch or few, so a ring that
//! followed every change would rebuild many times a second (one that did
//! rebuilt 333 times in 38 s), and one that never shrank would keep a
//! moment's 8x memory for the rest of the session.

#[cfg(test)]
mod tests;

use super::meter::drainable;
use crate::mfg::format::{BGRA8_UNORM, RGB10A2_UNORM};

/// The fewest slots: one being shown, one being rendered.
pub const FEWEST_SLOTS: usize = 2;
/// The most slots: 8 frames per batch plus one, the most frame generation
/// is read as asking for (DLSS frame generation goes to 4x: 5 slots, and
/// one for a refill's extra frame).
pub const MOST_SLOTS: usize = 9;
/// Bytes of one 4K slot in the widest format a layer takes (8 bytes a
/// pixel: RGBA16Float, the HDR format).
const UHD_HDR_SLOT_BYTES: u64 = 3840 * 2160 * 8;
/// The most memory a ring holds: [`MOST_SLOTS`] at 4K HDR, about 600 MB
/// (597), out of the 16 to 24 GB a Mac shares between CPU and GPU. It is
/// held only while 8x is asked for, and given back when the need falls
/// ([`SHRINK_HOLD`]). A larger screen gets fewer slots: a need past this
/// is refused, never allocated.
pub const MOST_RING_BYTES: u64 = MOST_SLOTS as u64 * UHD_HDR_SLOT_BYTES;
/// How long a smaller need must hold, in seconds, before the ring shrinks.
/// Dynamic frame generation changes the count every one to a few batches
/// (under 0.2 s at a 36 base), so a need lower for 5 s is a new mode, not
/// a dip, and the ring changes size at most once in 5 s.
pub const SHRINK_HOLD: f64 = 5.0;
/// The longest a full ring holds D3DMetal's thread while the game is held
/// to the display (vsync on, or frame generation paced), in seconds: as
/// long as Core Animation's own `nextDrawable` waits, so the game keeps
/// the display's back-pressure. A window that shows nothing is never held
/// ([`Pacer::hidden`](super::decide::Pacer::hidden)). A frame that goes out
/// at once waits as long at most for those scheduled before it
/// ([`Go`](super::presenter::Go)).
pub const SYNCED_WAIT: f64 = 1.0;

/// Pixel formats a layer takes beyond those the generator reads, by their
/// `MTLPixelFormat` values, which Apple's headers fix.
pub const BGRA8_UNORM_SRGB: u64 = 81;
pub const BGR10A2_UNORM: u64 = 94;
pub const BGRA10_XR: u64 = 552;
pub const BGRA10_XR_SRGB: u64 = 553;
pub const BGR10_XR: u64 = 554;
pub const BGR10_XR_SRGB: u64 = 555;

/// Bytes a pixel of a layer's `format` takes: 4 for the 32-bit formats,
/// else 8, what RGBA16Float and the extended-range BGRA10 formats take and
/// the widest a layer takes, so the memory limit holds whatever the format.
pub fn pixel_bytes(format: u64) -> u64 {
    match format {
        BGRA8_UNORM | BGRA8_UNORM_SRGB | RGB10A2_UNORM | BGR10A2_UNORM | BGR10_XR
        | BGR10_XR_SRGB => 4,
        _ => 8,
    }
}

/// A slot texture's size and format: the layer's drawable size and pixel
/// format when it was built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub width: u32,
    pub height: u32,
    pub format: u64,
}

impl Shape {
    /// Bytes one slot of this shape takes.
    pub fn slot_bytes(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height) * pixel_bytes(self.format)
    }
}

/// What the game asks of the ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Need {
    /// Frames per real frame: generated + 1.
    pub frames_per_batch: u32,
    /// The game's present interval: 0 without vsync.
    pub present_interval: u32,
    /// The swap chain's maximum frame latency, as the queue holds it.
    pub frame_latency: u32,
}

impl Need {
    /// The slots this need takes: the batch's frames plus one being shown,
    /// and with vsync the latency's queued presents plus the one being
    /// shown, within the most.
    pub fn slots(&self) -> usize {
        let batch = (self.frames_per_batch as usize).saturating_add(1);
        let mut slots = FEWEST_SLOTS.max(batch);
        if self.present_interval >= 1 {
            let queue = (self.frame_latency as usize).saturating_add(1);
            slots = slots.max(MOST_SLOTS.min(queue));
        }
        slots
    }

    /// The slots worth having beyond those: one for the extra frame of a
    /// batch the drain refills ([`drain`](super::drain)). That frame keeps
    /// its slot from its batch's first encode until it is copied out, for
    /// up to two batches. Taken from the batch's own slots, it would leave
    /// the game one fewer for as long.
    pub fn extra(&self) -> usize {
        usize::from(drainable(self.frames_per_batch.saturating_sub(1)))
    }
}

/// Why no ring fits a need: the layer's own drawables are handed out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// More slots than [`MOST_SLOTS`].
    TooMany { slots: usize },
    /// More memory than [`MOST_RING_BYTES`].
    TooLarge { slots: usize, bytes: u64 },
}

/// A need no ring fits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused {
    pub why: Why,
    /// Whether this refusal is news: the first since the ring last fitted,
    /// or for another shape or need. Only news is traced, so a refused
    /// layer makes one line, not one a frame.
    pub news: bool,
}

/// What a fit changed, for the shim to make or release textures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Same,
    /// Every slot is new (first build, or the shape changed): `slots` of
    /// them. Frames of the old shape are stale.
    Rebuilt {
        slots: usize,
    },
    /// Slots `from..to` were added; the others are kept.
    Grown {
        from: usize,
        to: usize,
    },
    /// Slots `to..from` were removed; they held no frame.
    Shrunk {
        from: usize,
        to: usize,
    },
}

/// Where a slot is in its use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Free,
    /// Handed to D3DMetal, which renders into it.
    Rendering,
    /// Presented: waiting for its copy-out to be committed.
    Waiting,
}

/// One use of a slot: what D3DMetal's drawable stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Use {
    pub slot: usize,
    /// The ring's generation when it was handed out.
    pub generation: u64,
    /// The slot's uses before this one.
    pub number: u64,
}

impl Use {
    /// The event value D3DMetal waits for before rendering: the last
    /// copy-out out of the slot done.
    pub fn render_after(&self) -> u64 {
        2 * self.number
    }

    /// The event value D3DMetal signals when the frame is rendered.
    pub fn rendered(&self) -> u64 {
        2 * self.number + 1
    }

    /// The event value the copy-out (or a discard) signals once the slot
    /// may be rendered into again.
    pub fn copied(&self) -> u64 {
        2 * self.number + 2
    }
}

#[derive(Clone, Copy, Debug)]
struct Slot {
    state: State,
    uses: u64,
    /// The highest event value a committed command signals: the last
    /// committed copy-out's or discard's. The next use renders after
    /// it, so it is always `2 * uses` while the slot is free.
    promised: u64,
}

const FREE: Slot = Slot {
    state: State::Free,
    uses: 0,
    promised: 0,
};

/// A smaller need waiting out [`SHRINK_HOLD`].
#[derive(Clone, Copy, Debug)]
struct Shrink {
    since: f64,
    /// The largest need seen since.
    largest: usize,
}

/// The ring of one layer.
#[derive(Clone, Debug, Default)]
pub struct Ring {
    shape: Option<Shape>,
    slots: Vec<Slot>,
    generation: u64,
    shrink: Option<Shrink>,
    /// The last refusal, while no fit has succeeded since.
    refused: Option<(Shape, Why)>,
}

impl Ring {
    /// Fits the ring to the layer's `shape` and the game's `need` at
    /// `now`: built or rebuilt for a new shape, grown at once, shrunk once
    /// a smaller need has held long enough and the slots going hold no
    /// frame. A need past the limits is refused, and the ring kept as it
    /// is for the frames it holds; the extra frame's slot is left out
    /// rather than refused.
    pub fn fit(&mut self, shape: Shape, need: Need, now: f64) -> Result<Change, Refused> {
        let past = |slots: usize| {
            let bytes = shape.slot_bytes().saturating_mul(slots as u64);
            if slots > MOST_SLOTS {
                Some(Why::TooMany { slots })
            } else if bytes > MOST_RING_BYTES {
                Some(Why::TooLarge { slots, bytes })
            } else {
                None
            }
        };
        let least = need.slots();
        let why = past(least);
        let whole = least.saturating_add(need.extra());
        let wanted = if past(whole).is_none() { whole } else { least };
        if let Some(why) = why {
            let news = self.refused != Some((shape, why));
            self.refused = Some((shape, why));
            return Err(Refused { why, news });
        }
        self.refused = None;
        let have = self.slots.len();
        if self.shape != Some(shape) || have == 0 {
            self.shape = Some(shape);
            self.slots = vec![FREE; wanted];
            self.generation += 1;
            self.shrink = None;
            return Ok(Change::Rebuilt { slots: wanted });
        }
        if wanted >= have {
            self.shrink = None;
            if wanted == have {
                return Ok(Change::Same);
            }
            self.slots.resize(wanted, FREE);
            return Ok(Change::Grown {
                from: have,
                to: wanted,
            });
        }
        let shrink = self.shrink.get_or_insert(Shrink {
            since: now,
            largest: wanted,
        });
        shrink.largest = shrink.largest.max(wanted);
        let to = shrink.largest;
        let held = now - shrink.since >= SHRINK_HOLD;
        if held && self.slots[to..].iter().all(|s| s.state == State::Free) {
            self.slots.truncate(to);
            self.shrink = None;
            return Ok(Change::Shrunk { from: have, to });
        }
        Ok(Change::Same)
    }

    /// Hands out the first free slot, or None when every slot holds a
    /// frame.
    pub fn take(&mut self) -> Option<Use> {
        self.take_where(|_| true)
    }

    /// Hands out the first free slot whose next use is `ready`, or None
    /// when no free slot's is.
    pub fn take_where(&mut self, ready: impl Fn(Use) -> bool) -> Option<Use> {
        let generation = self.generation;
        let (used, s) = self
            .slots
            .iter_mut()
            .enumerate()
            .filter(|(_, s)| s.state == State::Free)
            .map(|(slot, s)| {
                let used = Use {
                    slot,
                    generation,
                    number: s.uses,
                };
                (used, s)
            })
            .find(|(used, _)| ready(*used))?;
        debug_assert_eq!(
            s.promised,
            used.render_after(),
            "slot {} would wait for a value no committed command signals",
            used.slot
        );
        s.state = State::Rendering;
        s.uses += 1;
        Some(used)
    }

    /// D3DMetal presented `used`: its frame waits for its copy-out. False,
    /// and nothing changed, when the use is not one being rendered (a
    /// second present of the same drawable, or a ring rebuilt since).
    pub fn presented(&mut self, used: Use) -> bool {
        match self.current(used) {
            Some(s) if s.state == State::Rendering => {
                s.state = State::Waiting;
                true
            }
            _ => false,
        }
    }

    /// `used`'s copy-out (or its discard) is committed: the slot is free,
    /// its event guarding the next render. A use of a ring rebuilt since
    /// frees nothing.
    pub fn free(&mut self, used: Use) {
        if let Some(s) = self.current(used) {
            s.state = State::Free;
            s.promised = used.copied();
        }
    }

    /// Takes back `used`, handed out but never given to D3DMetal: no
    /// command waits for or signals its values, so the slot's next use
    /// starts where this one would have. The caller holds the lock over
    /// the ring from [`take`](Self::take) to here, so no other use of the
    /// slot came between; a use that is not the slot's latest, or that
    /// was presented, is not taken back. Returns whether it was taken back.
    pub fn give_back(&mut self, used: Use) -> bool {
        match self.current(used) {
            Some(s) if s.state == State::Rendering => {
                s.state = State::Free;
                s.uses = used.number;
                true
            }
            _ => false,
        }
    }

    fn current(&mut self, used: Use) -> Option<&mut Slot> {
        if used.generation != self.generation {
            return None;
        }
        self.slots
            .get_mut(used.slot)
            .filter(|s| s.uses == used.number + 1)
    }

    /// Slots in the ring.
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Slots holding a frame.
    pub fn in_use(&self) -> usize {
        self.slots.iter().filter(|s| s.state != State::Free).count()
    }

    pub fn state(&self, slot: usize) -> Option<State> {
        self.slots.get(slot).map(|s| s.state)
    }

    pub fn shape(&self) -> Option<Shape> {
        self.shape
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }
}

/// Whether a frame rendered at `frame` is stale on a layer now of `layer`:
/// another size or format. A frame of a ring rebuilt for another count
/// keeps its shape and stays good.
pub fn stale(frame: Shape, layer: Shape) -> bool {
    frame != layer
}

/// The longest a request for a slot waits on a full ring, in seconds:
/// while the game is `held` (vsync on, or [`Pacer::holds`]),
/// [`SYNCED_WAIT`]; otherwise one refresh of the window's screen, or of
/// 60 Hz while none is known; then the layer's own drawable is handed out.
///
/// [`Pacer::holds`]: super::decide::Pacer::holds
pub fn full_wait(held: bool, screen_refresh: Option<f64>) -> f64 {
    if held {
        SYNCED_WAIT
    } else {
        super::refresh_or_default(screen_refresh)
    }
}

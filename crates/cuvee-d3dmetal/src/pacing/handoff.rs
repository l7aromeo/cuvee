//! The batches frame generation starts, handed to the presenter's thread.
//!
//! A batch's first interpolator encode, on D3DMetal's thread, knows the
//! batch: its number, the `PRESENT_START` that names its real frame, how
//! many frames are generated before it, from NGX's evaluate call, and the
//! time. The end of frame generation comes from the game's thread. The
//! presenter, on D3DMetal's present thread, paces the presents that follow,
//! and can take a batch much later than it was handed over: it may be
//! holding a present. No thread may wait for another, so the hand-off is a
//! bounded queue of atomics (Vyukov's): a push or a take is a few atomic
//! operations and never blocks. A push that finds the queue full is refused
//! and counted, and the presenter treats the batches it missed as unknown.

use std::sync::atomic::{AtomicU64, Ordering};

/// Batches the queue holds: a power of two. The presenter takes them at
/// every present and Streamline keeps at most a few frames in flight, so
/// a full queue means the presenter has stopped, not a busy game.
pub const SLOTS: usize = 64;

/// The most times a push tries for a place before it is refused: each
/// retry means another thread's push took the place first, so as many as
/// the queue has places is far past any number of threads that evaluate
/// at once, and a pushing thread does a bounded amount of work whatever
/// happens.
pub const MOST_TRIES: usize = SLOTS;

/// The packed value of [`Batch::Ended`]: a count no batch has.
const ENDED: u64 = 0xff;
/// The packed value of [`Batch::Encoded`]: a count no batch has.
const ENCODED: u64 = 0xfe;
/// The packed value of [`Batch::Drained`]: a count no batch has.
const DRAINED: u64 = 0xfd;
/// The packed value of [`Batch::CalledOff`]: a count no batch has.
const CALLED_OFF: u64 = 0xfc;
/// The packed value of [`Batch::Refilled`]: a count no batch has, and the
/// least of those.
const REFILLED: u64 = 0xfb;
/// The bits of a packed value that hold the count, or say which kind of
/// value it is.
const COUNT_MASK: u64 = 0xff;

/// Bits of the packed value that hold the count.
const COUNT_BITS: u32 = 8;

/// What the presenter is told.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Batch {
    /// Batch `number`, named by `PRESENT_START` number `start` (0 for none),
    /// had its first encode at `ready`, with `generated` frames before its
    /// real frame. Its frames are told by the same number
    /// ([`Handed`](super::handed::Handed)).
    Begins {
        number: u64,
        start: u64,
        generated: u32,
        ready: f64,
    },
    /// The latest batch had another generated frame encoded: one more
    /// present before its real frame.
    Encoded,
    /// The latest batch is drained: its generated frames were retimed to
    /// leave its last one out ([`super::drain`]).
    Drained,
    /// The latest batch is refilled: its generated frames were retimed to
    /// make room for one more, which Cuvee shows ([`super::drain`]).
    Refilled,
    /// The latest batch's drain or refill is called off: its frames were
    /// not retimed.
    CalledOff,
    /// Frame generation stopped.
    Ended,
}

impl Batch {
    /// The batch in one word, but for its number and its time: the start
    /// above [`COUNT_BITS`], the count below. None for a count of
    /// [`REFILLED`] or more, or a start number too large to fit.
    fn pack(self) -> Option<u64> {
        match self {
            Self::Begins {
                start, generated, ..
            } => {
                let generated = u64::from(generated);
                (generated < REFILLED && start < 1 << (u64::BITS - COUNT_BITS))
                    .then_some((start << COUNT_BITS) + generated)
            }
            Self::Encoded => Some(ENCODED),
            Self::Drained => Some(DRAINED),
            Self::Refilled => Some(REFILLED),
            Self::CalledOff => Some(CALLED_OFF),
            Self::Ended => Some(ENDED),
        }
    }

    /// Its number and when it was ready, 0 for what is no batch's beginning.
    fn beside(self) -> (u64, f64) {
        match self {
            Self::Begins { number, ready, .. } => (number, ready),
            _ => (0, 0.0),
        }
    }

    fn unpack(word: u64, number: u64, ready: f64) -> Self {
        match word & COUNT_MASK {
            ENDED => Self::Ended,
            ENCODED => Self::Encoded,
            DRAINED => Self::Drained,
            REFILLED => Self::Refilled,
            CALLED_OFF => Self::CalledOff,
            generated => Self::Begins {
                number,
                start: word >> COUNT_BITS,
                generated: generated as u32,
                ready,
            },
        }
    }
}

/// One place in the queue: its turn and its batch, packed, with its number
/// and its time as `f64` bits. The turn hands them all over.
#[derive(Debug)]
struct Slot {
    turn: AtomicU64,
    word: AtomicU64,
    number: AtomicU64,
    ready: AtomicU64,
}

/// The queue: any thread may push, one at a time takes.
#[derive(Debug)]
pub struct Handoff {
    slots: [Slot; SLOTS],
    pushed: AtomicU64,
    taken: AtomicU64,
    refused: AtomicU64,
}

impl Default for Handoff {
    fn default() -> Self {
        Self::new()
    }
}

impl Handoff {
    pub const fn new() -> Self {
        let mut slots = [const {
            Slot {
                turn: AtomicU64::new(0),
                word: AtomicU64::new(0),
                number: AtomicU64::new(0),
                ready: AtomicU64::new(0),
            }
        }; SLOTS];
        let mut index = 0;
        while index < SLOTS {
            slots[index].turn = AtomicU64::new(index as u64);
            index += 1;
        }
        Self {
            slots,
            pushed: AtomicU64::new(0),
            taken: AtomicU64::new(0),
            refused: AtomicU64::new(0),
        }
    }

    /// Hands `batch` over, never waiting: false when the queue is full,
    /// the batch does not fit a word or [`MOST_TRIES`] tries all lost to
    /// other threads, and it is counted as refused.
    pub fn push(&self, batch: Batch) -> bool {
        let Some(word) = batch.pack() else {
            self.refused.fetch_add(1, Ordering::Relaxed);
            return false;
        };
        let (number, ready) = batch.beside();
        let mut position = self.pushed.load(Ordering::Relaxed);
        for _ in 0..MOST_TRIES {
            let slot = &self.slots[position as usize % SLOTS];
            match slot.turn.load(Ordering::Acquire).cmp(&position) {
                std::cmp::Ordering::Equal => {
                    match self.pushed.compare_exchange_weak(
                        position,
                        position + 1,
                        Ordering::Relaxed,
                        Ordering::Relaxed,
                    ) {
                        Ok(_) => {
                            slot.word.store(word, Ordering::Relaxed);
                            slot.number.store(number, Ordering::Relaxed);
                            slot.ready.store(ready.to_bits(), Ordering::Relaxed);
                            slot.turn.store(position + 1, Ordering::Release);
                            return true;
                        }
                        Err(now) => position = now,
                    }
                }
                // The slot still holds the batch from a lap ago: full.
                std::cmp::Ordering::Less => {
                    self.refused.fetch_add(1, Ordering::Relaxed);
                    return false;
                }
                // Another thread took this position: try the newest.
                std::cmp::Ordering::Greater => {
                    position = self.pushed.load(Ordering::Relaxed);
                }
            }
        }
        self.refused.fetch_add(1, Ordering::Relaxed);
        false
    }

    /// The oldest batch not yet taken, None when there is none. One
    /// thread at a time takes: the caller sees to that with a lock.
    pub fn take(&self) -> Option<Batch> {
        let position = self.taken.load(Ordering::Relaxed);
        let slot = &self.slots[position as usize % SLOTS];
        if slot.turn.load(Ordering::Acquire) != position + 1 {
            return None;
        }
        let word = slot.word.load(Ordering::Relaxed);
        let number = slot.number.load(Ordering::Relaxed);
        let ready = f64::from_bits(slot.ready.load(Ordering::Relaxed));
        self.taken.store(position + 1, Ordering::Relaxed);
        slot.turn.store(position + SLOTS as u64, Ordering::Release);
        Some(Batch::unpack(word, number, ready))
    }

    /// Batches refused since the last call: the presenter's knowledge of
    /// the batches has a gap when it is not 0.
    pub fn refused(&self) -> u64 {
        self.refused.swap(0, Ordering::Relaxed)
    }
}

/// The batch a successful `EvaluateFeature` begins, as the frames it
/// generates before its real frame: the first evaluation of a real frame
/// (`DLSSG.MultiFrameIndex` 1) begins one with `DLSSG.MultiFrameCount`
/// frames. Streamline sets both on every evaluation, 2x included; a caller
/// that sets neither is taken as 2x, one evaluation a real frame. Later
/// indexes, and a count of 0, begin none. A failed evaluation begins none
/// either: nothing was generated, and the meter passes through presents
/// beyond the last batch's count until the next one begins.
pub fn batch_of(count: Option<u32>, index: Option<u32>) -> Option<u32> {
    let generated = count.unwrap_or(1);
    (index.unwrap_or(1) == 1 && generated >= 1).then_some(generated)
}

/// Whether an encode for these `DLSSG.*` values is a later generated frame
/// of its batch (index 2 up to the count): one more present before the
/// batch's real frame.
pub fn continues(count: Option<u32>, index: Option<u32>) -> bool {
    matches!((count, index), (Some(count), Some(index)) if index >= 2 && index <= count)
}

#[cfg(test)]
mod tests;

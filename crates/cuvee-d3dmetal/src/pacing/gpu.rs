//! The GPU's work for each frame, for Reflex: while the game uses Reflex
//! ([`timed`]), every command buffer D3DMetal commits takes a number from
//! [`Commits`], and its completion writes its GPU start and end into that
//! number's slot. A frame's buffers are those
//! committed after the previous real frame's present call up to its own;
//! the frame ends at the latest GPU end among them, generation passes
//! included, since with frame generation D3DMetal commits most of a frame's
//! buffers after its `PRESENT_START`.
//!
//! [`Commits`] is shared by every thread that commits, without a lock: a
//! commit costs one atomic add and three stores, and nothing is allocated.
//! Times are seconds on the Mac's clock, which Metal's GPU times share.

#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

/// Slots in the ring, a power of two. A slot is reused only after this many
/// later commits; D3DMetal has a few dozen buffers in flight at most, so a
/// buffer still unfinished then is one the GPU has dropped.
pub const SLOTS: usize = 1 << 12;

/// Frames whose GPU work is kept: those still finishing, and the last
/// [`super::latency::REPORT_FRAMES`] finished for the report.
const MOST_FRAMES: usize = 72;

/// A slot's sequence while no commit has used it: no real sequence, which
/// is stored plus one, is 0.
const UNUSED: u64 = 0;

/// One committed buffer: its sequence plus one, then the GPU start and end
/// its completion wrote (as `f64` bits; 0 while it has not completed).
struct Slot {
    sequence: AtomicU64,
    start: AtomicU64,
    end: AtomicU64,
}

impl Slot {
    const fn new() -> Self {
        Self {
            sequence: AtomicU64::new(UNUSED),
            start: AtomicU64::new(0),
            end: AtomicU64::new(0),
        }
    }
}

/// What the ring knows of a committed buffer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Buffer {
    /// Committed, not completed yet.
    Pending,
    /// Completed: its GPU start and end.
    Done { start: f64, end: f64 },
    /// Its slot was taken by a commit [`SLOTS`] or more later.
    Gone,
}

/// The ring every commit takes a sequence from.
pub struct Commits {
    next: AtomicU64,
    slots: [Slot; SLOTS],
}

impl Default for Commits {
    fn default() -> Self {
        Self::new()
    }
}

impl Commits {
    pub const fn new() -> Self {
        Self {
            next: AtomicU64::new(0),
            slots: [const { Slot::new() }; SLOTS],
        }
    }

    fn slot(&self, sequence: u64) -> &Slot {
        // The mask keeps the index below SLOTS, a power of two.
        &self.slots[(sequence % SLOTS as u64) as usize]
    }

    /// A buffer is being committed: its sequence, for its completion.
    pub fn take(&self) -> u64 {
        let sequence = self.next.fetch_add(1, Ordering::Relaxed);
        let slot = self.slot(sequence);
        slot.start.store(0, Ordering::Relaxed);
        slot.end.store(0, Ordering::Relaxed);
        slot.sequence.store(sequence + 1, Ordering::Release);
        sequence
    }

    /// The buffer of `sequence` completed on the GPU from `start` to `end`.
    /// A completion whose slot a later commit took is dropped.
    pub fn completed(&self, sequence: u64, start: f64, end: f64) {
        let slot = self.slot(sequence);
        if slot.sequence.load(Ordering::Acquire) != sequence + 1 {
            return;
        }
        slot.start.store(start.to_bits(), Ordering::Relaxed);
        slot.end.store(end.to_bits(), Ordering::Release);
    }

    /// The sequence the next commit takes: every buffer below it has been
    /// committed.
    pub fn next(&self) -> u64 {
        self.next.load(Ordering::Acquire)
    }

    /// The buffer of `sequence`, which must be below [`Commits::next`].
    pub fn buffer(&self, sequence: u64) -> Buffer {
        let slot = self.slot(sequence);
        if slot.sequence.load(Ordering::Acquire) != sequence + 1 {
            return Buffer::Gone;
        }
        let end = f64::from_bits(slot.end.load(Ordering::Acquire));
        if end == 0.0 {
            return Buffer::Pending;
        }
        let start = f64::from_bits(slot.start.load(Ordering::Relaxed));
        // A completion racing a reuse of the slot: the sequence moved on.
        if slot.sequence.load(Ordering::Acquire) != sequence + 1 {
            return Buffer::Gone;
        }
        Buffer::Done { start, end }
    }
}

/// A finished frame's GPU work, in seconds on the Mac's clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameGpu {
    /// The earliest GPU start of its buffers.
    pub start: f64,
    /// The latest GPU end of its buffers.
    pub end: f64,
    /// The time the GPU ran its buffers, overlaps counted once.
    pub active: f64,
    /// From the previous frame's end to this one's; None for the first.
    pub frame_time: Option<f64>,
}

/// What is known of a frame's GPU work.
#[derive(Clone, Copy, Debug)]
enum Work {
    /// A buffer has not completed yet.
    Waiting,
    /// All completed.
    Known(FrameGpu),
    /// A buffer left the ring unfinished, or the frame had none.
    Unknown,
}

/// A frame and the sequences of its buffers, `from` up to `to`.
#[derive(Clone, Copy, Debug)]
struct Span {
    frame: u64,
    from: u64,
    to: u64,
    /// Only some of its buffers were counted ([`Frames::switched`]).
    partial: bool,
    work: Work,
}

/// Each real frame's buffers, and their GPU times once all completed.
#[derive(Debug, Default)]
pub struct Frames {
    /// The sequence after the last real frame's buffers.
    after: u64,
    /// Frames oldest first.
    spans: VecDeque<Span>,
    /// The end of the last frame finished, for the next one's frame time.
    last_end: Option<f64>,
    /// Frames still to come that may have only some of their buffers
    /// counted, after commits were switched on or off.
    partial: u8,
}

/// The frames a switch leaves without GPU times: the one across it, and
/// the next, which a commit that read the switch's old state may still
/// join after the real present between them.
const SWITCH_FRAMES: u8 = 2;

/// Whether commits are timed: only while the game uses Reflex, with its
/// low latency mode on or by asking for its latency report, so a game
/// without Reflex pays nothing per commit.
pub fn timed(low_latency: bool, asked_latency: bool) -> bool {
    low_latency || asked_latency
}

impl Frames {
    /// Real frame `frame` was presented with `next` buffers committed:
    /// those since the previous real present are its own.
    pub fn presented(&mut self, frame: u64, next: u64) {
        if next < self.after {
            return;
        }
        if self.spans.len() == MOST_FRAMES {
            self.spans.pop_front();
        }
        self.spans.push_back(Span {
            frame,
            from: self.after,
            to: next,
            partial: if self.partial > 0 {
                self.partial -= 1;
                true
            } else {
                false
            },
            work: Work::Waiting,
        });
        self.after = next;
    }

    /// Commits were switched on or off: the frame in progress, and the
    /// next (`SWITCH_FRAMES` in all), may have only some of their buffers
    /// counted, so they get no GPU times, and no frame time runs across
    /// them.
    pub fn switched(&mut self) {
        self.partial = SWITCH_FRAMES;
    }

    /// Reads from `commits` the frames whose buffers all completed, in
    /// order: a frame waits for the one before it, so frame times follow
    /// the frames. A frame with a buffer gone from the ring, or with none,
    /// has no GPU times.
    pub fn finish(&mut self, commits: &Commits) {
        for span in self
            .spans
            .iter_mut()
            .filter(|s| matches!(s.work, Work::Waiting))
        {
            let gathered = if span.partial {
                Gathered::Unknown
            } else {
                gather(commits, span.from, span.to)
            };
            span.work = match gathered {
                Gathered::Pending => return,
                // No frame time across it.
                Gathered::Unknown => {
                    self.last_end = None;
                    Work::Unknown
                }
                Gathered::Done { start, end, active } => {
                    let frame_time = self.last_end.map(|last| end - last);
                    self.last_end = Some(end);
                    Work::Known(FrameGpu {
                        start,
                        end,
                        active,
                        frame_time,
                    })
                }
            };
        }
    }

    /// The GPU times of `frame`, once its buffers all completed.
    pub fn gpu(&self, frame: u64) -> Option<FrameGpu> {
        match self.spans.iter().rev().find(|s| s.frame == frame)?.work {
            Work::Known(gpu) => Some(gpu),
            Work::Waiting | Work::Unknown => None,
        }
    }

    /// Whether `frame` was presented and a buffer of it has not completed
    /// yet: its report waits for it.
    pub fn waiting(&self, frame: u64) -> bool {
        self.spans
            .iter()
            .rev()
            .find(|s| s.frame == frame)
            .is_some_and(|s| matches!(s.work, Work::Waiting))
    }
}

/// What a frame's buffers say together.
enum Gathered {
    Pending,
    Unknown,
    Done { start: f64, end: f64, active: f64 },
}

/// The buffers `from` up to `to`: their earliest start, latest end and the
/// time covered by at least one.
fn gather(commits: &Commits, from: u64, to: u64) -> Gathered {
    let mut runs = Vec::with_capacity((to - from) as usize);
    for sequence in from..to {
        match commits.buffer(sequence) {
            Buffer::Pending => return Gathered::Pending,
            Buffer::Gone => return Gathered::Unknown,
            Buffer::Done { start, end } => runs.push((start, end.max(start))),
        }
    }
    runs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let Some(&(start, _)) = runs.first() else {
        return Gathered::Unknown;
    };
    let (mut active, mut end) = (0.0, f64::NEG_INFINITY);
    for &(from, to) in &runs {
        // Only the part after what earlier buffers covered adds.
        active += (to - from.max(end)).max(0.0);
        end = end.max(to);
    }
    Gathered::Done { start, end, active }
}

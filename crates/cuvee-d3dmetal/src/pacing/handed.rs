//! Which frame each of D3DMetal's presents shows, from what the game's
//! frame generation hands over to be presented.
//!
//! Each generated frame is made into a texture, the interpolator's output,
//! and copied from there into the swap chain's buffer just before its
//! present; the real frame is copied the same way, out of a texture that
//! was an output before. A game that runs late leaves a generated frame
//! out: it was made, and is never copied nor presented. Its batch then has
//! a present fewer than its count, and a meter that only counts presents
//! takes every frame after it for the one before: a drained batch's drop
//! then falls on another frame than the one retimed for it, and a
//! refilled batch's extra frame goes in after the wrong one, which shows
//! as the picture jumping, or stepping back.
//!
//! So the presenter is told. An interpolator encode leaves its frame
//! waiting in its output. A copy out of an output hands a frame over, and
//! frames are handed over in the order they are shown: a batch's generated
//! frames, its real frame, the next batch's. So it is the frame waiting
//! there when that one comes after the last handed over, else the real
//! frame (the texture holds one again, and what waited there was never
//! handed over).
//!
//! Each is told with its batch's number, counted as the batches begin. A
//! batch can be reported with frames of the game still to be presented
//! from before it, plain ones when frame generation was just switched on,
//! and the next batch before the last frames of this one. Told without a
//! number, one such frame counted in the wrong place would leave every
//! frame after it a batch out for as long as frame generation runs.
//!
//! D3DMetal encodes on several threads at once, each into a command buffer
//! of its own, so the order the encodes and copies are seen in is not the
//! order the GPU runs them in; the order their buffers are committed in
//! is. What a buffer holds is kept until its commit ([`Handovers::committed`]).
//!
//! One copy can be seen twice. Metal's copy of a whole texture makes its
//! copy through the one for slices, so whoever watches both sees both, and
//! D3DMetal copies now one way, now the other. Taken for two, the first
//! would hand the waiting frame over and the second, finding none, the
//! real frame, which the present would then be told. So a copy with the
//! source and destination of the last one seen in its buffer is that one
//! ([`Handovers::copied`]).
//!
//! D3DMetal commits a frame's copy after the present before it and before
//! its own (in a sample scene at 4x: one hand-over between two presents
//! for 15,394 of 15,394, each naming the frame the present showed). So
//! the latest hand-over committed since the last present is the present's
//! own ([`Handovers::take`]).

use std::collections::VecDeque;

#[cfg(test)]
mod tests;

/// Textures remembered as interpolator outputs. A sample game used four
/// (two for a batch's first frame and the real one, two for the others);
/// twice that leaves room for another layout, and a texture let go (a
/// resized swap chain's) leaves the list as newer ones come.
pub const OUTPUTS: usize = 8;
/// Encodes and copies kept for buffers not committed yet. D3DMetal commits
/// a buffer within the frame it encodes it in, so more than a few batches'
/// worth means buffers that were never committed; the oldest go.
pub const MOST_STAGED: usize = 64;
/// Hand-overs kept for presents to come. A present takes all there are,
/// so more than a batch's worth means presents that are not coming to the
/// presenter; the oldest go.
pub const MOST_READY: usize = 8;

/// The real frame's place among a batch's frames: after every generated one.
const REAL: u32 = u32::MAX;
/// Before the first batch, which is number 1: no frame of it is to come.
const NONE_YET: (u64, u32) = (0, REAL);

/// What one of D3DMetal's presents shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handed {
    /// The generated frame `index` (from 1) of batch `batch`.
    Generated { batch: u64, index: u32 },
    /// The real frame of batch `batch`.
    Real { batch: u64 },
}

/// What a command buffer holds, in the order it was encoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    /// The generated frame `index` of batch `batch` was made into `output`.
    Encoded {
        output: usize,
        batch: u64,
        index: u32,
    },
    /// A copy out of the output `source` into `destination`.
    Copied { source: usize, destination: usize },
}

/// The frames handed over, from the encodes and copies as they are seen
/// and their buffers as they are committed. Textures and buffers are named
/// by their addresses and never reached.
#[derive(Clone, Debug)]
pub struct Handovers {
    /// The textures last encoded into, oldest first.
    outputs: VecDeque<usize>,
    /// The frame waiting in each output, by commit order: its output, its
    /// batch and its index.
    waiting: Vec<(usize, u64, u32)>,
    /// What the buffers not committed yet hold, in the order seen.
    staged: VecDeque<(usize, Event)>,
    /// The last frame handed over: its batch and its index, [`REAL`] for the
    /// real one.
    last: (u64, u32),
    /// The newest batch any frame was made of.
    newest: u64,
    /// The frames handed over since the last present, oldest first.
    ready: VecDeque<Handed>,
}

impl Default for Handovers {
    fn default() -> Self {
        Self::new()
    }
}

impl Handovers {
    pub fn new() -> Self {
        Self {
            outputs: VecDeque::new(),
            waiting: Vec::new(),
            staged: VecDeque::new(),
            last: NONE_YET,
            newest: NONE_YET.0,
            ready: VecDeque::new(),
        }
    }

    /// The generated frame `index` (from 1) of batch `batch` was encoded
    /// into `buffer`, to be made into the texture `output`. Batches are
    /// numbered in the order they begin, from 1.
    pub fn encoded(&mut self, buffer: usize, output: usize, batch: u64, index: u32) {
        self.outputs.retain(|known| *known != output);
        if self.outputs.len() == OUTPUTS
            && let Some(old) = self.outputs.pop_front()
        {
            self.waiting.retain(|(at, ..)| *at != old);
        }
        self.outputs.push_back(output);
        self.stage(
            buffer,
            Event::Encoded {
                output,
                batch,
                index,
            },
        );
    }

    /// Whether `texture` is an interpolator output: a copy out of any
    /// other texture is not told.
    pub fn is_output(&self, texture: usize) -> bool {
        self.outputs.contains(&texture)
    }

    /// The textures remembered as outputs, oldest first.
    pub fn outputs(&self) -> impl Iterator<Item = usize> + '_ {
        self.outputs.iter().copied()
    }

    /// A copy from `source` to `destination` was encoded into `buffer`.
    /// Whether it may hand a frame over: one out of an output, into a
    /// texture that is none (the generator's own copies go into outputs).
    /// The same copy seen again hands nothing more over.
    pub fn copied(&mut self, buffer: usize, source: usize, destination: usize) -> bool {
        if !self.is_output(source) || self.is_output(destination) {
            return false;
        }
        let copy = Event::Copied {
            source,
            destination,
        };
        // Other threads' buffers may have come between the two sightings.
        let last = self.staged.iter().rev().find(|(at, _)| *at == buffer);
        if last.is_none_or(|(_, event)| *event != copy) {
            self.stage(buffer, copy);
        }
        true
    }

    fn stage(&mut self, buffer: usize, event: Event) {
        if self.staged.len() == MOST_STAGED {
            self.staged.pop_front();
        }
        self.staged.push_back((buffer, event));
    }

    /// Whether any buffer's encodes or copies wait for its commit.
    pub fn staged(&self) -> bool {
        !self.staged.is_empty()
    }

    /// `buffers` were committed, in this order: what they hold happens now,
    /// in the order each was encoded in.
    pub fn committed(&mut self, buffers: impl IntoIterator<Item = usize>) {
        for buffer in buffers {
            let mut held = Vec::new();
            self.staged.retain(|(at, event)| {
                let of_this = *at == buffer;
                if of_this {
                    held.push(*event);
                }
                !of_this
            });
            for event in held {
                self.happened(event);
            }
        }
    }

    fn happened(&mut self, event: Event) {
        match event {
            Event::Encoded {
                output,
                batch,
                index,
            } => {
                self.newest = self.newest.max(batch);
                self.waiting.retain(|(at, ..)| *at != output);
                // A texture no longer remembered holds nothing to hand over.
                if self.is_output(output) {
                    self.waiting.push((output, batch, index));
                }
            }
            Event::Copied { source, .. } => {
                let waits = self.waiting.iter().position(|(at, ..)| *at == source);
                let waited = waits.map(|at| self.waiting.swap_remove(at));
                // One left waiting from before the last handed over never
                // was: the texture holds a real frame now. It is of the batch
                // whose frames are being handed over, or of the next once
                // that one's was; with no such batch made, it is the game's
                // own, of none.
                let handed = match waited.filter(|&(_, batch, index)| (batch, index) >= self.last) {
                    Some((_, batch, index)) => {
                        self.last = (batch, index);
                        Handed::Generated { batch, index }
                    }
                    None => {
                        let (batch, index) = self.last;
                        let batch = if index == REAL { batch + 1 } else { batch };
                        if batch > self.newest {
                            return;
                        }
                        self.last = (batch, REAL);
                        Handed::Real { batch }
                    }
                };
                if self.ready.len() == MOST_READY {
                    self.ready.pop_front();
                }
                self.ready.push_back(handed);
            }
        }
    }

    /// At one of D3DMetal's presents: the frame it shows, None when none
    /// was handed over since the last present (frame generation is off, or
    /// its copies are not seen), and how many hand-overs before it had no
    /// present of their own here (frames presented past the presenter).
    pub fn take(&mut self) -> (Option<Handed>, usize) {
        let handed = self.ready.pop_back();
        let passed = self.ready.len();
        self.ready.clear();
        (handed, passed)
    }

    /// Frame generation stopped: nothing waits to be handed over or
    /// presented, and no more frames come of the batches made. The outputs
    /// are remembered for when it starts again.
    pub fn ended(&mut self) {
        self.waiting.clear();
        self.staged.clear();
        self.ready.clear();
        self.last = (self.newest, REAL);
    }
}

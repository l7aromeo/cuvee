//! Which layer frame generation's frames come out on.
//!
//! A batch names no swap chain: NGX evaluates a frame, and D3DMetal
//! presents it on whichever layer the game's swap chain draws to. A game
//! draws to one layer at a time, but not to one for its whole run: the
//! window's layer is replaced as the game starts, and may be again when
//! its mode changes. So the batches, what the drain asks of them and a
//! refilled batch's extra frame belong to the layer D3DMetal last took a
//! drawable of, and to no other.
//!
//! A layer drawn on before is told its batches ended. Told of batches it
//! never presents, its pacer would go on holding the game for them, and
//! would be given the extra frame of a refill the layer in use asked for:
//! that layer then waits for a present that never comes, and counts every
//! batch after it a present late.
//!
//! Two layers drawn on in turn hand frame generation back and forth, so
//! neither is paced and their frames are shown as they come: batches that
//! cannot be told apart are not guessed at.

#[cfg(test)]
mod tests;

/// The layer frame generation's frames come out on, by the key pacing
/// knows it by: None until a drawable is taken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drawn(Option<usize>);

/// What a drawable taken of a layer changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// Nothing: it is the layer drawn on already.
    Same,
    /// Frame generation starts over on this layer, and ended on the layer
    /// `left` (None: none was drawn on yet).
    Moved { left: Option<usize> },
}

impl Drawn {
    /// D3DMetal takes a drawable of layer `key`.
    pub fn draw(&mut self, key: usize) -> Turn {
        if self.0 == Some(key) {
            return Turn::Same;
        }
        Turn::Moved {
            left: self.0.replace(key),
        }
    }

    /// Whether layer `key` is the one drawn on.
    pub fn is(self, key: usize) -> bool {
        self.0 == Some(key)
    }

    /// The layer drawn on.
    pub fn key(self) -> Option<usize> {
        self.0
    }
}

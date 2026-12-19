//! Where the NGX layer tells the presenter of each batch frame generation
//! starts. Both calls run on the game's thread inside NGX's evaluate and
//! release, so they never wait: a push into [`Handoff`], which D3DMetal's
//! thread takes from as it presents.

use cuvee_d3dmetal::pacing::handoff::{Batch, Handoff};

/// The batches between the game's thread and the presenter's.
static BATCHES: Handoff = Handoff::new();

/// Real frame `frame`'s batch begins, with `generated` frames before it:
/// called once its index-1 evaluate succeeded and was queued.
#[expect(dead_code, reason = "ngx.rs calls it once the NGX layer lands")]
pub(crate) fn batch(frame: u64, generated: u32) {
    BATCHES.push(Batch::Begins { frame, generated });
}

/// Frame generation stopped: its feature was released.
#[expect(dead_code, reason = "ngx.rs calls it once the NGX layer lands")]
pub(crate) fn ended() {
    BATCHES.push(Batch::Ended);
}

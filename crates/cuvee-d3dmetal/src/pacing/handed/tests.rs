use super::*;

/// Textures as a sample game uses them at 4x: a batch's first frame and
/// the real frame of the batch before share one of two, in turn; the
/// second and third frames take the other two, in turn.
const FIRST: [usize; 2] = [0xA0, 0xA3];
const LATER: [usize; 2] = [0xA1, 0xA2];
/// The swap chain's buffers.
const SCREEN: usize = 0xB0;

/// The output of frame `index` of batch `batch`.
fn output(batch: u64, index: u32) -> usize {
    let turn = (batch % 2) as usize;
    match index {
        1 => FIRST[turn],
        2 => LATER[turn],
        _ => LATER[1 - turn],
    }
}

/// The texture batch `batch`'s real frame is copied from: the next batch's
/// first output.
fn real(batch: u64) -> usize {
    output(batch + 1, 1)
}

/// What a present that shows the generated frame `index` of `batch` is told.
fn generated(batch: u64, index: u32) -> Option<Handed> {
    Some(Handed::Generated { batch, index })
}

/// What a present that shows the real frame of `batch` is told.
fn real_of(batch: u64) -> Option<Handed> {
    Some(Handed::Real { batch })
}

/// What the presents of the whole of `batch` are told.
fn whole(batch: u64) -> [Option<Handed>; 4] {
    [
        generated(batch, 1),
        generated(batch, 2),
        generated(batch, 3),
        real_of(batch),
    ]
}

/// Encodes frame `index` of `batch` and commits it, in a buffer of its own.
fn make(h: &mut Handovers, batch: u64, index: u32) {
    let buffer = 0xC000 + (batch as usize) * 8 + index as usize;
    h.encoded(buffer, output(batch, index), batch, index);
    h.committed([buffer]);
}

/// Copies `source` to the screen and commits it, in a buffer of its own.
fn hand(h: &mut Handovers, source: usize) {
    assert!(h.copied(0xD000, source, SCREEN));
    h.committed([0xD000]);
}

/// After the first batch: its real frame is copied from a texture that is
/// no output yet, so its present is told nothing.
fn begun() -> Handovers {
    let mut h = Handovers::new();
    for index in 1..=3 {
        make(&mut h, 1, index);
        hand(&mut h, output(1, index));
    }
    assert!(!h.copied(0xD000, real(1), SCREEN));
    h.take();
    h
}

/// A whole batch as the game runs it, each frame presented as it is handed
/// over: what the presents were told.
fn batch(h: &mut Handovers, batch: u64) -> Vec<Option<Handed>> {
    let mut told = Vec::new();
    for index in 1..=3 {
        make(h, batch, index);
        hand(h, output(batch, index));
        told.push(h.take().0);
    }
    hand(h, real(batch));
    told.push(h.take().0);
    told
}

#[test]
fn each_present_is_told_its_frame() {
    let mut h = Handovers::new();
    // The first batch's real frame comes from a texture not yet an output.
    for index in 1..=3 {
        make(&mut h, 1, index);
        hand(&mut h, output(1, index));
        assert_eq!(h.take(), (generated(1, index), 0));
    }
    assert!(!h.copied(0xD000, real(1), SCREEN), "not known as an output");
    assert_eq!(h.take(), (None, 0));
    for n in 2..8 {
        assert_eq!(batch(&mut h, n), whole(n));
    }
}

#[test]
fn a_copy_seen_twice_hands_its_frame_over_once() {
    // A whole-texture copy makes its copy through the method for slices,
    // so both wrapped methods see it, one after the other.
    let mut h = begun();
    let mut told = Vec::new();
    for index in 1..=3 {
        make(&mut h, 2, index);
    }
    for source in [output(2, 1), output(2, 2), output(2, 3), real(2)] {
        assert!(h.copied(0xD000, source, SCREEN));
        assert!(h.copied(0xD000, source, SCREEN), "still one of an output");
        h.committed([0xD000]);
        let (frame, passed) = h.take();
        assert_eq!(passed, 0);
        told.push(frame);
    }
    assert_eq!(told, whole(2));
}

#[test]
fn a_copy_seen_twice_with_another_threads_between_hands_over_once() {
    let mut h = begun();
    make(&mut h, 2, 1);
    make(&mut h, 2, 2);
    // Another thread encodes the next frame's copy between the two
    // sightings of this one.
    assert!(h.copied(0xD001, output(2, 1), SCREEN));
    assert!(h.copied(0xD002, output(2, 2), SCREEN + 1));
    assert!(h.copied(0xD001, output(2, 1), SCREEN));
    h.committed([0xD001]);
    assert_eq!(h.take(), (generated(2, 1), 0));
    h.committed([0xD002]);
    assert_eq!(h.take(), (generated(2, 2), 0));
}

/// A game may ask for the same frame of a batch twice.
#[test]
fn a_frame_made_twice_is_told_as_itself_both_times() {
    let mut h = begun();
    for (index, times) in [(1, 1), (2, 2), (3, 1)] {
        for _ in 0..times {
            make(&mut h, 2, index);
            hand(&mut h, output(2, index));
            assert_eq!(h.take(), (generated(2, index), 0));
        }
    }
    hand(&mut h, real(2));
    assert_eq!(h.take(), (real_of(2), 0));
}

#[test]
fn copies_that_differ_hand_over_each() {
    let mut h = begun();
    make(&mut h, 2, 1);
    make(&mut h, 2, 2);
    // Another source.
    assert!(h.copied(0xD000, output(2, 1), SCREEN));
    assert!(h.copied(0xD000, output(2, 2), SCREEN));
    h.committed([0xD000]);
    assert_eq!(h.take(), (generated(2, 2), 1));
    // Batches enough for each copy below to be of one.
    for n in 3..6 {
        make(&mut h, n, 2);
    }
    // Another destination.
    assert!(h.copied(0xD000, real(2), SCREEN));
    assert!(h.copied(0xD000, real(2), SCREEN + 1));
    h.committed([0xD000]);
    assert_eq!(h.take(), (real_of(3), 1));
    // Another buffer.
    assert!(h.copied(0xD001, real(2), SCREEN));
    assert!(h.copied(0xD002, real(2), SCREEN));
    h.committed([0xD001, 0xD002]);
    assert_eq!(h.take(), (real_of(5), 1));
}

#[test]
fn the_same_copy_after_a_new_frame_was_made_hands_that_frame_over() {
    let mut h = begun();
    make(&mut h, 2, 1);
    // In one buffer: batch 2's real frame goes out, batch 3's first is made
    // into the same texture, and goes out the same way.
    assert_eq!(real(2), output(3, 1));
    assert!(h.copied(0xD000, real(2), SCREEN));
    h.encoded(0xD000, output(3, 1), 3, 1);
    assert!(h.copied(0xD000, output(3, 1), SCREEN));
    h.committed([0xD000]);
    assert_eq!(h.take(), (generated(3, 1), 1));
}

#[test]
fn a_batch_made_before_its_first_copy_is_told_right() {
    // The order D3DMetal commits in at a steady pace: a batch's frames are
    // made ahead of their copies, right after the last batch's real frame
    // was copied.
    let mut h = begun();
    for n in 2..6 {
        for index in 1..=3 {
            make(&mut h, n, index);
        }
        let mut told = Vec::new();
        for source in [output(n, 1), output(n, 2), output(n, 3), real(n)] {
            hand(&mut h, source);
            told.push(h.take().0);
        }
        assert_eq!(told, whole(n));
    }
}

/// In a game with a texture more, the next batch's first frame can be made
/// while the last of the batch before still waits.
#[test]
fn a_frame_copied_after_the_next_batch_began_is_told_as_its_own() {
    let mut h = begun();
    batch(&mut h, 2);
    for index in 1..=3 {
        make(&mut h, 3, index);
    }
    hand(&mut h, output(3, 1));
    hand(&mut h, output(3, 2));
    h.take();
    let other = 0xA9;
    h.encoded(0xC200, other, 4, 1);
    h.committed([0xC200]);
    hand(&mut h, output(3, 3));
    assert_eq!(h.take(), (generated(3, 3), 0));
    hand(&mut h, real(3));
    assert_eq!(h.take(), (real_of(3), 0));
    hand(&mut h, other);
    assert_eq!(h.take(), (generated(4, 1), 0));
}

#[test]
fn a_generated_frame_left_out_is_not_handed_over_and_the_next_are_told_right() {
    let mut h = begun();
    batch(&mut h, 2);
    // Batch 3's third frame is made and never copied: its real frame
    // follows the second.
    for index in 1..=3 {
        make(&mut h, 3, index);
        if index < 3 {
            hand(&mut h, output(3, index));
            assert_eq!(h.take().0, generated(3, index));
        }
    }
    hand(&mut h, real(3));
    assert_eq!(h.take(), (real_of(3), 0));
    // The frame left waiting is overwritten by batch 4's second frame, in
    // the same texture, and never told.
    assert_eq!(output(3, 3), output(4, 2));
    assert_eq!(batch(&mut h, 4), whole(4));
}

#[test]
fn a_first_frame_left_out_is_not_taken_for_the_real_frame_copied_from_its_texture() {
    let mut h = begun();
    batch(&mut h, 2);
    // Batch 3's first frame is left out; batch 4's real frame is copied
    // from the texture it waits in.
    for index in 1..=3 {
        make(&mut h, 3, index);
    }
    hand(&mut h, output(3, 2));
    hand(&mut h, output(3, 3));
    hand(&mut h, real(3));
    h.take();
    for index in 1..=3 {
        make(&mut h, 4, index);
        hand(&mut h, output(4, index));
        assert_eq!(h.take().0, generated(4, index));
    }
    assert_eq!(real(4), output(3, 1));
    hand(&mut h, real(4));
    assert_eq!(h.take(), (real_of(4), 0), "batch 3's frame is past");
}

#[test]
fn a_whole_batch_left_out_leaves_its_real_frame_real() {
    let mut h = begun();
    batch(&mut h, 2);
    for index in 1..=3 {
        make(&mut h, 3, index);
    }
    hand(&mut h, real(3));
    assert_eq!(h.take(), (real_of(3), 0));
    assert_eq!(batch(&mut h, 4), whole(4));
}

/// A batch evaluated right before frame generation is switched off is never
/// presented, not even its real frame as one of a batch.
#[test]
fn a_batch_that_never_comes_leaves_the_next_ones_frames_their_own() {
    let mut h = begun();
    batch(&mut h, 2);
    for index in 1..=3 {
        make(&mut h, 3, index);
    }
    assert_eq!(batch(&mut h, 4), whole(4));
}

/// The game's own frames can come out of a texture that was an output while
/// frame generation is off. Told as the real frames of batches to come, they
/// would leave every batch after them told as the one before.
#[test]
fn a_real_frame_of_no_batch_made_is_told_nothing() {
    let mut h = begun();
    batch(&mut h, 2);
    for _ in 0..3 {
        hand(&mut h, real(2));
        assert_eq!(h.take(), (None, 0));
    }
    for n in 3..5 {
        assert_eq!(batch(&mut h, n), whole(n));
    }
}

#[test]
fn the_order_buffers_are_committed_in_decides_not_the_order_they_were_encoded_in() {
    let mut h = begun();
    batch(&mut h, 2);
    for index in 1..=3 {
        make(&mut h, 3, index);
        hand(&mut h, output(3, index));
        h.take();
    }
    // Batch 4's first frame is encoded, on another thread, before batch
    // 3's real frame is copied out of the same texture; the copy's buffer
    // is committed first, as the GPU must run it.
    let (encode, copy) = (0xC100, 0xD100);
    assert_eq!(real(3), output(4, 1));
    h.encoded(encode, output(4, 1), 4, 1);
    assert!(h.copied(copy, real(3), SCREEN));
    h.committed([copy]);
    assert_eq!(h.take(), (real_of(3), 0));
    h.committed([encode]);
    hand(&mut h, output(4, 1));
    assert_eq!(h.take(), (generated(4, 1), 0));
}

#[test]
fn buffers_of_one_commit_happen_in_its_order() {
    let mut h = begun();
    batch(&mut h, 2);
    make(&mut h, 3, 1);
    make(&mut h, 3, 2);
    // The second frame's copy is encoded before the first's, each in its
    // buffer; one commit takes the first's buffer first.
    assert!(h.copied(0xD2, output(3, 2), SCREEN));
    assert!(h.copied(0xD1, output(3, 1), SCREEN));
    h.committed([0xD1, 0xD2]);
    // Two hand-overs for one present: the latest is its own.
    assert_eq!(h.take(), (generated(3, 2), 1));
    assert_eq!(h.take(), (None, 0));
}

#[test]
fn a_buffer_keeps_what_it_holds_until_it_is_committed() {
    let mut h = begun();
    make(&mut h, 2, 1);
    assert!(!h.staged());
    assert!(h.copied(0xD1, output(2, 1), SCREEN));
    assert!(h.staged());
    h.committed([0xD9]);
    assert_eq!(h.take(), (None, 0), "another buffer's commit");
    assert!(h.staged());
    h.committed([0xD1]);
    assert!(!h.staged());
    assert_eq!(h.take(), (generated(2, 1), 0));
    // The buffer is used again: only what it holds since its commit.
    h.committed([0xD1]);
    assert_eq!(h.take(), (None, 0));
}

#[test]
fn a_buffer_holds_its_encode_and_its_copy_in_the_order_encoded() {
    let mut h = begun();
    h.encoded(0xC1, output(2, 1), 2, 1);
    assert!(h.copied(0xC1, output(2, 1), SCREEN));
    h.committed([0xC1]);
    assert_eq!(h.take(), (generated(2, 1), 0));
}

#[test]
fn only_copies_out_of_an_output_into_another_texture_hand_over() {
    let mut h = Handovers::new();
    make(&mut h, 1, 1);
    make(&mut h, 1, 2);
    assert!(!h.copied(0xD1, 0xEE, SCREEN), "not out of an output");
    assert!(
        !h.copied(0xD1, output(1, 1), output(1, 2)),
        "into an output: the generator's own"
    );
    assert!(!h.staged());
    h.committed([0xD1]);
    assert_eq!(h.take(), (None, 0));
}

#[test]
fn presents_that_took_no_hand_over_are_counted_passed() {
    let mut h = begun();
    for index in 1..=3 {
        make(&mut h, 2, index);
        hand(&mut h, output(2, index));
    }
    assert_eq!(h.take(), (generated(2, 3), 2));
}

#[test]
fn hand_overs_no_present_takes_do_not_pile_up() {
    let mut h = begun();
    let last = 1 + MOST_READY as u64;
    for n in 2..=last {
        for index in 1..=3 {
            make(&mut h, n, index);
            hand(&mut h, output(n, index));
        }
    }
    assert_eq!(h.take(), (generated(last, 3), MOST_READY - 1));
}

#[test]
fn buffers_never_committed_do_not_pile_up() {
    let mut h = Handovers::new();
    make(&mut h, 1, 1);
    for buffer in 0..MOST_STAGED + 5 {
        assert!(h.copied(0xE000 + buffer, output(1, 1), SCREEN));
    }
    // The oldest were let go: their commit hands nothing over.
    h.committed(0xE000..0xE005);
    assert_eq!(h.take(), (None, 0));
    h.committed([0xE005]);
    assert_eq!(h.take(), (generated(1, 1), 0));
}

#[test]
fn only_the_last_outputs_are_remembered() {
    let mut h = Handovers::new();
    for n in 0..OUTPUTS {
        h.encoded(0xC1, 0x100 + n, 1, 1);
    }
    h.committed([0xC1]);
    assert!(h.is_output(0x100));
    assert_eq!(h.outputs().count(), OUTPUTS);
    // One more: the oldest is forgotten, and what waited in it.
    h.encoded(0xC1, 0x200, 1, 2);
    h.committed([0xC1]);
    assert!(!h.is_output(0x100));
    assert!(h.is_output(0x101) && h.is_output(0x200));
    assert_eq!(h.outputs().count(), OUTPUTS);
    assert!(!h.copied(0xD1, 0x100, SCREEN));
    // Encoded into again, an output is the newest.
    h.encoded(0xC1, 0x101, 1, 3);
    assert_eq!(h.outputs().last(), Some(0x101));
    assert_eq!(h.outputs().count(), OUTPUTS);
}

#[test]
fn forgetting_an_output_keeps_the_frames_waiting_in_the_others() {
    // One output more than are remembered, a frame waiting in each.
    let mut h = Handovers::new();
    for n in 0..=OUTPUTS {
        h.encoded(0xC1, 0x100 + n, 1, 1 + n as u32);
    }
    h.committed([0xC1]);
    let first = h.clone();
    for n in 1..=OUTPUTS {
        let mut h = first.clone();
        hand(&mut h, 0x100 + n);
        assert_eq!(h.take(), (generated(1, 1 + n as u32), 0));
    }
    // And again with every encode committed before the last is made.
    let mut h = Handovers::new();
    for n in 0..OUTPUTS {
        h.encoded(0xC1, 0x100 + n, 1, 1 + n as u32);
    }
    h.committed([0xC1]);
    h.encoded(0xC2, 0x200, 1, 9);
    h.committed([0xC2]);
    hand(&mut h, 0x101);
    assert_eq!(h.take(), (generated(1, 2), 0));
}

#[test]
fn an_encode_into_a_texture_forgotten_before_its_commit_leaves_nothing_waiting() {
    let mut h = Handovers::new();
    h.encoded(0xC1, 0x100, 1, 1);
    for n in 1..=OUTPUTS {
        h.encoded(0xC2, 0x100 + n, 1, 2);
    }
    h.committed([0xC1, 0xC2]);
    assert!(!h.is_output(0x100));
    // Remembered again by a later encode not yet committed, its copy hands
    // over the real frame: nothing waits there.
    h.encoded(0xC3, 0x100, 2, 1);
    assert!(h.copied(0xD1, 0x100, SCREEN));
    h.committed([0xD1]);
    assert_eq!(h.take(), (real_of(1), 0));
}

#[test]
fn frame_generation_ending_forgets_what_waited() {
    let mut h = begun();
    make(&mut h, 2, 1);
    make(&mut h, 2, 2);
    hand(&mut h, output(2, 1));
    assert!(h.copied(0xD1, output(2, 2), SCREEN));
    h.ended();
    assert!(!h.staged());
    assert_eq!(h.take(), (None, 0));
    // Its outputs are still known; a frame made before does not wait, and
    // its batch has no frame more to come.
    assert!(h.is_output(output(2, 2)));
    hand(&mut h, output(2, 2));
    assert_eq!(h.take(), (None, 0));
    assert_eq!(batch(&mut h, 3), whole(3));
}

#[test]
fn a_batch_made_before_frame_generation_ended_has_no_real_frame_to_come() {
    let mut h = begun();
    for n in 2..4 {
        for index in 1..=3 {
            make(&mut h, n, index);
        }
        h.ended();
    }
    // Batch 4 has its generated frames left out.
    make(&mut h, 4, 1);
    hand(&mut h, real(4));
    assert_eq!(h.take(), (real_of(4), 0));
}

use super::*;

/// What is told at each frame, placed so many slots after the one before.
fn told(slots: &[i64]) -> Vec<u32> {
    let mut s = Skips::default();
    slots
        .iter()
        .map(|&n| {
            s.placed(n);
            s.lasting()
        })
        .collect()
}

#[test]
fn a_slot_left_empty_is_told_once() {
    assert_eq!(told(&[1, 1, 2, 1, 1]), [0, 0, 1, 0, 0]);
    assert_eq!(told(&[1, 1, 6, 1]), [0, 0, 5, 0], "a hitch's five");
}

#[test]
fn slots_left_empty_and_shared_in_turn_tell_the_first_alone() {
    // Before the first there is nothing to set it against.
    assert_eq!(told(&[1, 2, 0, 2, 0, 1, 2, 0]), [0, 1, 0, 0, 0, 0, 0, 0]);
    // The shared one first: the empty one after it puts it right.
    assert_eq!(told(&[1, 0, 2, 0, 2]), [0, 0, 0, 0, 0]);
    // One more left empty than shared.
    assert_eq!(told(&[1, 0, 2, 2, 0]), [0, 0, 0, 1, 0]);
}

#[test]
fn the_first_frame_placed_tells_nothing() {
    assert_eq!(told(&[100, 1]), [0, 0]);
}

/// A frame placed on the slot of the one before it, `after` frames each on
/// the next slot, then a slot left empty: what that one tells.
fn empty_after_shared(after: usize) -> u32 {
    let mut slots = vec![1, 0];
    slots.extend(std::iter::repeat_n(1, after));
    slots.push(2);
    told(&slots).pop().unwrap()
}

#[test]
fn a_slot_shared_before_all_the_frames_a_round_starts_from_is_past() {
    // Of the frames set against, the oldest was placed before the shared
    // slot, or no longer.
    assert_eq!(empty_after_shared(STEADY - 2), 0);
    assert_eq!(empty_after_shared(STEADY - 1), 1);
}

#[test]
fn slots_of_the_drains_own_are_not_told() {
    let mut s = Skips::default();
    s.placed(1);
    assert_eq!(s.lasting(), 0);
    // A drained batch's empty slot, among three frames.
    for slots in [1, 2, 1] {
        s.placed(slots);
    }
    s.own(1);
    assert_eq!(s.lasting(), 0);
    // A refilled batch's shared one: the empty slot after it is the
    // schedule's.
    for slots in [1, 1, 0, 1] {
        s.placed(slots);
    }
    s.own(-1);
    assert_eq!(s.lasting(), 0);
    s.placed(2);
    assert_eq!(s.lasting(), 1);
}

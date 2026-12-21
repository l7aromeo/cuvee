use super::*;

#[test]
fn presents_copied_out_in_their_order_are_in_order() {
    let order = Order::new();
    let (a, b, c) = (order.presented(), order.presented(), order.presented());
    assert_eq!((a, b, c), (1, 2, 3));
    assert!(order.copied(a));
    assert!(order.copied(b));
    assert!(order.copied(c));
}

#[test]
fn a_present_copied_out_after_a_later_one_is_out_of_order() {
    let order = Order::new();
    let (a, b) = (order.presented(), order.presented());
    assert!(order.copied(b));
    assert!(!order.copied(a));
}

#[test]
fn a_ring_frame_copied_out_after_a_frame_that_bypassed_the_ring_is_out_of_order() {
    let order = Order::new();
    let ring = order.presented();
    order.bypassed();
    assert!(!order.copied(ring));
    // Ring frames presented after the bypass are in order.
    let next = order.presented();
    assert!(order.copied(next));
}

#[test]
fn the_same_frame_copied_again_is_in_order() {
    let order = Order::new();
    let a = order.presented();
    assert!(order.copied(a));
    assert!(order.copied(a));
}

#[test]
fn a_frame_never_numbered_is_in_order() {
    let order = Order::new();
    let a = order.presented();
    assert!(order.copied(a));
    assert!(order.copied(0));
}

/// A copy-out at `copy_at`.
fn at(copy_at: f64) -> Fate {
    Fate::CopyAt {
        copy_at,
        slot: copy_at + 0.01,
    }
}

#[test]
fn a_frame_waits_for_one_already_committed() {
    assert!(waits_for(None, Fate::CopyNow));
    assert!(waits_for(None, at(1.0)));
}

#[test]
fn a_frame_copied_at_the_same_time_or_later_waits() {
    assert!(waits_for(Some(1.0), at(1.0)));
    assert!(waits_for(Some(1.0), at(1.01)));
}

#[test]
fn a_frame_copied_before_the_one_it_follows_does_not_wait() {
    assert!(!waits_for(Some(1.0), at(0.99)));
    assert!(!waits_for(Some(1.0), Fate::CopyNow));
}

#[test]
fn a_dropped_frame_waits_for_nothing() {
    assert!(!waits_for(None, Fate::Drop));
    assert!(!waits_for(Some(1.0), Fate::Drop));
}

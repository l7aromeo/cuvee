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
fn a_copy_out_waits_for_the_one_before_it_on_its_layer() {
    let mut before = Before::new();
    assert_eq!(before.copy(1, "a", 2), None, "the first waits for none");
    assert_eq!(before.copy(1, "b", 4), Some(("a", 2)));
    // For the one before it only, not an older one.
    assert_eq!(before.copy(1, "a", 6), Some(("b", 4)));
}

#[test]
fn a_copy_out_does_not_wait_for_another_layers() {
    let mut before = Before::new();
    before.copy(1, "a", 2);
    assert_eq!(before.copy(2, "b", 2), None);
    // Nor for its own layer's from before the other's.
    assert_eq!(before.copy(1, "c", 4), None);
    assert_eq!(before.copy(1, "a", 6), Some(("c", 4)));
}

#[test]
fn only_a_copy_out_still_to_end_is_waited_for() {
    assert!(unended(3, 4));
    assert!(!unended(4, 4));
    assert!(!unended(6, 4), "the slot was used again since");
}

#[test]
fn a_frame_never_numbered_is_in_order() {
    let order = Order::new();
    let a = order.presented();
    assert!(order.copied(a));
    assert!(order.copied(0));
}

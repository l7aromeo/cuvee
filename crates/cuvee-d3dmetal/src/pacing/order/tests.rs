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

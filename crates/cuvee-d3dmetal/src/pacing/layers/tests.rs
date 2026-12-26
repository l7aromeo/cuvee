use super::*;

#[test]
fn the_first_layer_drawn_on_leaves_none() {
    let mut drawn = Drawn::default();
    assert_eq!(drawn.key(), None);
    assert!(!drawn.is(1));
    assert_eq!(drawn.draw(1), Turn::Moved { left: None });
    assert_eq!(drawn.key(), Some(1));
    assert!(drawn.is(1) && !drawn.is(2));
}

#[test]
fn the_layer_drawn_on_again_changes_nothing() {
    let mut drawn = Drawn::default();
    drawn.draw(1);
    assert_eq!(drawn.draw(1), Turn::Same);
    assert!(drawn.is(1));
}

#[test]
fn another_layer_takes_over_and_names_the_one_left() {
    let mut drawn = Drawn::default();
    drawn.draw(1);
    assert_eq!(drawn.draw(2), Turn::Moved { left: Some(1) });
    assert!(drawn.is(2) && !drawn.is(1));
    // Drawn on in turn, each leaves the other.
    assert_eq!(drawn.draw(1), Turn::Moved { left: Some(2) });
    assert_eq!(drawn.key(), Some(1));
}

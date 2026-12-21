use super::*;

const REFRESH: f64 = 0.01;

/// A drain to Core Animation's own refresh: the drain's mechanics with no
/// spare in the way.
fn full() -> Drain {
    let mut drain = Drain::default();
    drain.set_depth(Depth::Full);
    drain
}

/// A drain that keeps the spare, as by default.
fn spare() -> Drain {
    Drain::default()
}

/// The slot of refresh `k`.
fn slot(k: u32) -> f64 {
    1.0 + f64::from(k) * REFRESH
}

/// The frame of slot `k` shown `late` refreshes after it.
fn frame(drain: &mut Drain, k: u32, late: u32) {
    drain.reached(slot(k), slot(k + late), REFRESH);
}

/// A round from frame `k`, shown `late` refreshes behind: each drain it
/// owes taken, its empty slot left between frames `b` and `b + 2`, its
/// frame dropped, and those frames shown, the one after the hole a refresh
/// less late when the drain `works`, else as late (the hole repeated the
/// frame before it). The drains it took.
fn round(drain: &mut Drain, k: u32, late: u32, works: bool) -> u32 {
    frame(drain, k, late);
    // The batches in a row the round drains, then their frames.
    let mut taken = 0;
    while drain.signal() == Some(Ask::Drain) {
        drain.taken(Ask::Drain);
        taken += 1;
    }
    let mut late = late;
    for i in 0..taken {
        let b = k + 10 * (i + 1);
        drain.hole(slot(b), slot(b + 2));
        drain.dropped(Some(slot(b + 3)));
        frame(drain, b, late);
        if works {
            late -= 1;
        }
        frame(drain, b + 2, late);
        frame(drain, b + 4, late);
    }
    taken
}

#[test]
fn frames_at_core_animations_own_refresh_want_no_drain() {
    let mut drain = full();
    for k in 0..100 {
        frame(&mut drain, k, FLOOR);
    }
    assert!(drain.wants() == Ask::Nothing);
}

#[test]
fn a_frame_a_refresh_late_wants_a_drain() {
    let mut drain = full();
    frame(&mut drain, 0, FLOOR);
    frame(&mut drain, 1, FLOOR + 1);
    assert!(drain.wants() == Ask::Drain);
}

#[test]
fn frames_not_shown_or_on_no_known_refresh_tell_nothing() {
    let mut drain = full();
    drain.reached(1.0, 0.0, REFRESH);
    drain.reached(1.0, 1.5, 0.0);
    assert!(drain.wants() == Ask::Nothing);
}

#[test]
fn the_generator_is_told_once_until_it_answers() {
    let mut drain = full();
    frame(&mut drain, 0, FLOOR + 1);
    assert!(drain.signal() == Some(Ask::Drain));
    frame(&mut drain, 1, FLOOR + 1);
    assert!(drain.signal() != Some(Ask::Drain), "told already");
    drain.refused();
    assert!(
        drain.signal() == Some(Ask::Drain),
        "asked again after a batch that could not drain"
    );
}

#[test]
fn a_drain_waits_until_a_frame_placed_after_its_drop_is_shown() {
    let mut drain = full();
    frame(&mut drain, 0, FLOOR + 1);
    assert!(drain.signal() == Some(Ask::Drain));
    drain.taken(Ask::Drain);
    assert!(drain.wants() == Ask::Nothing);
    // Frames placed before the drop, still late: old news.
    frame(&mut drain, 1, FLOOR + 2);
    drain.dropped(Some(slot(2)));
    frame(&mut drain, 2, FLOOR + 2);
    assert!(drain.wants() == Ask::Nothing);
    assert!(drain.signal() != Some(Ask::Drain));
    // The first frame placed after the drop, one refresh closer.
    frame(&mut drain, 4, FLOOR + 1);
    assert!(drain.wants() == Ask::Drain);
    assert_eq!(drain.drains(), 1);
}

#[test]
fn a_drain_with_no_frame_placed_before_it_ends_at_the_next_shown() {
    let mut drain = full();
    frame(&mut drain, 0, FLOOR + 1);
    drain.taken(Ask::Drain);
    drain.dropped(None);
    frame(&mut drain, 1, FLOOR + 1);
    assert!(drain.wants() == Ask::Drain);
}

#[test]
fn a_drop_with_no_drain_under_way_is_not_awaited() {
    let mut drain = full();
    drain.dropped(Some(slot(0)));
    frame(&mut drain, 1, FLOOR + 1);
    assert!(drain.wants() == Ask::Drain);
    assert_eq!(drain.drains(), 0);
}

#[test]
fn a_cancelled_drain_is_wanted_again() {
    let mut drain = full();
    frame(&mut drain, 0, FLOOR + 1);
    assert!(drain.signal() == Some(Ask::Drain));
    drain.taken(Ask::Drain);
    drain.cancelled();
    assert!(drain.wants() == Ask::Drain);
    assert!(drain.signal() == Some(Ask::Drain));
    assert_eq!(drain.drains(), 0);
}

#[test]
fn a_drain_already_dropped_is_not_cancelled() {
    let mut drain = full();
    frame(&mut drain, 0, FLOOR + 1);
    drain.taken(Ask::Drain);
    drain.dropped(Some(slot(0)));
    drain.cancelled();
    assert!(drain.wants() == Ask::Nothing);
    assert_eq!(drain.drains(), 1);
}

#[test]
fn a_stall_two_refreshes_deep_drains_two_batches_in_a_row() {
    let mut drain = full();
    frame(&mut drain, 0, FLOOR + 2);
    assert!(drain.signal() == Some(Ask::Drain));
    drain.taken(Ask::Drain);
    drain.dropped(Some(slot(1)));
    assert!(drain.signal() == Some(Ask::Drain), "the next batch at once");
    drain.taken(Ask::Drain);
    // The first drop's next frame, while the second batch's waits.
    frame(&mut drain, 3, FLOOR + 1);
    drain.dropped(Some(slot(5)));
    frame(&mut drain, 4, FLOOR + 1);
    assert!(drain.wants() == Ask::Nothing, "the round is not over");
    frame(&mut drain, 7, FLOOR);
    assert!(drain.wants() == Ask::Nothing);
    assert_eq!((drain.drains(), drain.floor()), (2, FLOOR));
}

#[test]
fn frames_seen_late_during_a_round_add_no_drains() {
    let mut drain = full();
    frame(&mut drain, 0, FLOOR + 1);
    assert!(drain.signal() == Some(Ask::Drain));
    drain.taken(Ask::Drain);
    // A second stall while the drained batch is under way.
    frame(&mut drain, 1, FLOOR + 3);
    assert!(drain.wants() == Ask::Nothing);
    drain.dropped(Some(slot(2)));
    // Its frames are counted once the round is over.
    frame(&mut drain, 4, FLOOR + 2);
    assert!(drain.signal() == Some(Ask::Drain));
    drain.taken(Ask::Drain);
    assert!(drain.signal() == Some(Ask::Drain));
    drain.taken(Ask::Drain);
    assert!(drain.signal() != Some(Ask::Drain));
}

#[test]
fn drains_that_catch_up_keep_the_floor() {
    let mut drain = full();
    for k in 0..10 {
        assert_eq!(round(&mut drain, k * 100, FLOOR + 1, true), 1);
    }
    assert_eq!(
        (drain.floor(), drain.rises(), drain.drains()),
        (FLOOR, 0, 10)
    );
}

#[test]
fn one_drain_whose_hole_repeats_keeps_the_floor() {
    let mut drain = full();
    round(&mut drain, 0, FLOOR + 1, false);
    assert_eq!(drain.floor(), FLOOR);
}

#[test]
fn two_drains_in_a_row_whose_holes_repeat_raise_the_floor() {
    let mut drain = full();
    round(&mut drain, 0, FLOOR + 1, false);
    round(&mut drain, 100, FLOOR + 1, false);
    assert_eq!((drain.floor(), drain.rises()), (FLOOR + 1, 1));
    // That lateness is now the floor.
    frame(&mut drain, 200, FLOOR + 1);
    assert!(drain.wants() == Ask::Nothing);
}

#[test]
fn a_drain_that_catches_up_between_two_that_repeat_keeps_the_floor() {
    let mut drain = full();
    round(&mut drain, 0, FLOOR + 1, false);
    round(&mut drain, 100, FLOOR + 1, true);
    round(&mut drain, 200, FLOOR + 1, false);
    assert_eq!(drain.floor(), FLOOR);
}

#[test]
fn a_stall_of_two_refreshes_across_a_hole_is_no_repeat() {
    let mut drain = full();
    for k in 0..4 {
        frame(&mut drain, k * 100, FLOOR + 1);
        assert!(drain.signal() == Some(Ask::Drain));
        drain.taken(Ask::Drain);
        let b = k * 100 + 10;
        drain.hole(slot(b), slot(b + 2));
        drain.dropped(Some(slot(b + 3)));
        frame(&mut drain, b, FLOOR + 1);
        frame(&mut drain, b + 2, FLOOR + 2);
        frame(&mut drain, b + 4, FLOOR);
    }
    assert_eq!(drain.floor(), FLOOR);
}

#[test]
fn a_hole_whose_frame_after_is_never_seen_is_left() {
    let mut drain = full();
    for k in 0..2 {
        frame(&mut drain, k * 100, FLOOR + 1);
        assert!(drain.signal() == Some(Ask::Drain));
        drain.taken(Ask::Drain);
        let b = k * 100 + 10;
        drain.hole(slot(b), slot(b + 2));
        drain.dropped(Some(slot(b + 3)));
        frame(&mut drain, b, FLOOR + 1);
        // b + 2 never shown; a later frame as late as b.
        frame(&mut drain, b + 4, FLOOR + 1);
    }
    assert_eq!(drain.floor(), FLOOR);
}

#[test]
fn the_floor_rises_no_further_than_the_most() {
    let mut drain = full();
    for k in 0..40 {
        let late = drain.floor() + 1;
        round(&mut drain, k * 100, late, false);
    }
    assert_eq!(drain.floor(), MOST_FLOOR);
}

#[test]
fn a_round_owes_no_more_drains_than_core_animation_queues() {
    let mut drain = full();
    assert_eq!(round(&mut drain, 0, FLOOR + 10, true), MOST_FLOOR);
}

#[test]
fn a_reset_ends_the_round_and_keeps_the_floor() {
    let mut drain = full();
    round(&mut drain, 0, FLOOR + 1, false);
    round(&mut drain, 100, FLOOR + 1, false);
    frame(&mut drain, 200, FLOOR + 2);
    drain.taken(Ask::Drain);
    drain.reset();
    assert_eq!(
        (drain.floor(), drain.drains(), drain.rises()),
        (FLOOR + 1, 3, 1)
    );
    assert!(drain.wants() == Ask::Nothing);
    frame(&mut drain, 300, FLOOR + 2);
    assert!(
        drain.wants() == Ask::Drain,
        "no round awaited after a reset"
    );
}

#[test]
fn in_a_row_the_next_batch_is_drained_at_once() {
    let mut drain = full();
    frame(&mut drain, 0, FLOOR + 2);
    assert!(drain.signal() == Some(Ask::Drain));
    drain.taken(Ask::Drain);
    assert!(drain.signal() == Some(Ask::Drain));
}

#[test]
fn spaced_a_batch_begins_between_two_drains() {
    let mut drain = full();
    drain.set_spacing(Spacing::Spaced);
    frame(&mut drain, 0, FLOOR + 2);
    assert!(drain.signal() == Some(Ask::Drain));
    drain.taken(Ask::Drain);
    assert!(drain.signal() != Some(Ask::Drain));
    drain.batch();
    assert!(drain.signal() == Some(Ask::Drain));
}

#[test]
fn a_reset_keeps_the_spacing() {
    let mut drain = full();
    drain.set_spacing(Spacing::Spaced);
    drain.reset();
    frame(&mut drain, 0, FLOOR + 2);
    drain.taken(Ask::Drain);
    assert!(drain.wants() == Ask::Nothing);
}

#[test]
fn the_setting_names_the_spacing() {
    assert_eq!(Spacing::from_setting(None), Some(Spacing::InARow));
    assert_eq!(
        Spacing::from_setting(Some("in-a-row")),
        Some(Spacing::InARow)
    );
    assert_eq!(Spacing::from_setting(Some("spaced")), Some(Spacing::Spaced));
    assert_eq!(Spacing::from_setting(Some("soft")), None);
}

#[test]
fn frames_with_the_spare_queued_want_nothing() {
    let mut drain = spare();
    for k in 0..100 {
        frame(&mut drain, k, FLOOR + SPARE);
    }
    assert_eq!(drain.wants(), Ask::Nothing);
}

#[test]
fn a_frame_deeper_than_the_spare_wants_a_drain() {
    let mut drain = spare();
    frame(&mut drain, 0, FLOOR + SPARE + 1);
    assert_eq!(drain.signal(), Some(Ask::Drain));
}

#[test]
fn a_frame_with_the_spare_used_up_wants_one_refill() {
    let mut drain = spare();
    frame(&mut drain, 0, FLOOR);
    assert_eq!(drain.signal(), Some(Ask::Refill));
    drain.taken(Ask::Refill);
    assert_eq!(drain.wants(), Ask::Nothing, "one refill a round");
    assert_eq!(drain.refills(), 1);
    assert_eq!(drain.drains(), 0);
}

#[test]
fn draining_to_core_animation_alone_never_refills() {
    let mut drain = full();
    frame(&mut drain, 0, FLOOR);
    assert_eq!(drain.wants(), Ask::Nothing);
    frame(&mut drain, 1, FLOOR - 1);
    assert_eq!(drain.wants(), Ask::Nothing);
}

#[test]
fn a_refill_waits_until_a_frame_placed_after_its_extra_frame_is_shown() {
    let mut drain = spare();
    frame(&mut drain, 0, FLOOR);
    assert_eq!(drain.signal(), Some(Ask::Refill));
    drain.taken(Ask::Refill);
    // Frames placed before the extra frame are read during the round.
    frame(&mut drain, 4, FLOOR);
    assert_eq!(drain.wants(), Ask::Nothing);
    drain.added(slot(8));
    frame(&mut drain, 8, FLOOR + SPARE);
    assert_eq!(drain.wants(), Ask::Nothing, "the extra frame itself");
    // The round is over: a frame still short of the spare starts the next.
    frame(&mut drain, 9, FLOOR);
    assert_eq!(drain.wants(), Ask::Refill);
}

#[test]
fn a_stall_during_a_refill_starts_no_drain_in_its_round() {
    let mut drain = spare();
    frame(&mut drain, 0, FLOOR);
    assert_eq!(drain.signal(), Some(Ask::Refill));
    // Asked, not yet taken: a stall's late frame neither drains this batch
    // nor lowers the ask.
    frame(&mut drain, 2, FLOOR + SPARE + 2);
    assert_eq!(drain.signal(), None);
    drain.taken(Ask::Refill);
    frame(&mut drain, 4, FLOOR + SPARE + 2);
    assert_eq!(drain.wants(), Ask::Nothing);
    drain.added(slot(8));
    // Once the round is over, the stall's depth is drained.
    frame(&mut drain, 9, FLOOR + SPARE + 3);
    assert_eq!(drain.signal(), Some(Ask::Drain));
}

#[test]
fn a_refill_during_a_drain_round_waits_for_its_end() {
    let mut drain = spare();
    frame(&mut drain, 0, FLOOR + SPARE + 1);
    assert_eq!(drain.signal(), Some(Ask::Drain));
    drain.taken(Ask::Drain);
    // The game uses the spare up while the drain's frame is still ahead.
    frame(&mut drain, 2, FLOOR);
    assert_eq!(drain.wants(), Ask::Nothing);
    drain.dropped(Some(slot(5)));
    frame(&mut drain, 6, FLOOR);
    assert_eq!(drain.signal(), Some(Ask::Refill));
}

#[test]
fn an_empty_slot_of_the_games_after_the_frame_read_asks_a_refill_not_a_drain() {
    let mut drain = spare();
    drain.gap(slot(3), 1);
    frame(&mut drain, 1, FLOOR + SPARE);
    assert_eq!(drain.wants(), Ask::Refill);
}

#[test]
fn an_empty_slot_of_the_games_during_a_refill_changes_nothing() {
    let mut drain = spare();
    frame(&mut drain, 0, FLOOR);
    assert_eq!(drain.signal(), Some(Ask::Refill));
    drain.gap(slot(3), 1);
    assert_eq!(drain.wants(), Ask::Refill);
    assert_eq!(drain.signal(), None);
}

#[test]
fn a_cancelled_refill_is_wanted_again() {
    let mut drain = spare();
    frame(&mut drain, 0, FLOOR);
    assert_eq!(drain.signal(), Some(Ask::Refill));
    drain.taken(Ask::Refill);
    drain.cancelled();
    assert_eq!(drain.refills(), 0);
    assert_eq!(drain.signal(), Some(Ask::Refill));
}

#[test]
fn a_drop_in_a_refills_round_and_an_extra_frame_in_a_drains_mark_nothing() {
    let mut drain = spare();
    frame(&mut drain, 0, FLOOR);
    drain.signal();
    drain.taken(Ask::Refill);
    drain.dropped(Some(slot(5)));
    frame(&mut drain, 6, FLOOR);
    assert_eq!(
        drain.wants(),
        Ask::Nothing,
        "still awaiting its extra frame"
    );

    let mut drain = spare();
    frame(&mut drain, 0, FLOOR + SPARE + 1);
    drain.signal();
    drain.taken(Ask::Drain);
    drain.added(slot(5));
    frame(&mut drain, 6, FLOOR + SPARE + 1);
    assert_eq!(drain.wants(), Ask::Nothing, "still awaiting its drop");
}

#[test]
fn the_setting_names_the_depth() {
    assert_eq!(Depth::from_setting(None), Some(Depth::Spare));
    assert_eq!(Depth::from_setting(Some("spare")), Some(Depth::Spare));
    assert_eq!(Depth::from_setting(Some("full")), Some(Depth::Full));
    assert_eq!(Depth::from_setting(Some("deep")), None);
}

#[test]
fn a_reset_keeps_the_depth() {
    let mut drain = full();
    drain.reset();
    frame(&mut drain, 0, FLOOR);
    assert_eq!(drain.wants(), Ask::Nothing);
}

#[test]
fn a_reset_keeps_the_refills_counted() {
    let mut drain = spare();
    frame(&mut drain, 0, FLOOR);
    assert_eq!(drain.signal(), Some(Ask::Refill));
    drain.taken(Ask::Refill);
    drain.reset();
    assert_eq!(drain.refills(), 1);
}

#[test]
fn an_empty_slot_before_the_frame_read_is_in_its_lateness_already() {
    for before in [4, 5] {
        let mut drain = full();
        drain.gap(slot(before), 1);
        frame(&mut drain, 5, FLOOR + 1);
        assert_eq!(
            drain.wants(),
            Ask::Drain,
            "empty slot before frame {before}"
        );
    }
}

#[test]
fn every_empty_slot_after_the_frame_read_counts() {
    let mut drain = full();
    drain.gap(slot(6), 1);
    drain.gap(slot(7), 1);
    frame(&mut drain, 5, FLOOR + 2);
    assert_eq!(drain.wants(), Ask::Nothing);
}

#[test]
fn no_more_holes_are_read_than_a_round_drains() {
    let mut drain = full();
    let holes = MOST_FLOOR + 1;
    for i in 1..=holes {
        drain.hole(slot(10 * i), slot(10 * i + 2));
    }
    // Two repeats raise the floor; a catch-up, then two more repeats, the
    // second in the hole past the most.
    for i in 1..=holes {
        let repeats = i != 3;
        frame(&mut drain, 10 * i, FLOOR + 1);
        frame(&mut drain, 10 * i + 2, FLOOR + u32::from(repeats));
    }
    assert_eq!((drain.floor(), drain.rises()), (FLOOR + 1, 1));
}

#[test]
fn a_second_drop_for_one_drain_moves_nothing() {
    let mut drain = full();
    frame(&mut drain, 0, FLOOR + 1);
    assert_eq!(drain.signal(), Some(Ask::Drain));
    drain.taken(Ask::Drain);
    drain.dropped(Some(slot(2)));
    drain.dropped(Some(slot(9)));
    // Past the first drop's frame: the round is over.
    frame(&mut drain, 4, FLOOR + 1);
    assert_eq!(drain.wants(), Ask::Drain);
}

#[test]
fn a_second_extra_frame_for_one_refill_moves_nothing() {
    let mut drain = spare();
    frame(&mut drain, 0, FLOOR);
    assert_eq!(drain.signal(), Some(Ask::Refill));
    drain.taken(Ask::Drain);
    drain.added(slot(2));
    drain.added(slot(9));
    frame(&mut drain, 4, FLOOR);
    assert_eq!(drain.wants(), Ask::Refill);
}

#[test]
fn a_drain_cancelled_then_taken_again_ends_after_its_drop() {
    let mut drain = full();
    frame(&mut drain, 0, FLOOR + 1);
    assert_eq!(drain.signal(), Some(Ask::Drain));
    drain.taken(Ask::Drain);
    drain.cancelled();
    assert_eq!(drain.signal(), Some(Ask::Drain));
    drain.taken(Ask::Drain);
    drain.dropped(Some(slot(2)));
    frame(&mut drain, 4, FLOOR + 1);
    assert_eq!(drain.wants(), Ask::Drain);
}

#[test]
fn a_batch_retimed_another_way_than_the_round_asks_is_not_the_rounds() {
    // A refill's round, and a batch drained for an ask made before it.
    let mut drain = spare();
    frame(&mut drain, 0, FLOOR);
    assert_eq!(drain.signal(), Some(Ask::Refill));
    drain.taken(Ask::Drain);
    assert_eq!(drain.drains() + drain.refills(), 0);
    assert_eq!(drain.signal(), None, "still asked");
    // Its own batch is the round's: taken, placed, and the round ends at
    // the next frame after it.
    drain.taken(Ask::Refill);
    assert_eq!(drain.refills(), 1);
    drain.added(slot(4));
    frame(&mut drain, 5, FLOOR);
    assert_eq!(drain.signal(), Some(Ask::Refill), "the next round begins");
}

#[test]
fn a_batch_retimed_with_no_round_begun_is_not_counted() {
    let mut drain = full();
    drain.taken(Ask::Drain);
    assert_eq!(drain.drains(), 0);
    // Counted, its drop would never be heard of and no round would end.
    frame(&mut drain, 0, FLOOR + 1);
    assert_eq!(drain.signal(), Some(Ask::Drain));
    drain.taken(Ask::Drain);
    drain.dropped(Some(slot(1)));
    frame(&mut drain, 3, FLOOR + 1);
    assert_eq!(drain.signal(), Some(Ask::Drain), "the next round begins");
}

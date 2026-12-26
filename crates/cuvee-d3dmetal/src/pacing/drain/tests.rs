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

/// The frame of slot `k` shown `late` refreshes after it, and as many as
/// a round starts from before it shown as late: what the frame reads is
/// what the queue is.
fn frame(drain: &mut Drain, k: u32, late: u32) {
    for _ in 0..STEADY {
        one(drain, k, late);
    }
}

/// The frame of slot `k` alone, shown `late` refreshes after it.
fn one(drain: &mut Drain, k: u32, late: u32) {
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
fn a_reset_ends_the_round_and_starts_over_from_core_animations_own() {
    let mut drain = full();
    round(&mut drain, 0, FLOOR + 1, false);
    round(&mut drain, 100, FLOOR + 1, false);
    frame(&mut drain, 200, FLOOR + 2);
    drain.taken(Ask::Drain);
    drain.reset();
    assert_eq!(
        (drain.floor(), drain.drains(), drain.rises()),
        (FLOOR, 3, 1)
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
    drain.batch(true);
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
fn an_empty_slot_of_the_games_asks_a_refill_only_of_frames_shown_after_it() {
    let mut drain = spare();
    frame(&mut drain, 1, FLOOR + SPARE);
    drain.gap(slot(1), slot(3), 1);
    // A frame placed before it, then those after it, the spare used up.
    one(&mut drain, 2, FLOOR + SPARE);
    assert_eq!(drain.wants(), Ask::Nothing);
    for k in 0..NOT_BARE {
        one(&mut drain, 3 + k, FLOOR);
        assert_eq!(drain.wants(), Ask::Nothing, "frame {k}");
    }
    one(&mut drain, 3 + NOT_BARE, FLOOR);
    assert_eq!(drain.wants(), Ask::Refill);
}

#[test]
fn what_the_games_late_frames_use_up_is_left_queued() {
    let mut drain = spare();
    drain.keep(SPARE + 2);
    for deeper in 0..=2 {
        frame(&mut drain, deeper, FLOOR + SPARE + deeper);
        assert_eq!(drain.wants(), Ask::Nothing, "{deeper} past the spare");
    }
    frame(&mut drain, 3, FLOOR + SPARE + 3);
    assert_eq!(drain.round_state(), (Ask::Drain, 1, 0), "down to there");
}

#[test]
fn late_frames_that_use_up_less_than_the_spare_leave_the_spare() {
    let mut drain = spare();
    drain.keep(SPARE - 1);
    frame(&mut drain, 0, FLOOR + SPARE);
    assert_eq!(drain.wants(), Ask::Nothing);
    frame(&mut drain, 1, FLOOR + SPARE + 1);
    assert_eq!(drain.round_state(), (Ask::Drain, 1, 0));
}

#[test]
fn a_refill_brings_back_the_spare_alone() {
    let mut drain = spare();
    drain.keep(SPARE + 2);
    frame(&mut drain, 0, FLOOR);
    assert_eq!(drain.round_state(), (Ask::Refill, SPARE, 0));
}

#[test]
fn drained_to_core_animation_alone_nothing_is_kept_for_late_frames() {
    let mut drain = full();
    drain.keep(2);
    frame(&mut drain, 0, FLOOR + 1);
    assert_eq!(drain.round_state(), (Ask::Drain, 1, 0));
}

#[test]
fn a_reset_forgets_the_late_frames() {
    let mut drain = spare();
    drain.keep(SPARE + 1);
    drain.reset();
    frame(&mut drain, 0, FLOOR + SPARE + 1);
    assert_eq!(drain.wants(), Ask::Drain);
}

#[test]
fn a_game_too_slow_to_keep_the_spare_is_drained_but_not_refilled() {
    let mut drain = spare();
    drain.batch(false);
    frame(&mut drain, 0, FLOOR);
    assert_eq!(drain.wants(), Ask::Nothing);
    drain.batch(true);
    one(&mut drain, 1, FLOOR);
    assert_eq!(drain.wants(), Ask::Refill, "it got faster");
    let mut drain = spare();
    drain.batch(false);
    frame(&mut drain, 0, FLOOR + SPARE + 1);
    assert_eq!(drain.wants(), Ask::Drain);
}

#[test]
fn an_empty_slot_of_the_games_during_a_refill_changes_nothing() {
    let mut drain = spare();
    frame(&mut drain, 0, FLOOR);
    assert_eq!(drain.signal(), Some(Ask::Refill));
    drain.gap(slot(1), slot(3), 1);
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
        drain.gap(slot(before - 2), slot(before), 1);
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
    drain.gap(slot(4), slot(6), 1);
    drain.gap(slot(6), slot(8), 1);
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
fn a_round_waits_no_longer_for_a_frame_than_its_batch_can_be_shown() {
    for (mut drain, late, ask) in [
        (full(), FLOOR + 1, Ask::Drain),
        (spare(), FLOOR, Ask::Refill),
    ] {
        frame(&mut drain, 0, late);
        assert_eq!(drain.signal(), Some(ask));
        drain.taken(ask);
        for after in 1..=4 {
            frame(&mut drain, after, late);
            assert_eq!(
                drain.wants(),
                Ask::Nothing,
                "{ask:?}, {after} batches after"
            );
            drain.batch(true);
        }
        frame(&mut drain, 5, late);
        assert_eq!(drain.signal(), Some(ask));
    }
}

#[test]
fn a_rounds_later_drop_ends_it_when_an_earlier_one_never_came() {
    let mut drain = full();
    frame(&mut drain, 0, FLOOR + 2);
    for _ in 0..2 {
        assert_eq!(drain.signal(), Some(Ask::Drain));
        drain.taken(Ask::Drain);
        // Counted from the batch taken last: three after each are too few.
        for _ in 0..3 {
            drain.batch(true);
        }
    }
    drain.dropped(Some(slot(5)));
    assert_eq!(drain.round_state().2, 1, "one drop still awaited");
    drain.batch(true);
    assert_eq!(drain.round_state().2, 0);
    frame(&mut drain, 5, FLOOR + 1);
    assert_eq!(drain.wants(), Ask::Nothing, "placed before the drop");
    frame(&mut drain, 6, FLOOR + 1);
    assert_eq!(drain.wants(), Ask::Drain);
}

#[test]
fn a_drain_still_owed_keeps_a_round_whose_drop_never_came() {
    let mut drain = full();
    drain.set_spacing(Spacing::Spaced);
    frame(&mut drain, 0, FLOOR + 2);
    assert_eq!(drain.signal(), Some(Ask::Drain));
    drain.taken(Ask::Drain);
    for _ in 0..4 {
        drain.batch(true);
    }
    assert_eq!(drain.round_state(), (Ask::Drain, 1, 0));
    // Read during the round, a shallower frame changes nothing of it.
    frame(&mut drain, 1, FLOOR);
    assert_eq!(drain.signal(), Some(Ask::Drain));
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

/// Refreshes in [`FALL_SPAN`] at the tests' refresh.
fn span() -> u32 {
    (FALL_SPAN / REFRESH).round() as u32
}

/// Slots between [`raised`]'s rounds: under [`PROBE_WAIT`], so no probe
/// comes between its rises.
const RAISED_EVERY: u32 = 40;
/// The first slot after [`raised`]'s last round.
const AFTER_RAISED: u32 = 4 * RAISED_EVERY - 20;

/// A drain whose floor two pairs of repeating drains raised two refreshes.
fn raised() -> Drain {
    let mut drain = full();
    for k in 0..4 {
        let late = drain.floor() + 1;
        round(&mut drain, k * RAISED_EVERY, late, false);
    }
    assert_eq!(drain.floor(), FLOOR + 2);
    drain
}

#[test]
fn a_span_of_frames_below_the_floor_lowers_it_one_refresh() {
    let (mut drain, from) = slowed();
    // A refresh over the span, against float sums of the slots.
    for k in 0..=span() + 1 {
        frame(&mut drain, from + k, FLOOR);
    }
    assert_eq!((drain.floor(), drain.falls()), (FLOOR + 1, 1));
}

#[test]
fn each_refresh_down_takes_a_span_of_its_own() {
    let (mut drain, from) = slowed();
    for k in 0..=span() + 1 {
        frame(&mut drain, from + k, FLOOR);
    }
    assert_eq!(drain.floor(), FLOOR + 1);
    // The fall started the wait over: the next refresh down comes a second
    // later, by probe or by fall, whichever is first.
    for k in span() + 2..=2 * span() + 3 {
        frame(&mut drain, from + k, FLOOR);
    }
    assert_eq!(drain.floor(), FLOOR);
    for k in 2 * span() + 4..=4 * span() {
        frame(&mut drain, from + k, FLOOR);
    }
    assert_eq!(drain.floor(), FLOOR, "never below Core Animation's own");
}

#[test]
fn a_frame_at_the_floor_starts_the_span_again() {
    let (mut drain, from) = slowed();
    let half = span() / 2;
    for k in 0..=half {
        frame(&mut drain, from + k, FLOOR);
    }
    frame(&mut drain, from + half + 1, FLOOR + 2);
    for k in half + 2..=span() + 2 {
        frame(&mut drain, from + k, FLOOR);
    }
    assert_eq!(drain.floor(), FLOOR + 2, "no span of a second below it");
}

/// When [`raised`]'s last rise was: the frame after its last round's hole,
/// of slot 132, shown 3 refreshes late.
const RAISED_AT: f64 = 1.0 + 135.0 * REFRESH;

/// The slot whose frame, shown at the floor, is shown `after` seconds past
/// [`RAISED_AT`].
fn after_rise(drain: &Drain, after: f64) -> u32 {
    ((RAISED_AT + after - 1.0) / REFRESH).round() as u32 - drain.floor()
}

/// Frames shown at the floor, from slot `from` to `to`.
fn at_floor(drain: &mut Drain, from: u32, to: u32) {
    for k in from..to {
        let late = drain.floor();
        frame(drain, k, late);
    }
}

#[test]
fn frames_at_a_risen_floor_keep_it_for_the_probe_wait() {
    let mut drain = raised();
    let end = after_rise(&drain, PROBE_WAIT);
    at_floor(&mut drain, AFTER_RAISED, end - 1);
    assert_eq!((drain.floor(), drain.probes()), (FLOOR + 2, 0));
    at_floor(&mut drain, end - 1, end + 2);
    assert_eq!(
        (drain.floor(), drain.probes(), drain.probed(), drain.falls()),
        (FLOOR + 1, 1, true, 0)
    );
}

#[test]
fn a_probed_floor_that_holds_is_probed_again_a_span_later() {
    let mut drain = raised();
    let probe = after_rise(&drain, PROBE_WAIT) + 2;
    at_floor(&mut drain, AFTER_RAISED, probe);
    assert_eq!(drain.probes(), 1);
    at_floor(&mut drain, probe, probe + span() - 2);
    assert_eq!(drain.floor(), FLOOR + 1);
    at_floor(&mut drain, probe + span() - 2, probe + span() + 2);
    assert_eq!((drain.floor(), drain.probes()), (FLOOR, 2));
    at_floor(&mut drain, probe + span() + 2, probe + 5 * span());
    assert_eq!(drain.floor(), FLOOR, "never below Core Animation's own");
}

/// Slots between frames at the floor in
/// [`a_floor_whose_falls_stalls_break_is_still_probed`]: a stall's every
/// half-second, each breaking the span a fall needs.
const STALL_EVERY: u32 = 50;

#[test]
fn a_floor_whose_falls_stalls_break_is_still_probed() {
    let mut drain = raised();
    let end = after_rise(&drain, 2.0 * PROBE_WAIT) + 4;
    for k in AFTER_RAISED..end {
        let late = if k % STALL_EVERY == 0 {
            drain.floor()
        } else {
            FLOOR
        };
        frame(&mut drain, k, late);
    }
    assert_eq!(
        (drain.floor(), drain.falls(), drain.probes()),
        (FLOOR, 0, 2)
    );
}

#[test]
fn a_rise_with_no_probe_keeps_the_wait() {
    let drain = raised();
    assert_eq!((drain.rises(), drain.probe_wait()), (2, PROBE_WAIT));
}

/// Probes `drain`'s floor from slot `k` on, frames at the floor, and
/// proves the probe wrong: two drains whose holes repeat. The slot after.
fn probe_fails(drain: &mut Drain, k: u32) -> u32 {
    let mut k = k;
    let probes = drain.probes();
    let end = k + (PROBE_MOST_WAIT / REFRESH) as u32 + PROBE_STEP;
    while drain.probes() == probes {
        assert!(k < end, "no probe within the longest wait");
        at_floor(drain, k, k + PROBE_STEP);
        k += PROBE_STEP;
    }
    let rises = drain.rises();
    for _ in 0..MISSES {
        let late = drain.floor() + 1;
        round(drain, k, late, false);
        k += FAILS_EVERY;
    }
    assert_eq!(drain.rises(), rises + 1, "the probe proved wrong");
    k
}

/// Slots [`probe_fails`] shows at the floor between its looks for the
/// probe.
const PROBE_STEP: u32 = 10;

/// Slots between [`probe_fails`]'s rounds: under [`FALL_SPAN`], so no
/// probe comes between its misses.
const FAILS_EVERY: u32 = 40;

/// A [`raised`] drain whose two failed probes left the next waiting four
/// times as long, so a fall's span ends before it; and the slot after.
fn slowed() -> (Drain, u32) {
    let mut drain = raised();
    let k = probe_fails(&mut drain, AFTER_RAISED);
    let k = probe_fails(&mut drain, k);
    assert_eq!(
        (drain.floor(), drain.probe_wait()),
        (FLOOR + 2, 4.0 * PROBE_WAIT)
    );
    (drain, k)
}

#[test]
fn a_rise_after_a_probe_doubles_the_wait() {
    let mut drain = raised();
    let k = probe_fails(&mut drain, AFTER_RAISED);
    assert_eq!(
        (drain.floor(), drain.probed(), drain.probe_wait()),
        (FLOOR + 2, false, 2.0 * PROBE_WAIT)
    );
    // The rise was the last frame of the last round, shown 3 refreshes
    // late.
    let rose = k - FAILS_EVERY + 15;
    let wait = (2.0 * PROBE_WAIT / REFRESH).round() as u32;
    at_floor(&mut drain, k, rose + wait - 4);
    assert_eq!(drain.probes(), 1, "no probe before twice the wait");
    at_floor(&mut drain, rose + wait - 4, rose + wait + 2);
    assert_eq!(drain.probes(), 2);
}

#[test]
fn the_wait_doubles_no_further_than_the_most() {
    let mut drain = raised();
    let mut k = AFTER_RAISED;
    let mut waits = Vec::new();
    for _ in 0..8 {
        k = probe_fails(&mut drain, k);
        waits.push(drain.probe_wait());
    }
    assert_eq!(
        waits,
        [2.0, 4.0, 8.0, 16.0, 32.0, 32.0, 32.0, 32.0].map(|w| w * PROBE_WAIT)
    );
    assert_eq!(PROBE_MOST_WAIT, 32.0 * PROBE_WAIT);
}

#[test]
fn a_fall_starts_the_wait_over() {
    let mut drain = raised();
    let k = probe_fails(&mut drain, AFTER_RAISED);
    let k = probe_fails(&mut drain, k);
    assert_eq!(drain.probe_wait(), 4.0 * PROBE_WAIT);
    for j in 0..=span() + 1 {
        frame(&mut drain, k + j, FLOOR);
    }
    assert_eq!(
        (drain.falls(), drain.probed(), drain.probe_wait()),
        (1, false, PROBE_WAIT)
    );
}

#[test]
fn a_reset_starts_the_wait_over() {
    let mut drain = raised();
    let k = probe_fails(&mut drain, AFTER_RAISED);
    probe_fails(&mut drain, k);
    assert_eq!(drain.probe_wait(), 4.0 * PROBE_WAIT);
    drain.reset();
    assert_eq!(
        (drain.floor(), drain.probed(), drain.probe_wait()),
        (FLOOR, false, PROBE_WAIT)
    );
}

#[test]
fn a_fallen_floor_rises_only_on_misses_again() {
    let (mut drain, from) = slowed();
    for k in 0..=span() + 1 {
        frame(&mut drain, from + k, FLOOR + 1);
    }
    assert_eq!(drain.floor(), FLOOR + 1);
    let rises = drain.rises();
    // Drains from the fallen floor that work leave it there, all within a
    // probe's wait of the fall.
    let from = from + span() + 10;
    for k in 0..3 {
        assert_eq!(round(&mut drain, from + k * 30, FLOOR + 2, true), 1);
    }
    assert_eq!(
        (drain.floor(), drain.rises(), drain.falls()),
        (FLOOR + 1, rises, 1)
    );
}

#[test]
fn a_reset_lowers_a_told_ask() {
    let mut drain = raised();
    frame(&mut drain, 1000, FLOOR + 4);
    assert_eq!(drain.signal(), Some(Ask::Drain));
    drain.reset();
    assert_eq!(drain.signal(), Some(Ask::Nothing));
    assert_eq!(drain.round_state(), (Ask::Nothing, 0, 0));
}

/// Seconds a composited start may hold the floor up once frames come at
/// Core Animation's own: a fall's span for each refresh frames show below
/// it, a probe's wait for the last, and a refresh's slack each.
const HEAL_MOST: f64 = 3.1;

/// A traced run's start-up, with no window signal: the window composited
/// while not active, every frame about three refreshes late whatever was
/// dropped, so drains in pairs bring no frame nearer; then active, Core
/// Animation's own and the spare queued, a stall every 1.5 s. Prints how
/// long the floor takes to come back.
#[test]
fn a_composited_start_heals_without_a_window_signal() {
    let mut drain = spare();
    for k in 0..6 {
        let late = drain.floor() + SPARE + 2;
        round(&mut drain, k * 100, late, false);
    }
    let poisoned = drain.floor();
    let mut healed = None;
    let mut drained = 0;
    for k in 0..10 {
        let at = 600 + k * 150;
        for j in 0..140 {
            frame(&mut drain, at + j, FLOOR + SPARE);
            if healed.is_none() && drain.floor() == FLOOR {
                healed = Some(f64::from(k * 150 + j) * REFRESH);
            }
        }
        drained += round(&mut drain, at + 140, FLOOR + SPARE + 1, true);
    }
    eprintln!(
        "floor {poisoned} after the start, back to {FLOOR} after {healed:?} s; {drained} of 10 stalls drained"
    );
    assert!(poisoned > FLOOR + 1, "the start raised the floor");
    assert!(
        healed.is_some_and(|s| s <= HEAL_MOST),
        "back within {HEAL_MOST} s: {healed:?}"
    );
    assert_eq!(drain.floor(), FLOOR);
}

/// One frame fewer than a round of drains starts from.
const NOT_YET: u32 = STEADY as u32 - 1;
/// One frame fewer than a refill does.
const NOT_BARE: u32 = BARE as u32 - 1;

#[test]
fn a_round_starts_only_once_enough_frames_in_a_row_read_too_deep() {
    let mut drain = full();
    for k in 0..NOT_YET {
        one(&mut drain, k, FLOOR + 1);
        assert_eq!(drain.wants(), Ask::Nothing, "frame {k}");
    }
    one(&mut drain, NOT_YET, FLOOR + 1);
    assert_eq!(drain.wants(), Ask::Drain);
}

#[test]
fn one_frame_on_its_slot_among_them_holds_a_drain_off_until_it_is_old() {
    let mut drain = full();
    one(&mut drain, 0, FLOOR);
    // Pushed frames after it: none of them is the queue's depth yet.
    for k in 1..=NOT_YET {
        one(&mut drain, k, FLOOR + 1);
        assert_eq!(drain.wants(), Ask::Nothing, "frame {k}");
    }
    one(&mut drain, STEADY as u32, FLOOR + 1);
    assert_eq!(drain.wants(), Ask::Drain);
}

#[test]
fn a_drain_owes_what_the_least_late_frame_is_over() {
    let mut drain = full();
    for k in 0..STEADY as u32 {
        one(&mut drain, k, FLOOR + 1 + 2 * (k % 2));
    }
    assert_eq!(drain.round_state(), (Ask::Drain, 1, 0));
}

#[test]
fn a_refill_waits_until_every_one_of_the_last_frames_was_shown_without_the_spare() {
    let one_too_few = [vec![FLOOR; NOT_BARE as usize], vec![FLOOR + SPARE]].concat();
    // How late the frames before them were: none, one with the spare, and
    // one too few without it, then one with it.
    for before in [vec![], vec![FLOOR + SPARE], one_too_few] {
        let mut drain = spare();
        let last = std::iter::repeat_n(FLOOR, BARE);
        for (k, late) in (0..).zip(before.iter().copied().chain(last)) {
            assert_eq!(drain.wants(), Ask::Nothing, "frame {k} after {before:?}");
            one(&mut drain, k, late);
        }
        assert_eq!(drain.wants(), Ask::Refill, "after {before:?}");
    }
}

#[test]
fn frames_either_side_of_the_spare_start_nothing() {
    let mut drain = spare();
    for k in 0..10 * STEADY as u32 {
        // On its slot with the spare used up, then pushed two refreshes.
        one(&mut drain, k, FLOOR + 2 * (k % 2));
        assert_eq!(drain.wants(), Ask::Nothing, "frame {k}");
    }
    assert_eq!((drain.drains(), drain.refills()), (0, 0));
}

#[test]
fn pushes_that_come_and_go_within_a_steady_reading_start_nothing() {
    // The spare queued, and the schedule a refresh behind for 12 frames
    // of every 16, as a 4x game's frames are in a traced run.
    let mut drain = spare();
    for k in 0..1000 {
        one(&mut drain, k, FLOOR + SPARE + u32::from(k % 16 < 12));
        assert_eq!(drain.wants(), Ask::Nothing, "frame {k}");
    }
}

#[test]
fn each_round_reads_its_frames_anew() {
    let mut drain = full();
    assert_eq!(round(&mut drain, 0, FLOOR + 1, true), 1);
    // Later frames a refresh deep again, one fewer than a round needs.
    for k in 100..100 + NOT_YET {
        one(&mut drain, k, FLOOR + 1);
        assert_eq!(drain.wants(), Ask::Nothing, "frame {k}");
    }
    one(&mut drain, 100 + NOT_YET, FLOOR + 1);
    assert_eq!(drain.wants(), Ask::Drain);
}

#[test]
fn an_empty_slot_of_the_schedules_drains_what_the_frames_before_it_read() {
    let mut drain = full();
    for k in 0..NOT_YET {
        one(&mut drain, k, FLOOR + 1);
    }
    drain.gap(slot(NOT_YET - 2), slot(NOT_YET), 1);
    // A frame placed after the empty slot, a refresh deep again: the
    // frames before it are a refresh less deep than they read.
    one(&mut drain, NOT_YET, FLOOR + 1);
    assert_eq!(drain.wants(), Ask::Nothing);
}

#[test]
fn a_hole_set_down_after_the_frame_before_it_was_shown_is_judged_by_that_frame() {
    let mut drain = full();
    for b in [0, 10] {
        // The frame before the hole, and one after it shown later still.
        one(&mut drain, b, FLOOR + 1);
        one(&mut drain, b + 1, FLOOR + 2);
        drain.hole(slot(b), slot(b + 3));
        // As late as the frame before the hole: the hole repeated it.
        one(&mut drain, b + 3, FLOOR + 1);
    }
    assert_eq!((drain.floor(), drain.rises()), (FLOOR + 1, 1));
}

#[test]
fn frames_shown_on_their_slot_never_lower_the_floor_below_core_animations_own() {
    let mut drain = full();
    for k in 0..=2 * span() + 2 {
        frame(&mut drain, k, FLOOR - 1);
    }
    assert_eq!((drain.floor(), drain.falls()), (FLOOR, 0));
}

#[test]
fn a_reset_keeps_the_falls_and_probes_counted() {
    let mut drain = raised();
    let probe = after_rise(&drain, PROBE_WAIT) + 2;
    at_floor(&mut drain, AFTER_RAISED, probe);
    assert_eq!((drain.probes(), drain.falls()), (1, 0));
    // Frames below the probed floor for a span: it falls.
    for k in probe..=probe + span() + 2 {
        frame(&mut drain, k, FLOOR);
    }
    assert_eq!((drain.probes(), drain.falls()), (1, 1));
    drain.reset();
    assert_eq!((drain.probes(), drain.falls()), (1, 1));
}

#[test]
fn a_round_goes_to_the_games_clock_whole() {
    let mut drain = spare();
    assert_eq!(drain.by_clock(), 0, "nothing read yet");
    frame(&mut drain, 0, FLOOR + SPARE + 2);
    assert_eq!(drain.by_clock(), 2, "two refreshes later");
    assert_eq!(drain.round_state(), (Ask::Nothing, 0, 0));
    assert_eq!((drain.by_clock(), drain.signal()), (0, None), "once");
    frame(&mut drain, 10, FLOOR);
    assert_eq!(drain.by_clock(), -1, "one refresh earlier");
    assert_eq!(drain.round_state(), (Ask::Nothing, 0, 0));
    assert_eq!((drain.later(), drain.earlier()), (2, 1));
    assert_eq!((drain.drains(), drain.refills()), (0, 0));
    drain.reset();
    assert_eq!((drain.later(), drain.earlier()), (2, 1), "in all");
}

#[test]
fn the_game_clocks_next_round_starts_from_frames_read_anew() {
    let mut drain = full();
    frame(&mut drain, 0, FLOOR + 1);
    assert_eq!(drain.by_clock(), 1);
    for k in 0..NOT_YET {
        one(&mut drain, 10 + k, FLOOR + 1);
        assert_eq!(drain.by_clock(), 0, "frame {k}");
    }
    one(&mut drain, 10 + NOT_YET, FLOOR + 1);
    assert_eq!(drain.by_clock(), 1);
}

#[test]
fn frames_read_before_the_clocks_last_step_start_nothing() {
    let mut drain = full();
    for k in 0..NOT_YET {
        one(&mut drain, k, FLOOR + 1);
    }
    drain.read_anew();
    for k in 0..NOT_YET {
        one(&mut drain, 50 + k, FLOOR + 1);
        assert_eq!(drain.wants(), Ask::Nothing, "frame {k}");
    }
    one(&mut drain, 50 + NOT_YET, FLOOR + 1);
    assert_eq!(drain.wants(), Ask::Drain);
}

#[test]
fn a_batch_the_generator_has_taken_keeps_the_round_from_the_clock() {
    let mut drain = full();
    frame(&mut drain, 0, FLOOR + 2);
    assert_eq!(drain.signal(), Some(Ask::Drain));
    drain.taken(Ask::Drain);
    assert_eq!(drain.by_clock(), 0, "its drop is still to come");
    drain.dropped(Some(slot(3)));
    assert_eq!(drain.by_clock(), 1, "the rest of the round");
}

#[test]
fn an_ask_told_before_the_clock_took_its_round_is_lowered() {
    let mut drain = full();
    frame(&mut drain, 0, FLOOR + 1);
    assert_eq!(drain.signal(), Some(Ask::Drain));
    assert_eq!(drain.by_clock(), 1);
    assert_eq!(drain.signal(), Some(Ask::Nothing));
    assert_eq!(drain.signal(), None);
}

/// A round from frame `k`, shown `late` refreshes behind, done by the
/// game's clock: each empty slot it owes left between frames `b` and
/// `b + 2`, and those shown, the one after it a refresh less late when it
/// `works`, else as late.
fn clock_round(drain: &mut Drain, k: u32, late: u32, works: bool) {
    frame(drain, k, late);
    let refreshes = drain.by_clock().unsigned_abs();
    assert!(refreshes > 0);
    empty_slots(drain, k, late, works, refreshes);
}

/// `slots` slots left empty after frame `k`, as in [`clock_round`].
fn empty_slots(drain: &mut Drain, k: u32, mut late: u32, works: bool, slots: u32) {
    for i in 1..=slots {
        let b = k + 10 * i;
        drain.gap(slot(b), slot(b + 2), 1);
        one(drain, b, late);
        late -= u32::from(works);
        one(drain, b + 2, late);
    }
}

#[test]
fn slots_the_clock_leaves_empty_raise_the_floor_when_they_repeat() {
    let mut drain = full();
    clock_round(&mut drain, 0, FLOOR + 1, false);
    assert_eq!(drain.floor(), FLOOR, "one alone could be a stall");
    clock_round(&mut drain, 100, FLOOR + 1, false);
    assert_eq!((drain.floor(), drain.rises()), (FLOOR + 1, 1));
}

#[test]
fn slots_the_clock_leaves_empty_keep_the_floor_when_they_catch_up() {
    let mut drain = full();
    for i in 0..5 {
        clock_round(&mut drain, 100 * i, FLOOR + 2, true);
    }
    assert_eq!((drain.floor(), drain.rises()), (FLOOR, 0));
}

#[test]
fn slots_the_game_leaves_empty_itself_are_not_judged() {
    // After a round of the clock's has had its own.
    let mut drain = full();
    clock_round(&mut drain, 0, FLOOR + 1, false);
    empty_slots(&mut drain, 20, FLOOR + 1, false, 3);
    assert_eq!(drain.rises(), 0);
    // Two at once for a round of two.
    let mut drain = full();
    frame(&mut drain, 0, FLOOR + 2);
    assert_eq!(drain.by_clock(), 2);
    drain.gap(slot(10), slot(13), 2);
    one(&mut drain, 10, FLOOR + 2);
    one(&mut drain, 13, FLOOR + 2);
    empty_slots(&mut drain, 20, FLOOR + 2, false, 3);
    assert_eq!(drain.rises(), 0);
    // After a refill, which leaves none, whatever was still to come.
    let mut drain = spare();
    frame(&mut drain, 0, FLOOR + SPARE + 2);
    assert_eq!(drain.by_clock(), 2);
    frame(&mut drain, 5, FLOOR);
    assert_eq!(drain.by_clock(), -1);
    empty_slots(&mut drain, 20, FLOOR, false, 3);
    assert_eq!(drain.rises(), 0);
    // After as many frames as a round starts from, when a frame placed
    // behind its content took the clock's up.
    let mut drain = full();
    frame(&mut drain, 0, FLOOR + 2);
    assert_eq!(drain.by_clock(), 2);
    frame(&mut drain, 5, FLOOR);
    empty_slots(&mut drain, 20, FLOOR, false, 3);
    assert_eq!(drain.rises(), 0);
}

use super::*;

#[test]
fn a_far_time_sleeps_on_the_condition_variable_until_a_little_before() {
    let Wake::Sleep(w) = wake(1.0, 1.01, WAKE_EARLY, None) else {
        panic!("on the condition variable");
    };
    assert!((w - (0.01 - WAKE_EARLY)).abs() < 1e-12, "{w}");
}

#[test]
fn a_near_time_is_waited_for_precisely() {
    let Wake::Exact(w) = wake(1.0, 1.0005, WAKE_EARLY, None) else {
        panic!("precise");
    };
    assert!((w - 0.0005).abs() < 1e-12);
    // Exactly `early` ahead is near.
    assert_eq!(
        wake(0.0, WAKE_EARLY, WAKE_EARLY, None),
        Wake::Exact(WAKE_EARLY)
    );
}

#[test]
fn a_step_caps_each_precise_wait() {
    assert_eq!(
        wake(1.0, 1.002, RING_WAKE_EARLY, Some(SHORT_SLEEP)),
        Wake::Exact(SHORT_SLEEP)
    );
    let Wake::Exact(w) = wake(1.0, 1.0001, RING_WAKE_EARLY, Some(SHORT_SLEEP)) else {
        panic!("precise");
    };
    assert!(
        (w - 0.0001).abs() < 1e-12,
        "the last stretch is only what is left"
    );
}

#[test]
fn a_time_reached_or_past_is_due() {
    assert_eq!(wake(1.0, 1.0, WAKE_EARLY, None), Wake::Now);
    assert_eq!(wake(1.0, 0.9, WAKE_EARLY, None), Wake::Now);
}

#[test]
fn the_policys_period_is_one_screen_refresh() {
    let p = policy(Some(1.0 / 144.0));
    assert_eq!(p.period, 1.0 / 144.0);
    assert_eq!((p.computation, p.constraint), (COMPUTATION, CONSTRAINT));
    assert_eq!(policy(None).period, crate::pacing::UNKNOWN_REFRESH);
    assert!(p.computation < p.constraint && p.constraint < p.period);
}

#[test]
fn nothing_scheduled_is_idle() {
    let mut j: Jobs<u32> = Jobs::default();
    assert!(j.is_empty());
    assert_eq!(j.next(1.0), Next::Idle);
}

#[test]
fn copy_outs_run_in_time_order_each_when_due() {
    let mut j = Jobs::default();
    j.push("b", 1.02, 1.03, 0, 1.0);
    j.push("a", 1.01, 1.02, 0, 1.0);
    assert_eq!(j.len(), 2);
    assert!(!j.is_empty());
    let Next::Wait(Wake::Sleep(w)) = j.next(1.0) else {
        panic!("not yet due");
    };
    assert!((w - (0.01 - WAKE_EARLY)).abs() < 1e-12, "{w}");
    let Next::Run(a) = j.next(1.01) else {
        panic!("due");
    };
    assert_eq!(
        (a.item, a.copy_at, a.slot, a.queued_at, a.batch),
        ("a", 1.01, 1.02, 1.0, 0)
    );
    j.done(1.0102);
    assert!(matches!(j.next(1.0195), Next::Wait(Wake::Exact(_))));
    let Next::Run(b) = j.next(1.0201) else {
        panic!("due");
    };
    assert_eq!(b.item, "b");
    assert!(j.is_empty());
}

#[test]
fn copy_outs_due_together_run_in_the_order_scheduled() {
    let mut j = Jobs::default();
    for item in 0..4 {
        j.push(item, 1.0, 1.01, 0, 0.9);
    }
    let order: Vec<i32> = (0..4)
        .filter_map(|_| match j.next(1.0) {
            Next::Run(job) => Some(job.item),
            _ => None,
        })
        .collect();
    assert_eq!(order, [0, 1, 2, 3]);
}

#[test]
fn lateness_counts_from_the_time_or_from_when_it_was_scheduled_if_later() {
    let mut j = Jobs::default();
    j.push(0, 1.0, 1.01, 0, 0.9);
    j.next(1.0003);
    assert!((j.worst_late() - 0.0003).abs() < 1e-12);
    j.done(1.0004);
    // Scheduled already past its time: late only from when it came.
    j.push(1, 1.001, 1.01, 0, 1.002);
    j.next(1.0021);
    assert!(
        (j.worst_late() - 0.0003).abs() < 1e-12,
        "{}",
        j.worst_late()
    );
    j.done(1.0022);
    j.push(2, 1.003, 1.01, 0, 1.0025);
    j.next(1.004);
    assert!((j.worst_late() - 0.001).abs() < 1e-12, "{}", j.worst_late());
    assert_eq!(j.backlogged(), 0);
}

#[test]
fn a_copy_out_waiting_for_the_one_before_counts_as_backlog_not_lateness() {
    let mut j = Jobs::default();
    j.push(0, 1.0, 1.01, 0, 0.9);
    j.push(1, 1.0001, 1.01, 0, 0.9);
    j.next(1.0);
    // The first ran until after the second's time.
    j.done(1.0005);
    j.next(1.0005);
    assert_eq!(j.backlogged(), 1);
    assert_eq!(j.worst_late(), 0.0);
}

/// A refresh exact in binary, so times a refresh apart compare exactly.
const R: f64 = 1.0 / 128.0;

/// The pipeline's own latency in these tests: a refresh, as Core
/// Animation's on a fixed 144 Hz display.
const LATENCY: f64 = R;

/// A frame shown a refresh later than the pipeline's latency.
const LATE: f64 = LATENCY + R;

/// Jobs on a screen of [`R`], one of batch `b` due at each of `due`, a
/// copy-out begun at 0.9 already shown with the pipeline's latency.
fn on_screen(due: &[(f64, u64)]) -> Jobs<u64> {
    let mut j = Jobs::default();
    j.set_screen(Some(R), 1);
    j.shown(1, 0.9, LATENCY);
    for &(at, b) in due {
        j.push(b, at, at + R, b, 0.9);
    }
    j
}

#[test]
fn after_a_frame_shown_a_refresh_late_the_next_is_let_go() {
    let mut j = on_screen(&[(1.0, 1)]);
    j.shown(1, 0.99, LATE);
    let Next::Drain(job) = j.next(1.0) else {
        panic!("let go");
    };
    assert_eq!(job.item, 1);
    assert_eq!(j.drained(), 1);
}

#[test]
fn after_a_frame_shown_on_its_refresh_none_is_let_go() {
    for late in [LATENCY, LATENCY + SHOWN_LATE * R] {
        let mut j = on_screen(&[(1.0, 1)]);
        j.shown(1, 0.99, late);
        assert!(matches!(j.next(1.0), Next::Run(_)), "{late}");
    }
}

#[test]
fn the_first_frame_shown_sets_the_latency_and_is_never_late() {
    let mut j = Jobs::default();
    j.set_screen(Some(R), 1);
    j.push(1, 1.0, 1.0 + R, 1, 0.9);
    j.shown(1, 0.99, 3.0 * R);
    assert!(matches!(j.next(1.0), Next::Run(_)));
}

/// `n` more copy-outs of layer 1 shown `late`, begun before 0.9.
fn shown_many(j: &mut Jobs<u64>, n: usize, late: f64) {
    for i in 0..n {
        j.shown(1, 0.8 + i as f64 * 1e-4, late);
    }
}

#[test]
fn one_frame_shown_oddly_early_does_not_make_the_rest_late() {
    // Twenty shown: the latency is the second soonest.
    let mut j = on_screen(&[(1.0, 1)]);
    shown_many(&mut j, 17, LATENCY);
    j.shown(1, 0.98, 0.0);
    j.shown(1, 0.99, LATENCY);
    assert!(matches!(j.next(1.0), Next::Run(_)));
}

#[test]
fn a_tenth_of_the_frames_shown_sooner_lowers_the_latency() {
    let mut j = on_screen(&[(1.0, 1)]);
    shown_many(&mut j, 16, LATENCY);
    j.shown(1, 0.97, 0.0);
    j.shown(1, 0.98, 0.0);
    j.shown(1, 0.99, LATENCY);
    assert!(
        matches!(j.next(1.0), Next::Drain(_)),
        "a refresh past the new latency"
    );
    let mut j = on_screen(&[(1.0, 1)]);
    shown_many(&mut j, 16, LATENCY);
    j.shown(1, 0.97, LATENCY - R / 4.0);
    j.shown(1, 0.98, LATENCY - R / 4.0);
    j.shown(1, 0.99, LATENCY + R / 4.0);
    assert!(
        matches!(j.next(1.0), Next::Run(_)),
        "half a refresh past it"
    );
}

#[test]
fn the_latency_is_learnt_from_the_last_sixty_four_frames_shown() {
    // Ten shown early, then more on time: while seven of the early ones
    // are among the last 64, they set the latency.
    for (on_time, drains) in [(56, true), (57, false)] {
        let mut j = Jobs::default();
        j.set_screen(Some(R), 1);
        j.push(1, 1.0, 1.0 + R, 1, 0.9);
        shown_many(&mut j, 10, 0.0);
        for i in 0..on_time {
            j.shown(1, 0.85 + i as f64 * 1e-4, LATENCY);
        }
        j.shown(1, 0.99, LATENCY);
        assert_eq!(
            matches!(j.next(1.0), Next::Drain(_)),
            drains,
            "{on_time} on time"
        );
    }
}

#[test]
fn news_from_another_layer_learns_the_latency_anew() {
    let mut j = on_screen(&[(1.0, 1)]);
    j.shown(2, 0.99, LATE);
    assert!(
        matches!(j.next(1.0), Next::Run(_)),
        "its first frame shown sets its latency"
    );
    let mut j = on_screen(&[(1.0, 1)]);
    j.waited(1, 0.99, R);
    j.shown(2, 0.95, LATENCY);
    assert!(
        matches!(j.next(1.0), Next::Run(_)),
        "a wait of the layer before says nothing of this one"
    );
    let mut j = on_screen(&[(1.0, 1)]);
    j.waited(2, 0.99, R);
    assert!(
        matches!(j.next(1.0), Next::Drain(_)),
        "a long wait needs no latency"
    );
}

#[test]
fn another_screen_at_the_same_refresh_learns_the_latency_anew() {
    let mut j = on_screen(&[(1.0, 1)]);
    j.shown(1, 0.99, LATE);
    j.set_screen(Some(R), 2);
    assert!(matches!(j.next(1.0), Next::Run(_)));
    j.push(2, 1.0 + R, 1.0 + 2.0 * R, 2, 0.9);
    j.shown(1, 1.0, LATE);
    assert!(
        matches!(j.next(1.0 + R), Next::Run(_)),
        "its first frame shown sets its latency"
    );
}

#[test]
fn the_same_refresh_again_keeps_the_latency_and_another_learns_it_anew() {
    let mut j = on_screen(&[(1.0, 1)]);
    j.set_screen(Some(R), 1);
    j.shown(1, 0.99, LATE);
    assert!(matches!(j.next(1.0), Next::Drain(_)), "the same refresh");
    let mut j = on_screen(&[(1.0, 1)]);
    j.shown(1, 0.99, LATE);
    j.set_screen(Some(R / 2.0), 1);
    assert!(
        matches!(j.next(1.0), Next::Run(_)),
        "another display: what was late there says nothing here"
    );
    j.push(2, 1.0 + R, 1.0 + 1.5 * R, 2, 0.9);
    j.shown(1, 1.0, LATE);
    assert!(
        matches!(j.next(1.0 + R), Next::Run(_)),
        "its first frame shown sets its latency"
    );
}

#[test]
fn without_a_known_refresh_nothing_is_let_go() {
    let mut j = on_screen(&[(1.0, 1)]);
    j.set_screen(None, 1);
    j.shown(1, 0.99, LATE);
    assert!(matches!(j.next(1.0), Next::Run(_)));
}

#[test]
fn a_report_of_an_older_copy_out_does_not_replace_a_newer_one() {
    let mut j = on_screen(&[(1.0, 1)]);
    j.shown(1, 0.99, LATENCY);
    j.shown(1, 0.98, LATE);
    assert!(matches!(j.next(1.0), Next::Run(_)));
    let mut j = on_screen(&[(1.0, 1)]);
    j.shown(1, 0.99, LATE);
    j.shown(1, 0.99, LATENCY);
    assert!(
        matches!(j.next(1.0), Next::Run(_)),
        "the same copy-out, again"
    );
}

#[test]
fn one_frame_is_let_go_for_each_late_frame_copied_after_the_last_let_go() {
    let mut j = on_screen(&[(1.0, 1), (1.0 + R, 2), (1.0 + 2.0 * R, 3)]);
    j.shown(1, 0.99, LATE);
    assert!(matches!(j.next(1.0), Next::Drain(_)));
    // Still late, but copied before the frame let go, or as it was: no
    // new news.
    j.shown(1, 0.995, LATE);
    j.shown(1, 1.0, LATE);
    assert!(matches!(j.next(1.0 + R), Next::Run(_)));
    // Copied after it and late: the queue is still backed up.
    j.shown(1, 1.0 + R, LATE);
    assert!(matches!(j.next(1.0 + 2.0 * R), Next::Drain(_)));
    assert_eq!(j.drained(), 2);
}

#[test]
fn at_most_one_frame_a_refresh_is_let_go() {
    let mut j = on_screen(&[(1.0, 1), (1.0 + R / 2.0, 2), (1.0 + R, 3)]);
    j.shown(1, 0.99, LATE);
    assert!(matches!(j.next(1.0), Next::Drain(_)));
    j.shown(1, 1.0 + R / 4.0, LATE);
    assert!(
        matches!(j.next(1.0 + R / 2.0), Next::Run(_)),
        "within a refresh"
    );
    j.shown(1, 1.0 + R / 2.0, LATE);
    assert!(
        matches!(j.next(1.0 + R), Next::Drain(_)),
        "a refresh after, to the tick"
    );
}

#[test]
fn two_frames_of_one_batch_are_never_let_go_in_a_row() {
    let mut j = on_screen(&[(1.0, 7), (1.0 + R, 7), (1.0 + 2.0 * R, 8)]);
    j.shown(1, 0.99, LATE);
    assert!(matches!(j.next(1.0), Next::Drain(_)));
    j.shown(1, 1.0 + R / 2.0, LATE);
    let Next::Run(same) = j.next(1.0 + R) else {
        panic!("the same batch, next in a row: runs");
    };
    assert_eq!(same.item, 7);
    j.shown(1, 1.0 + 1.5 * R, LATE);
    assert!(
        matches!(j.next(1.0 + 2.0 * R), Next::Drain(_)),
        "another batch"
    );
}

#[test]
fn after_a_copy_out_waited_half_a_refresh_for_a_drawable_the_next_is_let_go() {
    let mut j = on_screen(&[(1.0, 1)]);
    j.waited(1, 0.99, SHOWN_LATE * R + 1e-6);
    assert!(matches!(j.next(1.0), Next::Drain(_)));
    let mut j = on_screen(&[(1.0, 1)]);
    j.waited(1, 0.99, SHOWN_LATE * R);
    assert!(
        matches!(j.next(1.0), Next::Run(_)),
        "half a refresh, no more"
    );
}

#[test]
fn a_long_wait_counts_until_a_copy_out_begun_later_is_shown() {
    let mut j = on_screen(&[(1.0, 1)]);
    j.waited(1, 0.99, R);
    j.shown(1, 0.99, LATENCY);
    assert!(
        matches!(j.next(1.0), Next::Drain(_)),
        "the same copy-out shown on time: the wait still counts"
    );
    let mut j = on_screen(&[(1.0, 1)]);
    j.waited(1, 0.98, R);
    j.shown(1, 0.99, LATENCY);
    assert!(
        matches!(j.next(1.0), Next::Run(_)),
        "a later copy-out shown on time"
    );
    let mut j = on_screen(&[(1.0, 1)]);
    j.waited(1, 0.99, R);
    j.waited(1, 0.98, R);
    j.shown(1, 0.985, LATENCY);
    assert!(
        matches!(j.next(1.0), Next::Drain(_)),
        "the latest wait counts, not the last told"
    );
}

#[test]
fn without_a_known_refresh_or_on_another_a_wait_says_nothing() {
    let mut j = on_screen(&[(1.0, 1)]);
    j.set_screen(None, 1);
    j.waited(1, 0.99, R);
    j.set_screen(Some(R), 1);
    assert!(matches!(j.next(1.0), Next::Run(_)), "no refresh");
    let mut j = on_screen(&[(1.0, 1)]);
    j.waited(1, 0.99, R);
    j.set_screen(Some(R / 2.0), 1);
    assert!(matches!(j.next(1.0), Next::Run(_)), "another refresh");
}

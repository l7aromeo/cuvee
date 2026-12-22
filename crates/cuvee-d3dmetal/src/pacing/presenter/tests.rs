use super::*;

/// The layer of a test's copy-outs, and another.
const LAYER: usize = 1;
const OTHER: usize = 2;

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
    j.push("b", LAYER, 1.02, 1.03, 1.0);
    j.push("a", LAYER, 1.01, 1.02, 1.0);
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
        (a.item, a.copy_at, a.slot, a.queued_at),
        ("a", 1.01, 1.02, 1.0)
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
        j.push(item, LAYER, 1.0, 1.01, 0.9);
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
    j.push(0, LAYER, 1.0, 1.01, 0.9);
    j.next(1.0003);
    assert!((j.worst_late() - 0.0003).abs() < 1e-12);
    j.done(1.0004);
    // Scheduled already past its time: late only from when it came.
    j.push(1, LAYER, 1.001, 1.01, 1.002);
    j.next(1.0021);
    assert!(
        (j.worst_late() - 0.0003).abs() < 1e-12,
        "{}",
        j.worst_late()
    );
    j.done(1.0022);
    j.push(2, LAYER, 1.003, 1.01, 1.0025);
    j.next(1.004);
    assert!((j.worst_late() - 0.001).abs() < 1e-12, "{}", j.worst_late());
    assert_eq!(j.backlogged(), 0);
}

#[test]
fn a_copy_out_waiting_for_the_one_before_counts_as_backlog_not_lateness() {
    let mut j = Jobs::default();
    j.push(0, LAYER, 1.0, 1.01, 0.9);
    j.push(1, LAYER, 1.0001, 1.01, 0.9);
    j.next(1.0);
    // The first ran until after the second's time.
    j.done(1.0005);
    j.next(1.0005);
    assert_eq!(j.backlogged(), 1);
    assert_eq!(j.worst_late(), 0.0);
}

/// What a frame does on each of the two layers, come at 1 s, just then.
fn both(jobs: &Jobs<i32>) -> [Go; 2] {
    [LAYER, OTHER].map(|layer| jobs.may_go(layer, 1.0, 1.0))
}

#[test]
fn a_frame_goes_once_every_one_before_it_on_its_layer_is_copied_out() {
    let mut j = Jobs::default();
    let waits = Go::Wait(SYNCED_WAIT);
    assert_eq!(both(&j), [Go::Now; 2]);
    j.push(0, LAYER, 1.0, 1.01, 0.9);
    j.push(1, OTHER, 1.0, 1.01, 0.9);
    j.push(2, LAYER, 1.02, 1.03, 0.9);
    assert_eq!(both(&j), [waits; 2]);
    let told: Vec<_> = [1.0, 1.001, 1.02]
        .into_iter()
        .map(|now| {
            assert!(matches!(j.next(now), Next::Run(_)));
            let under_way = both(&j);
            j.done(now);
            (under_way, both(&j))
        })
        .collect();
    assert_eq!(
        told,
        [
            ([waits; 2], [waits; 2]),
            ([waits; 2], [waits, Go::Now]),
            ([waits, Go::Now], [Go::Now; 2]),
        ]
    );
}

#[test]
fn a_frame_waits_for_those_before_it_as_long_as_for_a_drawable_at_most() {
    let mut j = Jobs::default();
    j.push(0, LAYER, 1.0, 1.01, 0.9);
    let at = |now: f64| j.may_go(LAYER, 1.0, now);
    assert_eq!(at(1.75), Go::Wait(SYNCED_WAIT - 0.75));
    assert_eq!(at(1.0 + SYNCED_WAIT), Go::First);
    assert_eq!(at(2.0 + SYNCED_WAIT), Go::First);
}

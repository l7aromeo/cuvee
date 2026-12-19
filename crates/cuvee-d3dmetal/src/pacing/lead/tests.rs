use super::*;

const REFRESH: f64 = 1.0 / 144.0;

fn measured(times: impl IntoIterator<Item = f64>) -> Lead {
    let mut lead = Lead::default();
    for t in times {
        lead.copied(t);
    }
    lead
}

#[test]
fn until_enough_copy_outs_are_measured_the_lead_is_half_a_refresh() {
    let lead = measured(std::iter::repeat_n(0.0003, FEWEST - 1));
    assert_eq!(lead.slowest(), None);
    assert_eq!(lead.ahead(REFRESH), REFRESH / 2.0);
    assert!(!lead.short(REFRESH));
}

#[test]
fn the_lead_is_the_slowest_but_one_in_a_hundred_and_the_margin() {
    // 100 copy-outs, the slowest two 2 and 3 ms: the 99th percentile is
    // the second slowest.
    let mut times: Vec<f64> = (0..98).map(|i| 0.0002 + f64::from(i) * 1e-6).collect();
    times.extend([0.002, 0.003]);
    let lead = measured(times);
    assert_eq!(lead.slowest(), Some(0.002));
    assert!((lead.ahead(REFRESH) - (0.002 + MARGIN)).abs() < 1e-12);
    // Exactly FEWEST: measured, its slowest is the slowest but one.
    let lead = measured((0..FEWEST).map(|i| 0.0001 * (i + 1) as f64));
    assert!((lead.slowest().unwrap_or(0.0) - 0.0001 * (FEWEST - 1) as f64).abs() < 1e-12);
}

#[test]
fn only_the_last_copy_outs_count() {
    let mut lead = measured(std::iter::repeat_n(0.004, SAMPLES));
    for _ in 0..SAMPLES {
        lead.copied(0.0003);
    }
    assert_eq!(lead.slowest(), Some(0.0003));
    // Three slow ones left, over 1 % of the last: the lead keeps them.
    let mut lead = measured(std::iter::repeat_n(0.004, SAMPLES));
    for _ in 0..SAMPLES - 3 {
        lead.copied(0.0003);
    }
    assert_eq!(lead.slowest(), Some(0.004));
}

#[test]
fn a_lead_stays_under_a_refresh_less_the_margin() {
    let refresh = 1.0 / 240.0;
    let lead = measured(std::iter::repeat_n(0.004, FEWEST));
    assert!((lead.ahead(refresh) - (refresh - MARGIN)).abs() < 1e-12);
    assert!(lead.short(refresh));
    // 3 ms fits at 144 Hz.
    let lead = measured(std::iter::repeat_n(0.003, FEWEST));
    assert!((lead.ahead(REFRESH) - 0.004).abs() < 1e-12);
    assert!(!lead.short(REFRESH));
    // A display too fast for the margin keeps half a refresh.
    assert_eq!(most(0.0015), 0.00075);
}

#[test]
fn a_time_that_is_no_measurement_is_ignored() {
    let mut lead = measured(std::iter::repeat_n(0.0003, FEWEST - 1));
    lead.copied(f64::NAN);
    lead.copied(-0.001);
    lead.copied(f64::INFINITY);
    assert_eq!(lead.slowest(), None);
    lead.copied(0.0);
    assert_eq!(lead.slowest(), Some(0.0003));
}

#[test]
fn copy_outs_that_need_exactly_the_most_a_lead_may_be_are_not_short() {
    let slowest = most(REFRESH) - MARGIN;
    assert_eq!(slowest + MARGIN, most(REFRESH), "the boundary is exact");
    let lead = measured(std::iter::repeat_n(slowest, FEWEST));
    assert_eq!(lead.ahead(REFRESH), most(REFRESH));
    assert!(!lead.short(REFRESH));
}

#[test]
fn a_wait_for_the_drawable_is_not_copy_time() {
    // 0.2 ms of copy after 4.5 ms waiting for a drawable, a hundred times.
    let took = copy_time(1.0, 0.0045, 1.0047);
    assert!((took - 0.0002).abs() < 1e-9, "{took}");
    let lead = measured(std::iter::repeat_n(took, 100));
    assert!((lead.ahead(REFRESH) - (0.0002 + MARGIN)).abs() < 1e-9);
}

#[test]
fn one_spike_in_a_calm_run_never_sets_the_lead() {
    // At every count measured, one 16.65 ms copy-out among 0.1 ms ones,
    // wherever it falls.
    for n in FEWEST..=SAMPLES {
        for at in [0, n / 2, n - 1] {
            let lead = measured((0..n).map(|i| if i == at { 0.01665 } else { 0.0001 }));
            assert_eq!(lead.slowest(), Some(0.0001), "{n} {at}");
        }
    }
    // Two spikes under a hundred copy-outs are more than one in a hundred;
    // among the last 256, fewer.
    let lead = measured((0..50).map(|i| if i < 2 { 0.01665 } else { 0.0001 }));
    assert_eq!(lead.slowest(), Some(0.01665));
    let lead = measured((0..SAMPLES).map(|i| if i < 2 { 0.01665 } else { 0.0001 }));
    assert_eq!(lead.slowest(), Some(0.0001));
}

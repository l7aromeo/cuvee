use super::*;
use crate::pacing::COPY_LEAD;
use crate::pacing::sim::Random;

/// A fixed 144 Hz display, the commonest fixed refresh among gaming
/// monitors.
const REFRESH: f64 = 1.0 / 144.0;
const FRAMES: usize = 3000;
/// How far a shown time wanders around the display's refresh, one standard
/// deviation: a few microseconds, early as often as late.
const SHOWN_JITTER: f64 = 20e-6;
/// From a copy-out's start to its frame on the display (measured: p10
/// 4.1, p50 5.0, p90 6.5 ms).
const COPY_TO_SHOWN: f64 = 0.004;

#[derive(Debug, Default)]
struct Run {
    rate: f64,
    most_queued: usize,
    mean_queued: f64,
    /// Share of steps between slots longer than one interval and a half.
    doubled: f64,
}

/// A game whose Present returns when the queue lets it, then spends
/// `low`..`high` seconds on the next frame. With `shown_anchor`, the grid
/// follows each frame's jittered shown time, as it does in a game.
fn run(low: f64, high: f64, latency: u32, interval: u32, shown_anchor: bool) -> Run {
    let mut random = Random::new(7);
    let mut showing = VecDeque::new();
    let mut f = Fifo::default();
    f.display(REFRESH, COPY_LEAD);
    let phase = REFRESH / 3.0;
    f.shown(phase);
    f.set_latency(latency);
    let mut r = Run::default();
    let (mut back, mut first, mut last, mut doubled) = (0.0, 0.0, 0.0, 0);
    for i in 0..FRAMES {
        let present = back + random.uniform(low, high);
        let go = present.max(f.free_at(present));
        while shown_anchor && showing.front().is_some_and(|&s| s <= go) {
            if let Some(s) = showing.pop_front() {
                f.shown(s);
            }
        }
        let queued = f.queued(go) + 1;
        r.most_queued = r.most_queued.max(queued);
        r.mean_queued += queued as f64 / FRAMES as f64;
        let Some(at) = f.place(go + REFRESH + COPY_LEAD, interval) else {
            panic!("the queue is active from the first frame");
        };
        if shown_anchor {
            let copy = at - REFRESH - COPY_LEAD;
            let refresh = phase + ((copy + COPY_TO_SHOWN - phase) / REFRESH).ceil() * REFRESH;
            showing.push_back(refresh + random.normal(SHOWN_JITTER));
        }
        if i == 0 {
            first = at;
        } else if at - last > f64::from(interval) * REFRESH * 1.5 {
            doubled += 1;
        }
        last = at;
        back = go;
    }
    r.rate = (FRAMES - 1) as f64 / (last - first);
    r.doubled = f64::from(doubled) / (FRAMES - 1) as f64;
    r
}

#[test]
fn frames_around_one_refresh_keep_the_game_rate_at_latency_2_and_3() {
    // 6.5 to 7.5 ms, mean 7.0: the game alone makes 142.9 a second.
    let fair = 1.0 / 0.007;
    for latency in [2, 3] {
        let r = run(0.0065, 0.0075, latency, 1, false);
        assert!(r.rate > 0.97 * fair, "latency {latency}: {r:?}");
        assert!(
            r.most_queued <= latency as usize,
            "latency {latency}: {r:?}"
        );
    }
}

#[test]
fn a_game_faster_than_the_display_is_held_to_its_rate_and_runs_ahead_by_the_latency() {
    let r = run(0.004, 0.006, 3, 1, false);
    assert!(r.rate > 0.99 * 144.0 && r.rate < 144.01, "{r:?}");
    assert!(r.most_queued <= 3, "{r:?}");
    // As on Windows the game runs as far ahead as the latency lets it.
    assert!(r.mean_queued >= 2.5, "{r:?}");
}

#[test]
fn latency_1_keeps_the_display_rate_since_the_copy_stage_is_not_queued() {
    let r = run(0.004, 0.006, 1, 1, false);
    assert!(r.rate >= 143.0, "{r:?}");
    assert!(r.most_queued <= 1, "{r:?}");
}

#[test]
fn a_grid_following_jittered_shown_times_skips_no_refresh() {
    let r = run(0.004, 0.006, 4, 1, true);
    assert!(r.rate >= 143.0, "{r:?}");
    assert!(r.doubled <= 0.01, "{r:?}");
}

#[test]
fn interval_2_shows_one_present_every_two_refreshes() {
    let r = run(0.0065, 0.0075, 3, 2, false);
    assert!((r.rate - 72.0).abs() < 0.5, "{r:?}");
}

#[test]
fn latency_is_held_as_dxgi_holds_it() {
    let mut f = Fifo::default();
    assert_eq!(f.latency(), DEFAULT_LATENCY);
    f.set_latency(1);
    assert_eq!(f.latency(), 1);
    f.set_latency(0);
    assert_eq!(f.latency(), DEFAULT_LATENCY);
    f.set_latency(99);
    assert_eq!(f.latency(), MOST_LATENCY);
    f.set_latency(MOST_LATENCY);
    assert_eq!(f.latency(), MOST_LATENCY);
}

#[test]
fn nothing_is_placed_before_the_refresh_and_its_phase_are_known() {
    let mut f = Fifo::default();
    assert!(!f.active());
    assert_eq!(f.place(1.0, 1), None);
    f.display(REFRESH, COPY_LEAD);
    assert!(!f.active());
    assert_eq!(f.place(1.0, 1), None);
    f.shown(0.0);
    assert!(!f.active(), "a dropped drawable's time sets no phase");
    f.shown(0.5);
    assert!(f.active());
    assert!(f.place(1.0, 1).is_some());
    f.display(0.0, COPY_LEAD);
    assert!(!f.active());
    assert_eq!(f.place(2.0, 1), None);
}

#[test]
fn a_slot_is_the_first_refresh_at_or_after_the_soonest_time() {
    let mut f = Fifo::default();
    f.display(0.01, 0.0);
    f.shown(1.0);
    assert_eq!(f.place(1.023, 1), Some(1.03));
    // A time on the grid stays on it.
    let mut g = Fifo::default();
    g.display(0.01, 0.0);
    g.shown(1.0);
    assert!((g.place(1.05, 1).unwrap_or(0.0) - 1.05).abs() < 1e-12);
}

#[test]
fn each_slot_follows_the_last_by_the_interval_rounded_to_the_nearest_refresh() {
    let mut f = Fifo::default();
    f.display(0.01, 0.0);
    f.shown(1.0);
    assert_eq!(f.place(1.0, 1), Some(1.0));
    // Due at once, but the last slot holds 1.00: the next is one refresh on.
    let next = f.place(1.0, 1).unwrap_or(0.0);
    assert!((next - 1.01).abs() < 1e-12, "{next}");
    // Interval 3 puts it three refreshes after the last.
    let third = f.place(1.0, 3).unwrap_or(0.0);
    assert!((third - 1.04).abs() < 1e-12, "{third}");
    // Interval 0 counts as 1.
    let fourth = f.place(1.0, 0).unwrap_or(0.0);
    assert!((fourth - 1.05).abs() < 1e-12, "{fourth}");
}

#[test]
fn a_shown_time_a_hair_early_does_not_push_the_next_slot_a_refresh_on() {
    let mut f = Fifo::default();
    f.display(0.01, 0.0);
    f.shown(1.0);
    assert_eq!(f.place(1.0, 1), Some(1.0));
    // The display showed that frame 30 µs early: the phase moves.
    f.shown(0.99997);
    let next = f.place(1.0, 1).unwrap_or(0.0);
    assert!((next - 1.00997).abs() < 1e-9, "{next}");
}

#[test]
fn a_present_waits_while_the_latency_of_presents_is_queued() {
    let mut f = Fifo::default();
    f.display(0.01, 0.001);
    f.shown(1.0);
    f.set_latency(2);
    // Copy-outs start a refresh and the lead before each slot.
    f.placed(1.10);
    f.placed(1.12);
    assert_eq!(f.queued(1.0), 2);
    let free = f.free_at(1.0);
    assert!((free - 1.089).abs() < 1e-12, "{free}");
    // Once the first copy-out starts, one is queued and the next may go.
    assert_eq!(f.queued(1.0891), 1);
    assert_eq!(f.free_at(1.09), 1.09);
}

#[test]
fn slots_placed_out_of_order_queue_in_copy_order_and_the_last_stays_the_latest() {
    let mut f = Fifo::default();
    f.display(0.01, 0.0);
    f.shown(1.0);
    f.set_latency(1);
    f.placed(1.20);
    f.placed(1.10);
    // The earliest copy-out frees the queue first.
    let free = f.free_at(1.0);
    assert!((free - 1.19).abs() < 1e-12, "{free}");
    assert_eq!(f.queued(1.095), 1);
    // The next slot follows 1.20, not 1.10.
    let next = f.place(1.0, 1).unwrap_or(0.0);
    assert!((next - 1.21).abs() < 1e-12, "{next}");
}

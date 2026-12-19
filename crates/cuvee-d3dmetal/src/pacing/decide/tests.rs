use super::*;

const REFRESH: f64 = 0.01;

fn decision(what: What, real: bool) -> Decision {
    Decision {
        what,
        real,
        index: 1,
        generated: 1,
    }
}

/// A queue on a 100 Hz grid through 1.0, latency 3.
fn active_fifo() -> Fifo {
    let mut f = Fifo::default();
    f.display(REFRESH, COPY_LEAD);
    f.shown(1.0);
    f
}

#[test]
fn without_vsync_the_meters_decision_stands() {
    let mut f = active_fifo();
    assert_eq!(
        settle(decision(What::PassThrough, true), &mut f, 0, 1.0, REFRESH),
        Fate::CopyNow
    );
    assert_eq!(
        settle(decision(What::Drop, true), &mut f, 0, 1.0, REFRESH),
        Fate::Drop
    );
    assert_eq!(
        settle(decision(What::Drop, false), &mut f, 0, 1.0, REFRESH),
        Fate::Drop
    );
    assert_eq!(f.queued(1.0), 0, "nothing queued without vsync");
}

#[test]
fn a_scheduled_frame_is_copied_out_a_refresh_and_the_lead_before_its_slot() {
    let mut f = Fifo::default();
    let fate = settle(
        decision(What::PresentAt(1.05), false),
        &mut f,
        0,
        1.0,
        REFRESH,
    );
    let Fate::CopyAt { copy_at, slot } = fate else {
        panic!("{fate:?}");
    };
    assert_eq!(slot, 1.05);
    assert!((copy_at - (1.05 - REFRESH - COPY_LEAD)).abs() < 1e-12);
}

#[test]
fn with_vsync_a_slot_the_meter_placed_counts_as_queued() {
    let mut f = active_fifo();
    settle(
        decision(What::PresentAt(1.05), false),
        &mut f,
        1,
        1.0,
        REFRESH,
    );
    assert_eq!(f.queued(1.0), 1);
}

#[test]
fn with_vsync_an_unpaced_frame_gets_the_queues_slot() {
    let mut f = active_fifo();
    let fate = settle(
        decision(What::PassThrough, false),
        &mut f,
        1,
        1.003,
        REFRESH,
    );
    // The first refresh it can make: a refresh and the lead after now.
    let Fate::CopyAt { slot, .. } = fate else {
        panic!("{fate:?}");
    };
    assert!((slot - 1.02).abs() < 1e-12, "{slot}");
    // Interval 2: the next one two refreshes later.
    let Fate::CopyAt { slot, .. } = settle(
        decision(What::PassThrough, false),
        &mut f,
        2,
        1.003,
        REFRESH,
    ) else {
        panic!("queued");
    };
    assert!((slot - 1.04).abs() < 1e-12, "{slot}");
}

#[test]
fn with_vsync_a_real_frame_the_meter_would_drop_gets_the_queues_slot() {
    let mut f = active_fifo();
    let fate = settle(decision(What::Drop, true), &mut f, 1, 1.003, REFRESH);
    assert!(matches!(fate, Fate::CopyAt { .. }), "{fate:?}");
}

#[test]
fn with_vsync_a_generated_frame_the_meter_drops_stays_dropped() {
    let mut f = active_fifo();
    assert_eq!(
        settle(decision(What::Drop, false), &mut f, 1, 1.003, REFRESH),
        Fate::Drop
    );
    assert_eq!(f.queued(1.003), 0);
}

#[test]
fn with_vsync_but_no_phase_yet_an_unpaced_frame_is_copied_now() {
    let mut f = Fifo::default();
    f.display(REFRESH, COPY_LEAD);
    assert_eq!(
        settle(decision(What::PassThrough, true), &mut f, 1, 1.0, REFRESH),
        Fate::CopyNow
    );
    assert_eq!(
        settle(decision(What::Drop, true), &mut f, 1, 1.0, REFRESH),
        Fate::Drop
    );
}

#[test]
fn a_pacer_without_a_screen_places_copy_outs_by_60_hz() {
    let mut p = Pacer::default();
    p.set_interval(1);
    p.display(None);
    // Nothing is active without a screen: frames go now.
    p.shown(1.0, false);
    assert_eq!(p.present(1.0).0, Fate::CopyNow);
    p.display(Some(0.0));
    assert_eq!(
        p.present(1.0).0,
        Fate::CopyNow,
        "a zero refresh is no screen"
    );
}

#[test]
fn a_pacer_paces_steady_2x_batches_one_refresh_apart() {
    let refresh = 1.0 / 144.0;
    let mut p = Pacer::default();
    p.display(Some(refresh));
    p.set_ring(3);
    p.shown(1.0, false);
    let mut slots = Vec::new();
    let mut shown: Vec<f64> = Vec::new();
    for frame in 0..200u64 {
        let t = 1.0 + frame as f64 / 72.0;
        p.content(frame, t);
        while shown.first().is_some_and(|&s| s <= t) {
            p.shown(shown.remove(0), true);
        }
        p.batch(frame, Some(1));
        for _ in 0..2 {
            let (fate, d) = p.present(t + 0.004);
            if let Fate::CopyAt { copy_at, slot } = fate {
                assert!((slot - copy_at - refresh - COPY_LEAD).abs() < 1e-12);
                slots.push(slot);
                shown.push(slot);
            } else if frame > 1 {
                panic!("frame {frame}: {fate:?} {d:?}");
            }
        }
    }
    let steps: Vec<i64> = slots
        .windows(2)
        .map(|w| ((w[1] - w[0]) / refresh).round() as i64)
        .collect();
    assert!(steps.iter().all(|&s| s == 1), "{steps:?}");
    assert!(p.meter().delay() > 0.0);
}

#[test]
fn the_games_present_waits_for_the_queue_only_with_vsync() {
    let mut p = Pacer::default();
    p.display(Some(REFRESH));
    p.shown(1.0, false);
    p.set_latency(1);
    assert_eq!(p.latency(), 1);
    p.set_interval(1);
    assert_eq!(p.interval(), 1);
    let (Fate::CopyAt { copy_at, .. }, _) = p.present(1.0) else {
        panic!("queued");
    };
    assert_eq!(p.free_at(1.0), copy_at);
    p.set_interval(0);
    assert_eq!(p.free_at(1.0), 1.0);
    assert!(p.fifo().active());
}

#[test]
fn a_skipped_present_counts_in_the_batch() {
    let mut p = Pacer::default();
    p.display(Some(REFRESH));
    p.shown(0.5, false);
    p.content(1, 1.0);
    p.batch(1, Some(0));
    p.content(2, 1.02);
    p.batch(2, Some(1));
    p.skip();
    assert!(p.present(1.024).1.real);
}

#[test]
fn a_pacer_keeps_the_games_interval_and_latency() {
    let mut p = Pacer::default();
    assert_eq!(
        (p.interval(), p.latency()),
        (0, crate::pacing::fifo::DEFAULT_LATENCY)
    );
    p.set_interval(2);
    p.set_latency(2);
    assert_eq!((p.interval(), p.latency()), (2, 2));
}

#[test]
fn a_pacer_holds_waiting_frames_to_the_rings_size() {
    // 4x due at once with a ring of one slot: the second generated frame
    // finds it taken (as in the meter's own case).
    let run = |slots: usize| {
        let mut p = Pacer::default();
        p.display(Some(1.0 / 144.0));
        p.set_ring(slots);
        p.shown(0.5, false);
        let second = 1.0 + 1.0 / 36.0;
        p.content(1, 1.0);
        p.batch(1, Some(0));
        p.present(1.004);
        p.content(2, second);
        p.batch(2, Some(3));
        (0..4)
            .map(|_| p.present(second + 0.004).0)
            .filter(|f| *f == Fate::Drop)
            .count()
    };
    assert_eq!(run(1), 1);
    assert_eq!(run(6), 0);
}

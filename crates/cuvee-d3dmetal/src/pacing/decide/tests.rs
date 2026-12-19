use super::*;

/// Reports real frame `frame`'s batch as the generator does: its first
/// encode, then one for each later generated frame.
fn report(p: &mut Pacer, frame: u64, generated: Option<u32>) {
    // Start number `frame` presented frame `frame`: the batch names it.
    p.start(frame, frame);
    p.batch(frame, generated);
    for _ in 1..generated.unwrap_or(0) {
        p.encoded();
    }
}

const REFRESH: f64 = 0.01;

fn decision(what: What, real: bool) -> Decision {
    Decision {
        what,
        real,
        index: 1,
        generated: 1,
        frame: 1,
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
        settle(
            decision(What::PresentAt(1.05), true),
            &mut f,
            0,
            1.0,
            REFRESH
        ),
        Fate::CopyAt {
            copy_at: 1.05 - REFRESH - COPY_LEAD,
            slot: 1.05
        }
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
fn with_vsync_but_no_phase_yet_an_unpaced_frame_is_copied_now() {
    let mut f = Fifo::default();
    f.display(REFRESH, COPY_LEAD);
    assert_eq!(
        settle(decision(What::PassThrough, true), &mut f, 1, 1.0, REFRESH),
        Fate::CopyNow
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
        report(&mut p, frame, Some(1));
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
    report(&mut p, 1, Some(0));
    p.content(2, 1.02);
    report(&mut p, 2, Some(1));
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
fn a_pacer_never_drops_a_frame_even_past_the_rings_size() {
    // 4x due at once with a ring of one slot: the game was not held, yet
    // every frame keeps a refresh of its own; the meter counts the ones
    // that found the ring full.
    let run = |slots: usize| {
        let mut p = Pacer::default();
        p.display(Some(1.0 / 144.0));
        p.set_ring(slots);
        p.shown(0.5, false);
        let second = 1.0 + 1.0 / 36.0;
        p.content(1, 1.0);
        report(&mut p, 1, Some(0));
        p.present(1.004);
        p.content(2, second);
        report(&mut p, 2, Some(3));
        let scheduled = (0..4)
            .filter(|_| matches!(p.present(second + 0.004).0, Fate::CopyAt { .. }))
            .count();
        (scheduled, p.meter().overflow())
    };
    assert_eq!(run(1), (4, 2));
    assert_eq!(run(6), (4, 0));
}

/// A fixed 144 Hz display: the owner's.
const HZ144: f64 = 1.0 / 144.0;
/// From `SIMULATION_START` to the batch's first present: the frame's work.
const GAME_WORK: f64 = 0.004;

/// What a held game did over its last half.
#[derive(Debug, Default)]
struct Held {
    /// Presents not scheduled for a refresh of their own, after the start.
    unscheduled: usize,
    /// Scheduled presents that share a refresh with another.
    shared: usize,
    /// Real frames a second.
    real_rate: f64,
    /// Frames shown a second.
    shown_rate: f64,
    /// The largest gap between consecutive slots, in refreshes.
    widest_step: i64,
    /// The largest time from a real frame's `SIMULATION_START` to its slot.
    worst_real_delay: f64,
    /// The slots of the last half, in order.
    slots: Vec<f64>,
}

/// A game that would make `base` real frames a second with `generated`
/// frames each, held by the pacer: each present waits until `free_at`, and
/// the next frame starts once the batch's last present returned. The
/// display shows each scheduled frame at its slot; from batch `switch`
/// (if any) the screen's refresh is `then`.
fn held(base: f64, generated: u32, batches: usize, switch: Option<(usize, f64)>) -> Held {
    held_with(base, generated, batches, switch, |_| {})
}

/// [`held`] with the pacer set up by `tune` first (its mode, a target).
fn held_with(
    base: f64,
    generated: u32,
    batches: usize,
    switch: Option<(usize, f64)>,
    tune: impl Fn(&mut Pacer),
) -> Held {
    let mut p = Pacer::default();
    tune(&mut p);
    let mut refresh = HZ144;
    p.display(Some(refresh));
    p.set_ring(generated as usize + 2);
    p.shown(1.0 - 0.5 * refresh, false);
    let mut random = crate::pacing::sim::Random::new(11);
    let (mut t, mut ready) = (1.0, 1.0);
    let mut on_screen: Vec<f64> = Vec::new();
    let mut h = Held::default();
    let mut slots = Vec::new();
    let (mut began, mut real_from) = (0.0, 0usize);
    let mut real_count = 0usize;
    let half = batches / 2;
    for n in 0..batches {
        if let Some((at, then)) = switch
            && n == at
        {
            refresh = then;
            p.display(Some(refresh));
        }
        if n == half {
            began = t;
            real_from = real_count;
            slots.clear();
        }
        t = (t + (1.0 + random.normal(0.05)).max(0.5) / base).max(ready);
        p.content(n as u64, t);
        let mut now = t + GAME_WORK;
        report(&mut p, n as u64, Some(generated));
        for k in 0..=generated {
            now = now.max(p.free_at(now));
            on_screen.sort_by(f64::total_cmp);
            while on_screen.first().is_some_and(|&s| s <= now) {
                p.shown(on_screen.remove(0), true);
            }
            match p.present(now).0 {
                Fate::CopyAt { slot, .. } => {
                    on_screen.push(slot);
                    if n >= half {
                        slots.push(slot);
                        if k == generated {
                            h.worst_real_delay = h.worst_real_delay.max(slot - t);
                        }
                    }
                }
                _ if n >= 2 => h.unscheduled += 1,
                _ => {}
            }
        }
        real_count += 1;
        ready = now;
    }
    let seconds = t - began;
    h.real_rate = (real_count - real_from) as f64 / seconds;
    h.shown_rate = slots.len() as f64 / seconds;
    let steps: Vec<i64> = slots
        .windows(2)
        .map(|w| ((w[1] - w[0]) / refresh).round() as i64)
        .collect();
    h.shared = steps.iter().filter(|&&s| s == 0).count();
    h.widest_step = steps.iter().copied().max().unwrap_or(0);
    h.slots = slots;
    h
}

#[test]
fn a_game_faster_than_the_display_is_held_to_n_frames_per_refresh_without_drops() {
    // 66 real frames a second asks 198 a second at 3x and 264 at 4x of a
    // 144 Hz display: every frame keeps its own refresh
    // and the game is held to 48 and 36 real frames a second.
    for generated in [1u32, 2, 3] {
        let h = held(66.0, generated, 1200, None);
        let cap = 144.0 / f64::from(generated + 1);
        let what = format!("{}x: {h:?}", generated + 1);
        assert_eq!(h.unscheduled, 0, "{what}");
        assert_eq!(h.shared, 0, "{what}");
        if cap < 66.0 {
            assert_eq!(h.widest_step, 1, "held: one refresh apart: {what}");
        }
        assert!((h.real_rate - cap.min(66.0)).abs() < 1.0, "{what}");
        assert!(
            h.shown_rate > (66.0 * f64::from(generated + 1)).min(144.0) - 2.0,
            "{what}"
        );
        // At most one batch queued: the real frame is shown within two
        // batch spans and a refresh of its start.
        assert!(
            h.worst_real_delay < (2.0 * f64::from(generated + 1) + 1.5) * HZ144 + GAME_WORK,
            "{what}"
        );
    }
}

#[test]
fn a_refresh_change_moves_the_cap() {
    // 3x at 66 a second, the screen going from 144 Hz to 120 Hz halfway.
    let h = held(66.0, 2, 1200, Some((300, 1.0 / 120.0)));
    assert_eq!(h.unscheduled, 0, "{h:?}");
    assert_eq!(h.shared, 0, "{h:?}");
    assert!((h.real_rate - 40.0).abs() < 1.0, "{h:?}");
}

#[test]
fn a_game_slower_than_the_cap_is_never_held() {
    // 4x at 30 real frames a second: 120 of 144 refreshes, nothing to hold.
    let h = held(30.0, 3, 600, None);
    assert_eq!(h.unscheduled, 0, "{h:?}");
    assert_eq!(h.shared, 0, "{h:?}");
    assert!((h.real_rate - 30.0).abs() < 1.0, "{h:?}");
}

/// A pacer at 3x on 144 Hz with a few batches paced, and the time after.
fn pacing_3x() -> (Pacer, f64) {
    let mut p = Pacer::default();
    p.display(Some(HZ144));
    p.set_ring(4);
    p.shown(1.0, false);
    let mut t = 1.0;
    for n in 0..4u64 {
        t += 1.0 / 48.0;
        p.content(n, t);
        report(&mut p, n, Some(2));
        for _ in 0..3 {
            p.present(t + GAME_WORK);
        }
    }
    (p, t)
}

#[test]
fn a_covered_window_falls_back_to_pass_through() {
    // A covered window presents on (about 120 a second) with every
    // presentedTime 0: no slot is ever confirmed, so holding the game
    // would only stall it.
    let (mut p, mut t) = pacing_3x();
    for _ in 0..crate::pacing::decide::HIDDEN_AFTER {
        p.shown(0.0, true);
    }
    t += 1.0 / 48.0;
    p.content(9, t);
    report(&mut p, 9, Some(2));
    assert_eq!(p.present(t + GAME_WORK).0, Fate::CopyNow);
    assert_eq!(p.free_at(t + GAME_WORK), t + GAME_WORK, "never held");
    assert!(!p.holds());
    // Shown again: paced again.
    p.shown(t + 0.01, false);
    let (fate, _) = p.present(t + GAME_WORK);
    assert!(matches!(fate, Fate::CopyAt { .. }), "{fate:?}");
}

#[test]
fn a_few_unshown_frames_keep_pacing() {
    let (mut p, mut t) = pacing_3x();
    for _ in 1..crate::pacing::decide::HIDDEN_AFTER {
        p.shown(0.0, true);
    }
    t += 1.0 / 48.0;
    p.content(9, t);
    report(&mut p, 9, Some(2));
    assert!(matches!(p.present(t + GAME_WORK).0, Fate::CopyAt { .. }));
    assert!(p.holds());
}

#[test]
fn a_window_that_stops_reporting_shown_frames_falls_back_to_pass_through() {
    // Minimized: no presented handler runs at all.
    let (mut p, mut t) = pacing_3x();
    let mut fates = Vec::new();
    for n in 10..10 + crate::pacing::decide::SILENT_MOST as u64 {
        t += 1.0 / 48.0;
        p.content(n, t);
        report(&mut p, n, Some(2));
        for _ in 0..3 {
            fates.push(p.present(t + GAME_WORK).0);
        }
    }
    assert_eq!(fates.last(), Some(&Fate::CopyNow), "{fates:?}");
    assert!(!p.holds());
    p.shown(0.0, false);
    p.shown(t + 0.01, false);
    assert!(p.holds(), "a shown frame brings pacing back");
}

#[test]
fn a_game_that_stops_frame_generation_leaves_pacing_within_a_batch() {
    // A menu or pause: the batches stop, the presents go on.
    let (mut p, t) = pacing_3x();
    assert!(p.holds());
    let later = t + 1.0;
    p.shown(later, false);
    let (fate, d) = p.present(later);
    assert_eq!(fate, Fate::CopyNow, "{d:?}");
    assert!(!p.holds());
    assert_eq!(p.free_at(later), later);
}

#[test]
fn uncapped_frame_generation_is_never_held_and_shown_as_made() {
    // V-Sync off in NVIDIA's settings: every present goes out as made.
    let h = held_with(66.0, 3, 600, None, |p| p.set_mode(Mode::Uncapped));
    assert_eq!(
        h.unscheduled,
        4 * 598,
        "every present after the start: {h:?}"
    );
    assert!((h.real_rate - 66.0).abs() < 1.0, "never held: {h:?}");
    let (mut p, t) = pacing_3x();
    p.set_mode(Mode::Uncapped);
    assert_eq!(p.mode(), Mode::Uncapped);
    assert!(!p.holds());
    assert_eq!(p.free_at(t), t);
    p.content(9, t + 0.02);
    report(&mut p, 9, Some(2));
    assert_eq!(p.present(t + 0.024).0, Fate::CopyNow);
    // With vsync asked too, the queue does not take it either.
    p.set_interval(1);
    assert_eq!(p.present(t + 0.025).0, Fate::CopyNow);
    assert_eq!(p.free_at(t + 0.025), t + 0.025);
}

#[test]
fn the_pacing_mode_comes_from_its_setting() {
    assert_eq!(
        Mode::from_setting(None),
        Some(Mode::Paced),
        "paced by default"
    );
    assert_eq!(Mode::from_setting(Some("paced")), Some(Mode::Paced));
    assert_eq!(Mode::from_setting(Some("uncapped")), Some(Mode::Uncapped));
    assert_eq!(Mode::from_setting(Some("vsync")), None, "unknown: refused");
    assert_eq!(Pacer::default().mode(), Mode::Paced);
}

#[test]
fn a_reflex_target_below_the_refresh_sets_the_pace() {
    // A 120 a second target (the game's cap through Reflex) at 4x on
    // 144 Hz: 30 real and 120 shown, a 120th of a second apart on
    // average, each on a refresh of its own, never drifting a refresh.
    let pace = 1.0 / 120.0;
    let h = held_with(66.0, 3, 1200, None, |p| p.set_target(Some(120.0)));
    assert_eq!(h.unscheduled, 0, "{h:?}");
    assert_eq!(h.shared, 0, "{h:?}");
    assert!((h.real_rate - 30.0).abs() < 1.0, "{h:?}");
    assert!((h.shown_rate - 120.0).abs() < 2.0, "{h:?}");
    assert_eq!(h.widest_step, 2, "every refresh but one in six: {h:?}");
    let first = h.slots[0];
    let drift = h
        .slots
        .iter()
        .enumerate()
        .map(|(k, &s)| (s - first - k as f64 * pace).abs())
        .fold(0.0, f64::max);
    assert!(drift < HZ144, "{drift}");
}

#[test]
fn a_reflex_target_above_the_refresh_or_none_leaves_the_refresh() {
    for target in [Some(240.0), Some(0.0), None] {
        let h = held_with(66.0, 3, 600, None, |p| p.set_target(target));
        assert!((h.real_rate - 36.0).abs() < 1.0, "{target:?}: {h:?}");
        assert_eq!(h.widest_step, 1, "{target:?}: {h:?}");
    }
}

#[test]
fn a_window_is_minimized_only_past_the_silent_limit() {
    // 2x at 72, no frame ever reported after the first: the present past
    // SILENT_MOST is the first passed through.
    let mut p = Pacer::default();
    p.display(Some(HZ144));
    p.set_ring(3);
    p.shown(1.0, false);
    let mut first_passed = None;
    let mut presents = 0;
    for n in 0..SILENT_MOST as u64 {
        let t = 1.0 + (n + 1) as f64 / 72.0;
        p.content(n, t);
        report(&mut p, n, Some(1));
        for _ in 0..2 {
            presents += 1;
            if p.present(t + GAME_WORK).0 == Fate::CopyNow && n > 0 && first_passed.is_none() {
                first_passed = Some(presents);
            }
        }
    }
    assert_eq!(first_passed, Some(SILENT_MOST + 1));
}

#[test]
fn passed_through_presents_keep_their_place_in_the_batch() {
    let (mut p, t) = pacing_3x();
    for _ in 0..HIDDEN_AFTER {
        p.shown(0.0, true);
    }
    p.content(9, t + 0.02);
    report(&mut p, 9, Some(2));
    let places: Vec<(u32, bool)> = (0..3)
        .map(|_| {
            let (fate, d) = p.present(t + 0.024);
            assert_eq!(fate, Fate::CopyNow);
            (d.index, d.real)
        })
        .collect();
    assert_eq!(places, [(1, false), (2, false), (3, true)]);
}

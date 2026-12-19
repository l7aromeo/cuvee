use super::*;
use crate::pacing::sim::Random;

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
/// Copy-outs' lead in the queue's tests: half a refresh, as until measured.
const AHEAD: f64 = REFRESH / 2.0;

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
    f.display(REFRESH);
    f.shown(1.0);
    f
}

#[test]
fn without_vsync_the_meters_decision_stands() {
    let mut f = active_fifo();
    assert_eq!(
        settle(decision(What::PassThrough, true), &mut f, 0, 1.0, AHEAD),
        Fate::CopyNow
    );
    assert_eq!(
        settle(decision(What::PresentAt(1.05), true), &mut f, 0, 1.0, AHEAD),
        Fate::CopyAt {
            copy_at: 1.05 - AHEAD,
            slot: 1.05
        }
    );
    assert_eq!(f.queued(1.0), 0, "nothing queued without vsync");
}

#[test]
fn a_scheduled_frame_is_copied_out_its_lead_before_its_slot() {
    let mut f = Fifo::default();
    let fate = settle(
        decision(What::PresentAt(1.05), false),
        &mut f,
        0,
        1.0,
        0.002,
    );
    let Fate::CopyAt { copy_at, slot } = fate else {
        panic!("{fate:?}");
    };
    assert_eq!(slot, 1.05);
    assert!((copy_at - 1.048).abs() < 1e-12);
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
    let fate = settle(decision(What::PassThrough, false), &mut f, 1, 1.003, AHEAD);
    // The first refresh whose copy-out, half a refresh before it, is
    // still ahead.
    let Fate::CopyAt { slot, .. } = fate else {
        panic!("{fate:?}");
    };
    assert!((slot - 1.01).abs() < 1e-12, "{slot}");
    // Interval 2: the next one two refreshes later.
    let Fate::CopyAt { slot, .. } =
        settle(decision(What::PassThrough, false), &mut f, 2, 1.003, AHEAD)
    else {
        panic!("queued");
    };
    assert!((slot - 1.03).abs() < 1e-12, "{slot}");
}

#[test]
fn with_vsync_but_no_phase_yet_an_unpaced_frame_is_copied_now() {
    let mut f = Fifo::default();
    f.display(REFRESH);
    assert_eq!(
        settle(decision(What::PassThrough, true), &mut f, 1, 1.0, AHEAD),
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
                assert!((slot - copy_at - refresh / 2.0).abs() < 1e-12);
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
    // that found the ring full: all but the first, none copied out yet.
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
    assert_eq!(run(1), (4, 3));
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
    let mut random = Random::new(11);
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

/// A game at 40 frames a second, 4x on 144 Hz with Streamline's latency of
/// a batch's presents, its presents held by the pacer: the slots its
/// frames got and when each present went on.
fn held_4x(interval: u32) -> (Vec<i64>, Vec<i64>) {
    let refresh = 1.0 / 144.0;
    let mut p = Pacer::default();
    p.display(Some(refresh));
    p.set_ring(5);
    p.set_latency(4);
    p.set_interval(interval);
    p.shown(1.0, false);
    let (mut slots, mut went, mut shown) = (Vec::new(), Vec::new(), Vec::<f64>::new());
    let mut now: f64 = 1.0;
    for frame in 0..120u64 {
        now = now.max(1.0 + frame as f64 / 40.0);
        p.content(frame, now);
        report(&mut p, frame, Some(3));
        for _ in 0..4 {
            now += 0.0005;
            now = now.max(p.free_at(now));
            while shown.first().is_some_and(|&s| s <= now) {
                p.shown(shown.remove(0), true);
            }
            went.push(now);
            let (fate, decision) = p.present(now);
            if let Fate::CopyAt { slot, .. } = fate {
                shown.push(slot);
            }
            // The meter's own slots; a frame it passes through gets the
            // queue's slot with vsync and none without.
            if let What::PresentAt(slot) = decision.what {
                slots.push(slot);
            }
        }
    }
    // In refreshes and microseconds: grids anchored by other shown times
    // round apart in the last bits.
    let refreshes = slots.iter().map(|s| ((s - 1.0) / refresh).round() as i64);
    let micros = went.iter().map(|w| (w * 1e6).round() as i64);
    (refreshes.collect(), micros.collect())
}

#[test]
fn the_games_vsync_adds_no_wait_to_paced_frames() {
    let (paced, went) = held_4x(0);
    assert!(paced.len() > 400, "paced: {}", paced.len());
    // Each of the game's vsynced presents goes on when it would without
    // vsync, to the same refresh: the meter's slots count as the queue's.
    assert_eq!(held_4x(1), (paced, went));
}

/// What became of a paced 4x run's copy-outs on a display flipping each at
/// the first vblank after it ends.
#[derive(Debug, Default)]
struct Flips {
    /// Frames counted, after the first [`SETTLED`] batches.
    shown: usize,
    /// Of them, shown at a refresh after their slot, and the most refreshes
    /// late.
    late: usize,
    most_late: i64,
    /// Shown at a refresh before their slot.
    early: usize,
    /// Copy-outs due before the present that placed them: a slot nearer
    /// than the lead.
    behind: usize,
    /// The lead at the end, in seconds.
    ahead: f64,
}

/// Batches before frames count: the lead is measured from 32 copy-outs.
const SETTLED: u64 = 30;

/// A game at `rate` real frames a second, 4x on a display at `hz`, its
/// copy-outs taking `copy` seconds each (drawn per frame), the presenter
/// waking up to 0.13 ms late; `measure` false never tells the pacer how
/// long they took.
fn flips(hz: f64, rate: f64, measure: bool, mut copy: impl FnMut(&mut Random) -> f64) -> Flips {
    let refresh = 1.0 / hz;
    let vblank = |t: f64| 1.0 + ((t - 1.0) / refresh).ceil() * refresh;
    let mut random = Random::new(11);
    let mut p = Pacer::default();
    p.display(Some(refresh));
    p.set_ring(5);
    p.set_latency(4);
    p.shown(1.0, false);
    // (when, copy-out took or None, shown at or None), delivered in order.
    let mut later: Vec<(f64, Option<f64>, Option<f64>)> = Vec::new();
    let mut r = Flips::default();
    let mut now: f64 = 1.0;
    for frame in 0..300u64 {
        now = now.max(1.0 + frame as f64 / rate);
        p.content(frame, now);
        report(&mut p, frame, Some(3));
        for _ in 0..4 {
            now += 0.0005;
            now = now.max(p.free_at(now));
            later.sort_by(|a, b| a.0.total_cmp(&b.0));
            while later.first().is_some_and(|e| e.0 <= now) {
                let (_, took, shown) = later.remove(0);
                if let Some(took) = took.filter(|_| measure) {
                    p.copied(took);
                }
                if let Some(shown) = shown {
                    p.shown(shown, true);
                }
            }
            let (Fate::CopyAt { copy_at, slot }, _) = p.present(now) else {
                continue;
            };
            if copy_at < now - 1e-9 {
                r.behind += 1;
            }
            let took = copy(&mut random);
            let end = copy_at.max(now) + random.uniform(0.0, 0.00013) + took;
            let at = vblank(end);
            later.push((end, Some(took), None));
            later.push((at, None, Some(at)));
            if frame >= SETTLED {
                r.shown += 1;
                let off = ((at - slot) / refresh).round() as i64;
                if off > 0 {
                    r.late += 1;
                    r.most_late = r.most_late.max(off);
                } else if off < 0 {
                    r.early += 1;
                }
            }
        }
    }
    r.ahead = p.ahead();
    r
}

#[test]
fn at_240_hz_measured_copy_outs_start_later_and_make_their_refresh() {
    // Copies of 0.15 to 0.35 ms, one in 200 taking 1.5 ms.
    let r = flips(240.0, 50.0, true, |random| {
        if random.uniform(0.0, 1.0) < 0.005 {
            0.0015
        } else {
            random.uniform(0.00015, 0.00035)
        }
    });
    assert!(r.shown > 1000, "{r:?}");
    assert_eq!(r.early, 0, "{r:?}");
    assert!(r.late * 100 <= r.shown, "at most the slow 1 %: {r:?}");
    // The lead covers the copies and the margin, not half a refresh:
    // about 1.35 ms of 2.08.
    let margin = crate::pacing::lead::MARGIN;
    assert!(r.ahead < 0.5 / 240.0 && r.ahead > margin + 0.0003, "{r:?}");
}

#[test]
fn a_copy_slower_than_half_a_refresh_still_makes_its_refresh() {
    let slow = |random: &mut Random| random.uniform(0.0036, 0.0040);
    let r = flips(144.0, 36.0, true, slow);
    assert!(r.shown > 1000, "{r:?}");
    assert_eq!((r.late, r.early, r.behind), (0, 0, 0), "{r:?}");
    assert!(r.ahead > 0.004 && r.ahead < 1.0 / 144.0, "{r:?}");
    // Not measured, half a refresh: every copy-out ends past its slot.
    let r = flips(144.0, 36.0, false, slow);
    assert_eq!(r.late, r.shown, "{r:?}");
}

#[test]
fn copies_longer_than_a_lead_may_be_are_all_one_refresh_late() {
    // 4 ms at 240 Hz: the lead stops a margin short of a refresh, so every
    // frame flips a refresh after its slot: late, but evenly.
    let r = flips(240.0, 50.0, true, |random| random.uniform(0.0038, 0.0040));
    assert_eq!((r.late, r.early, r.most_late), (r.shown, 0, 1), "{r:?}");
    assert!((r.ahead - (1.0 / 240.0 - crate::pacing::lead::MARGIN)).abs() < 1e-12);
}

#[test]
fn with_vsync_the_queue_holds_the_game_to_the_measured_copy_out() {
    let mut p = Pacer::default();
    p.display(Some(REFRESH));
    p.shown(1.0, false);
    p.set_latency(1);
    p.set_interval(1);
    for _ in 0..crate::pacing::lead::FEWEST {
        p.copied(0.006);
    }
    assert_eq!(p.lead().slowest(), Some(0.006));
    let ahead = 0.006 + crate::pacing::lead::MARGIN;
    assert!((p.ahead() - ahead).abs() < 1e-12);
    // The first refresh whose copy-out, 7 ms ahead, has not begun: 1.01.
    let (Fate::CopyAt { copy_at, slot }, _) = p.present(1.0025) else {
        panic!("queued");
    };
    assert!((slot - 1.01).abs() < 1e-12, "{slot}");
    assert!((copy_at - (1.01 - ahead)).abs() < 1e-12, "{copy_at}");
    // Latency 1: the next present waits for that copy-out.
    assert!((p.free_at(1.0026) - copy_at).abs() < 1e-12);
    // One at 1.0035 cannot make 1.01, whose copy-out started at 1.003.
    let (Fate::CopyAt { slot, .. }, _) = p.present(1.0035) else {
        panic!("queued");
    };
    assert!((slot - 1.02).abs() < 1e-12, "{slot}");
}

#[test]
fn while_held_the_games_sleep_waits_a_batch_span_after_its_last_frame() {
    let (mut p, t) = pacing_3x();
    assert!(p.holds());
    assert!(!p.sleeps());
    assert_eq!(p.wake_at(t), t, "the first frame at once");
    assert!(p.sleeps());
    let next = p.wake_at(t + 0.001);
    assert!((next - (t + 3.0 / 144.0)).abs() < 1e-12, "{next}");
}

#[test]
fn a_reflex_cap_below_the_refresh_lengthens_the_sleep() {
    let (mut p, t) = pacing_3x();
    p.set_target(Some(48.0));
    p.wake_at(t);
    let next = p.wake_at(t);
    assert!((next - (t + 3.0 / 48.0)).abs() < 1e-12, "{next}");
}

#[test]
fn uncapped_or_hidden_the_games_sleep_never_waits() {
    let (mut p, t) = pacing_3x();
    p.set_mode(Mode::Uncapped);
    p.wake_at(t);
    assert_eq!(p.wake_at(t), t);
    let (mut p, t) = pacing_3x();
    for _ in 0..HIDDEN_AFTER {
        p.shown(0.0, true);
    }
    assert!(p.hidden());
    p.wake_at(t);
    assert_eq!(p.wake_at(t), t);
}

#[test]
fn a_pacer_passes_a_presents_hold_to_the_meter() {
    // As in the meter's test: place 1 of 4 (1.005) presented at 1.026
    // needs 35 ms unheld, 25 ms held 10 ms.
    let delay = |held: f64| {
        let mut p = Pacer::default();
        p.display(Some(0.01));
        p.set_ring(8);
        p.shown(0.5, false);
        p.content(1, 1.0);
        report(&mut p, 1, Some(0));
        p.present(1.0);
        p.content(2, 1.02);
        report(&mut p, 2, Some(3));
        p.held(held);
        p.present(1.026);
        p.meter().delay()
    };
    assert!((delay(0.0) - 0.035).abs() < 1e-9, "{}", delay(0.0));
    assert!((delay(0.01) - 0.025).abs() < 1e-9, "{}", delay(0.01));
}

/// A pacer on 100 Hz with batch 2 (3 generated) reported before the
/// marker that names it.
fn unnamed_pacer() -> Pacer {
    let mut p = Pacer::default();
    p.display(Some(0.01));
    p.set_ring(8);
    p.shown(0.5, false);
    p.content(1, 1.0);
    report(&mut p, 1, Some(0));
    p.present(1.0);
    p.content(2, 1.02);
    p.batch(2, Some(3));
    for _ in 1..3 {
        p.encoded();
    }
    p
}

#[test]
fn a_present_waits_for_its_batchs_name_in_short_looks() {
    let mut p = unnamed_pacer();
    assert!(p.awaits_name());
    let first = p.free_at(1.026);
    assert!((first - (1.026 + NAME_LOOK)).abs() < 1e-12, "{first}");
    // Asked again, the wait still runs from the first ask.
    let later = p.free_at(1.0359);
    assert!(
        (later - 1.036).abs() < 1e-12,
        "capped at a refresh: {later}"
    );
    // Named, it is paced and waits no more for a name.
    p.start(2, 2);
    assert!(!p.awaits_name());
    assert!(p.free_at(1.027) <= 1.027 + 1e-12);
}

/// Batch 2 named and presented up to its real frame, with batch 3
/// reported before that real frame: the generator reports a batch as it
/// encodes, while the one before is still being presented.
fn behind_a_presenting_batch() -> Pacer {
    let mut p = unnamed_pacer();
    p.start(2, 2);
    for _ in 0..3 {
        p.present(1.026);
    }
    p.content(3, 1.05);
    p.batch(3, Some(3));
    for _ in 1..3 {
        p.encoded();
    }
    p
}

#[test]
fn a_batch_reported_while_the_one_before_presents_awaits_its_name_after_that_real_frame() {
    let mut p = behind_a_presenting_batch();
    assert!(!p.awaits_name(), "the next present is batch 2's real frame");
    assert_eq!(p.meter().named_first(), None);
    p.present(1.027);
    assert!(p.awaits_name());
    assert_eq!(p.meter().named_first(), Some(false));
    p.start(3, 3);
    assert!(!p.awaits_name());
    assert_eq!(p.meter().named_first(), Some(true));
}

#[test]
fn a_batch_reported_behind_one_with_no_start_or_no_generation_waits_for_no_name() {
    // Start 0: no `PRESENT_START` was seen to name it. Count 0: frame
    // generation off, nothing to place by a name.
    for (start, count) in [(0, 3), (3, 0)] {
        let mut p = unnamed_pacer();
        p.start(2, 2);
        for _ in 0..3 {
            p.present(1.026);
        }
        p.content(3, 1.05);
        p.batch(start, Some(count));
        p.present(1.027);
        assert!(!p.awaits_name(), "{start} {count}");
        assert_eq!(p.meter().named_first(), None, "{start} {count}");
    }
}

#[test]
fn a_present_waits_for_its_name_a_refresh_past_its_ring_slot() {
    let mut p = behind_a_presenting_batch();
    p.present(1.027);
    let slot = p.free_at(1.028);
    assert!(slot > 1.028 + NAME_LOOK, "the ring is full: {slot}");
    let free = p.free_at(slot + 0.0099);
    assert!((free - (slot + 0.01)).abs() < 1e-12, "{slot} {free}");
}

#[test]
fn a_present_whose_name_never_comes_goes_on_after_a_refresh() {
    let mut p = unnamed_pacer();
    p.free_at(1.026);
    assert!(p.free_at(1.036) <= 1.036 + 1e-12);
    assert!(p.awaits_name(), "still unnamed: it passes through");
}

#[test]
fn the_next_batch_waits_its_own_refresh() {
    let mut p = unnamed_pacer();
    p.free_at(1.026);
    p.present(1.036);
    // Named late, after its first frame passed through: the batch after
    // it has a gap to divide.
    p.start(2, 2);
    for _ in 0..3 {
        p.present(1.037);
    }
    p.content(3, 1.05);
    p.batch(3, Some(3));
    assert!(p.awaits_name());
    let at = p.free_at(1.06);
    assert!((at - (1.06 + NAME_LOOK)).abs() < 1e-12, "{at}");
}

#[test]
fn uncapped_no_present_waits_for_a_name() {
    let mut p = unnamed_pacer();
    p.set_mode(Mode::Uncapped);
    assert!(!p.awaits_name());
    assert!(p.free_at(1.026) <= 1.026 + 1e-12);
}

/// Batch `frame` (3 generated) reported, its content `t`; named by its
/// marker before its first present when `named`, else after it.
fn batch_of_four(p: &mut Pacer, frame: u64, t: f64, named: bool) {
    p.content(frame, t);
    if named {
        p.start(frame, frame);
    }
    p.batch(frame, Some(3));
    for _ in 1..3 {
        p.encoded();
    }
    p.present(t + 0.006);
    if !named {
        p.start(frame, frame);
    }
    for _ in 0..3 {
        p.present(t + 0.007);
    }
}

#[test]
fn after_three_batches_named_late_presents_stop_waiting_for_names() {
    let mut p = unnamed_pacer();
    p.present(1.026);
    p.start(2, 2);
    for _ in 0..3 {
        p.present(1.027);
    }
    assert!(!p.names_lost(), "one batch named late");
    batch_of_four(&mut p, 3, 1.05, false);
    assert!(!p.names_lost(), "two");
    p.content(4, 1.08);
    p.batch(4, Some(3));
    for _ in 1..3 {
        p.encoded();
    }
    assert!(p.awaits_name(), "the third still waits");
    p.present(1.086);
    assert!(p.names_lost(), "three in a row");
    p.start(4, 4);
    for _ in 0..3 {
        p.present(1.087);
    }
    p.content(5, 1.11);
    p.batch(5, Some(3));
    for _ in 1..3 {
        p.encoded();
    }
    assert!(!p.awaits_name(), "no more waits");
    assert!(p.free_at(1.116) <= 1.116 + 1e-12);
}

#[test]
fn a_batch_named_by_its_first_present_turns_the_wait_back_on() {
    let mut p = unnamed_pacer();
    p.present(1.026);
    p.start(2, 2);
    for _ in 0..3 {
        p.present(1.027);
    }
    batch_of_four(&mut p, 3, 1.05, false);
    batch_of_four(&mut p, 4, 1.08, false);
    assert!(p.names_lost());
    batch_of_four(&mut p, 5, 1.11, true);
    assert!(!p.names_lost());
    p.content(6, 1.14);
    p.batch(6, Some(3));
    for _ in 1..3 {
        p.encoded();
    }
    assert!(p.awaits_name());
}

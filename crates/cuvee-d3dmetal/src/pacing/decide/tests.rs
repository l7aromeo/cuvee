use super::*;
use crate::pacing::handed::Handed;
use crate::pacing::meter::Lost;
use crate::pacing::sim::Random;

/// Reports real frame `frame`'s batch as the generator does: its first
/// encode, then one for each later generated frame; None ends
/// frame generation.
fn report(p: &mut Pacer, frame: u64, generated: Option<u32>) {
    // Start number `frame` presented frame `frame`: the batch names it.
    p.start(frame, frame);
    match generated {
        Some(generated) => p.batch(frame, frame, generated, READY),
        None => p.ended(),
    }
    for _ in 1..generated.unwrap_or(0) {
        p.encoded();
    }
}

/// What a present that shows the generated frame `index` of `batch` is told.
fn generated(batch: u64, index: u32) -> Option<Handed> {
    Some(Handed::Generated { batch, index })
}

/// What the presents of a 4x batch shown as it was made are told.
fn whole(batch: u64) -> [Option<Handed>; 4] {
    [
        generated(batch, 1),
        generated(batch, 2),
        generated(batch, 3),
        Some(Handed::Real { batch }),
    ]
}

const REFRESH: f64 = 0.01;
/// When a batch was reported, where no present is held: any time will do.
const READY: f64 = 0.0;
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

/// [`settle`] for a frame that waits behind no other: where the meter placed
/// it, it is copied out `ahead` seconds before its slot.
fn settled(decision: Decision, fifo: &mut Fifo, interval: u32, now: f64, ahead: f64) -> Fate {
    let copy_at = match decision.what {
        What::PresentAt(at) => copy_start(at, ahead),
        What::PassThrough | What::Dropped => f64::NAN,
    };
    settle(decision, copy_at, fifo, interval, now, ahead)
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
        settled(decision(What::PassThrough, true), &mut f, 0, 1.0, AHEAD),
        Fate::CopyNow
    );
    assert_eq!(
        settled(decision(What::PresentAt(1.05), true), &mut f, 0, 1.0, AHEAD),
        Fate::CopyAt {
            copy_at: 1.05 - AHEAD,
            slot: 1.05
        }
    );
    assert_eq!(f.queued(1.0), 0, "nothing queued without vsync");
}

#[test]
fn a_frame_the_meter_placed_is_copied_out_when_the_meter_says() {
    let mut f = active_fifo();
    let placed = decision(What::PresentAt(1.05), false);
    for interval in [0, 1] {
        assert_eq!(
            settle(placed, 1.038, &mut f, interval, 1.0, AHEAD),
            Fate::CopyAt {
                copy_at: 1.038,
                slot: 1.05
            }
        );
    }
}

#[test]
fn with_vsync_a_slot_the_meter_placed_counts_as_queued() {
    let mut f = active_fifo();
    settled(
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
    let fate = settled(decision(What::PassThrough, false), &mut f, 1, 1.003, AHEAD);
    // The first refresh whose copy-out, half a refresh before it, is
    // still ahead.
    let Fate::CopyAt { copy_at, slot } = fate else {
        panic!("{fate:?}");
    };
    assert!((slot - 1.01).abs() < 1e-12, "{slot}");
    assert!((copy_at - 1.005).abs() < 1e-12, "{copy_at}");
    // Interval 2: the next one two refreshes later.
    let Fate::CopyAt { slot, .. } =
        settled(decision(What::PassThrough, false), &mut f, 2, 1.003, AHEAD)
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
        settled(decision(What::PassThrough, true), &mut f, 1, 1.0, AHEAD),
        Fate::CopyNow
    );
}

#[test]
fn a_pacer_without_a_screen_places_copy_outs_by_60_hz() {
    let mut p = Pacer::default();
    p.set_interval(1);
    p.display(None);
    // Nothing is active without a screen: frames go now.
    p.shown(1.0, false, None);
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
    p.shown(1.0, false, None);
    let mut slots = Vec::new();
    let mut shown: Vec<f64> = Vec::new();
    for frame in 0..200u64 {
        let t = 1.0 + frame as f64 / 72.0;
        p.content(frame, t);
        while shown.first().is_some_and(|&s| s <= t) {
            p.shown(shown.remove(0), true, None);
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
    p.shown(1.0, false, None);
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
    p.shown(0.5, false, None);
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
        p.shown(0.5, false, None);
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

/// A fixed 144 Hz display.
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
    p.shown(1.0 - 0.5 * refresh, false, None);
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
                p.shown(on_screen.remove(0), true, None);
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

/// A pacer on 144 Hz with a few batches of `generated` frames paced, as
/// fast as the display shows them, and the content time of its last batch.
fn pacing(generated: u32) -> (Pacer, f64) {
    let batch = generated + 1;
    let mut p = Pacer::default();
    p.display(Some(HZ144));
    p.set_ring(batch as usize + 1);
    p.shown(1.0, false, None);
    let mut t = 1.0;
    for n in 0..4u64 {
        t += f64::from(batch) * HZ144;
        p.content(n, t);
        report(&mut p, n, Some(generated));
        for _ in 0..batch {
            p.present(t + GAME_WORK);
        }
    }
    (p, t)
}

/// [`pacing`] at 3x.
fn pacing_3x() -> (Pacer, f64) {
    pacing(2)
}

#[test]
fn a_covered_window_falls_back_to_pass_through() {
    // A covered window presents on (about 120 a second) with every
    // presentedTime 0: no slot is ever confirmed, so holding the game
    // would only stall it.
    let (mut p, mut t) = pacing_3x();
    for _ in 0..crate::pacing::decide::HIDDEN_AFTER {
        p.shown(0.0, true, None);
    }
    t += 1.0 / 48.0;
    p.content(9, t);
    report(&mut p, 9, Some(2));
    assert_eq!(p.present(t + GAME_WORK).0, Fate::CopyNow);
    assert_eq!(p.free_at(t + GAME_WORK), t + GAME_WORK, "never held");
    assert!(!p.holds());
    // Shown again: paced again.
    p.shown(t + 0.01, false, None);
    let (fate, _) = p.present(t + GAME_WORK);
    assert!(matches!(fate, Fate::CopyAt { .. }), "{fate:?}");
}

#[test]
fn a_window_that_looks_hidden_never_shows_a_frame_before_one_scheduled_earlier() {
    let (mut p, t) = pacing_3x();
    let now = t + GAME_WORK;
    let last = p.own_drawable_at(now);
    assert!(last > now, "frames still scheduled ahead");
    for _ in 0..crate::pacing::decide::HIDDEN_AFTER {
        p.shown(0.0, true, None);
    }
    p.content(9, t + 0.001);
    report(&mut p, 9, Some(2));
    let (fate, _) = p.present(now);
    let Fate::CopyAt { copy_at, .. } = fate else {
        panic!("shown at once, ahead of the frames scheduled before: {fate:?}");
    };
    assert!(copy_at > last, "{copy_at} after {last}");
}

#[test]
fn a_batch_that_cannot_be_paced_waits_for_a_slot_until_the_frames_paced_before_are_out() {
    // A batch whose named frame is older than the one before (a frame id
    // seen again) is not paced, so the game is not held for long; yet the
    // frames paced before it still wait in the ring.
    let (mut p, t) = pacing_3x();
    p.content(9, t - 0.1);
    report(&mut p, 9, Some(2));
    let now = t + GAME_WORK;
    p.present(now);
    assert!(!p.holds());
    let last = p.own_drawable_at(now);
    assert!(last > now + HZ144, "{} ms ahead", (last - now) * 1e3);
    assert_eq!(p.slot_deadline(now, now), last);
    // With none waiting, a refresh, as before.
    let later = last + 0.001;
    assert_eq!(p.slot_deadline(later, later), later + HZ144);
}

#[test]
fn the_wait_for_a_slot_is_bounded_however_far_ahead_frames_are_scheduled() {
    // A one-a-second frame cap schedules frames seconds ahead; a slot that
    // never frees (a GPU hang, a closed window) must not hold the game for
    // all of it.
    let (mut p, t) = pacing_3x();
    p.set_target(Some(1.0));
    for n in 4..8u64 {
        p.content(n, t + n as f64);
        report(&mut p, n, Some(2));
        for _ in 0..3 {
            p.present(t + GAME_WORK);
        }
    }
    let now = t + GAME_WORK;
    assert!(
        p.own_drawable_at(now) > now + SYNCED_WAIT,
        "scheduled far ahead"
    );
    assert_eq!(p.slot_deadline(now, now), now + SYNCED_WAIT);
}

#[test]
fn with_vsync_asked_the_wait_for_a_slot_is_the_synced_one() {
    let mut p = Pacer::default();
    p.display(Some(HZ144));
    p.set_interval(1);
    assert!(!p.holds());
    assert_eq!(p.slot_deadline(1.0, 1.0), 1.0 + SYNCED_WAIT);
    let mut free = Pacer::default();
    free.display(Some(HZ144));
    assert_eq!(free.slot_deadline(1.0, 1.0), 1.0 + HZ144);
}

#[test]
fn core_animations_own_drawable_waits_for_every_scheduled_copy_out() {
    let (mut p, t) = pacing_3x();
    let now = t + GAME_WORK;
    let at = p.own_drawable_at(now);
    assert!(at > now, "frames scheduled ahead: {at} {now}");
    // Once the last scheduled copy-out has begun, nothing is overtaken.
    assert_eq!(p.own_drawable_at(at + 1e-6), at + 1e-6);
    let mut idle = Pacer::default();
    assert_eq!(idle.own_drawable_at(now), now);
}

#[test]
fn a_few_unshown_frames_keep_pacing() {
    let (mut p, mut t) = pacing_3x();
    for _ in 1..crate::pacing::decide::HIDDEN_AFTER {
        p.shown(0.0, true, None);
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
    p.shown(0.0, false, None);
    p.shown(t + 0.01, false, None);
    assert!(p.holds(), "a shown frame brings pacing back");
}

#[test]
fn a_game_that_stops_frame_generation_leaves_pacing_within_a_batch() {
    // A menu or pause: the batches stop, the presents go on.
    let (mut p, t) = pacing_3x();
    assert!(p.holds());
    let later = t + 1.0;
    p.shown(later, false, None);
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
    // Once the frames paced before are copied out.
    let now = p.own_drawable_at(t + 0.024) + GAME_WORK;
    assert_eq!(p.present(now).0, Fate::CopyNow);
    // With vsync asked too, the queue does not take it either.
    p.set_interval(1);
    assert_eq!(p.present(now + 0.001).0, Fate::CopyNow);
    assert_eq!(p.free_at(now + 0.001), now + 0.001);
}

#[test]
fn the_pacing_mode_comes_from_its_setting() {
    use Mode::{Paced, Uncapped};
    for settings in [Paced, Uncapped] {
        let mode = |value| Mode::from_setting(value, settings);
        assert_eq!(mode(None), Some(settings), "what the settings pick");
        assert_eq!(mode(Some("paced")), Some(Paced));
        assert_eq!(mode(Some("uncapped")), Some(Uncapped));
        assert_eq!(mode(Some("vsync")), None, "unknown: refused");
    }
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
    p.shown(1.0, false, None);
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
        p.shown(0.0, true, None);
    }
    p.content(9, t + 0.02);
    report(&mut p, 9, Some(2));
    // Once the frames paced before are copied out.
    let now = p.own_drawable_at(t + 0.024) + GAME_WORK;
    let places: Vec<(u32, bool)> = (0..3)
        .map(|_| {
            let (fate, d) = p.present(now);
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
    p.shown(1.0, false, None);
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
                p.shown(shown.remove(0), true, None);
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

/// A stretch of a game's run: how many real frames, how many generated
/// before each (0: frame generation off, no batch reported), the game's
/// present interval, and the real frames a second it would make.
#[derive(Clone, Copy)]
struct Stretch {
    frames: usize,
    generated: u32,
    interval: u32,
    rate: f64,
}

/// A frame presented at `at`, handed to Core Animation at `copied`, for the
/// refresh at `slot` when it was scheduled.
#[derive(Clone, Copy, Debug)]
struct Went {
    at: f64,
    copied: f64,
    slot: Option<f64>,
}

/// The presents of a game going through `stretches` on 144 Hz, one list a
/// stretch. Each waits until `free_at` and for one of the ring's slots,
/// `slots` of them; the display shows each at its refresh.
fn went_through(stretches: &[Stretch], slots: usize) -> Vec<Vec<Went>> {
    let mut p = Pacer::default();
    p.display(Some(HZ144));
    p.set_ring(slots);
    p.set_latency(3);
    p.shown(1.0, false, None);
    let (mut now, mut started, mut frame): (f64, f64, u64) = (1.0, 0.0, 0);
    let mut in_ring: Vec<f64> = Vec::new();
    let mut on_screen: Vec<(f64, bool)> = Vec::new();
    stretches
        .iter()
        .map(|s| {
            p.set_interval(s.interval);
            let mut went = Vec::new();
            for _ in 0..s.frames {
                frame += 1;
                started = now.max(started + 1.0 / s.rate);
                now = started + 0.0005;
                p.content(frame, started);
                if s.generated > 0 {
                    report(&mut p, frame, Some(s.generated));
                }
                for _ in 0..=s.generated {
                    now = now.max(p.free_at(now));
                    in_ring.retain(|&copied| copied > now);
                    if in_ring.len() >= slots {
                        in_ring.sort_by(f64::total_cmp);
                        now = in_ring.remove(0);
                    }
                    on_screen.retain(|&(shown, scheduled)| {
                        if shown <= now {
                            p.shown(shown, scheduled, None);
                        }
                        shown > now
                    });
                    let (copied, slot) = match p.present(now).0 {
                        Fate::CopyAt { copy_at, slot } => (copy_at.max(now), Some(slot)),
                        Fate::CopyNow => (now, None),
                        Fate::Drop => panic!("dropped"),
                    };
                    in_ring.push(copied);
                    let vblank = 1.0 + ((copied - 1.0) / HZ144).ceil() * HZ144;
                    on_screen.push((slot.unwrap_or(vblank), slot.is_some()));
                    let at = now;
                    went.push(Went { at, copied, slot });
                    now += 0.0001;
                }
            }
            went
        })
        .collect()
}

/// The first frame handed over before the one ahead of it, or scheduled for
/// no later refresh, and that one.
fn overtaking(went: &[Vec<Went>]) -> Option<(Went, Went)> {
    let all: Vec<Went> = went.iter().flatten().copied().collect();
    all.windows(2)
        .map(|w| (w[0], w[1]))
        .find(|(a, b)| b.copied < a.copied || a.slot.zip(b.slot).is_some_and(|(a, b)| b <= a))
}

/// The longest a frame waited from its present until its refresh, or until
/// its copy-out where it was not scheduled, in refreshes.
fn longest_wait(went: &[Went]) -> f64 {
    let wait = |w: &Went| (w.slot.unwrap_or(w.copied) - w.at) / HZ144;
    went.iter().map(wait).fold(0.0, f64::max)
}

/// The wait of a frame presented as the copy-out of the one before it
/// starts, half a refresh before that one's refresh, in refreshes.
const ONE_BEHIND: f64 = 1.5;

/// A game as fast as its vsync's queue lets it be.
const VSYNCED: Stretch = Stretch {
    frames: 60,
    generated: 0,
    interval: 1,
    rate: 300.0,
};

#[test]
fn frames_generated_behind_a_vsynced_games_queue_never_go_before_it() {
    // Frame generation comes on with the game's last frames still queued,
    // its vsync left on or turned off with it.
    for (generated, interval) in [(1, 0), (1, 1), (3, 0), (3, 1)] {
        let on = Stretch {
            frames: 40,
            generated,
            interval,
            rate: 60.0,
        };
        let went = went_through(&[VSYNCED, on], 6);
        let wrong = overtaking(&went);
        assert!(wrong.is_none(), "{generated} {interval}: {wrong:?}");
        // And they are paced soon after.
        let mut settled = went[1].iter().skip(3 * (generated as usize + 1));
        assert!(settled.all(|w| w.slot.is_some()), "{went:?}");
    }
}

#[test]
fn a_game_that_turns_vsync_off_has_no_frame_overtake_the_queue() {
    let off = Stretch {
        interval: 0,
        ..VSYNCED
    };
    let went = went_through(&[VSYNCED, off], 6);
    let wrong = overtaking(&went);
    assert!(wrong.is_none(), "{wrong:?}");
    // Nor is it left behind by it: only its first frame waits for the queue.
    let longest = longest_wait(&went[1][1..]);
    assert!(longest <= ONE_BEHIND + 1e-6, "{longest:.2}");
}

#[test]
fn a_batch_that_passes_through_is_not_held_for_the_frames_before_it() {
    // Frame 4 began before frame 3 by its marker, so its batch has no time
    // to be paced by. Its frames go behind those of frame 3's, but the game
    // keeps its lead: frame generation goes on, and the next batch needs it.
    let mut p = Pacer::default();
    p.display(Some(REFRESH));
    p.set_ring(6);
    p.shown(1.0, false, None);
    for (frame, began) in [(1, 1.02), (2, 1.06), (3, 1.10)] {
        p.content(frame, began);
        report(&mut p, frame, Some(3));
        for _ in 0..4 {
            p.present(began + 0.02);
        }
    }
    let last = p.meter().last().expect("placed");
    let now = 1.13;
    p.content(4, 1.09);
    report(&mut p, 4, Some(3));
    assert!(!p.meter().pacing());
    assert_eq!(p.free_at(now), now);
    let (Fate::CopyAt { slot, .. }, _) = p.present(now) else {
        panic!("behind the frames scheduled");
    };
    assert!((slot - last - REFRESH).abs() < 1e-9, "{last} {slot}");
}

#[test]
fn a_fast_game_is_not_left_a_ring_behind_when_frame_generation_ends() {
    // At 300 frames a second each frame came before the display had shown
    // the one before: all behind each other, the ring full, 6 refreshes
    // from present to screen for as long as the game stayed that fast.
    for generated in [1, 3] {
        let on = Stretch {
            frames: 60,
            generated,
            interval: 0,
            rate: 60.0,
        };
        let off = Stretch {
            frames: 600,
            generated: 0,
            interval: 0,
            rate: 300.0,
        };
        let went = went_through(&[on, off], 6);
        let wrong = overtaking(&went);
        assert!(wrong.is_none(), "{generated}: {wrong:?}");
        // Its first two frames find those of frame generation scheduled.
        let longest = longest_wait(&went[1][2..]);
        assert!(longest <= ONE_BEHIND + 1e-6, "{longest:.2}");
    }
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
    p.shown(1.0, false, None);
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
                    p.shown(shown, true, None);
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
    p.shown(1.0, false, None);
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
fn after_a_frame_a_stall_held_up_the_next_begins_a_batch_later() {
    let (mut p, t) = pacing_3x();
    p.wake_at(t);
    let stalled = p.wake_at(t) + 5.25 / 144.0;
    p.content(9, stalled);
    let next = p.wake_at(stalled);
    assert!((next - (stalled + 2.75 / 144.0)).abs() < 1e-12, "{next}");
}

/// A refill's extra frame shares a refresh with the frame before it. Were
/// the game held a refresh longer for it, its next frame would come a
/// refresh late, leave a slot empty and use up the spare the refill had
/// just queued, and every refill would ask for the next.
#[test]
fn a_refilled_batch_holds_the_game_for_its_own_frames_alone() {
    let (mut p, t) = pacing_3x();
    p.content(9, t + 1.0 / 48.0);
    report(&mut p, 9, Some(2));
    assert!(p.asked(Ask::Refill));
    assert!(p.meter().refilled());
    assert_eq!(p.meter().generated(), 3, "the extra frame is counted");
    p.wake_at(t);
    let next = p.wake_at(t);
    assert!((next - (t + 3.0 / 144.0)).abs() < 1e-12, "{next}");
}

/// Were the extra frame counted, the trace would say twice at every refill
/// that pacing changed.
#[test]
fn a_refill_changes_nothing_of_what_is_said() {
    let (mut p, t) = pacing_3x();
    let before = p.said();
    p.content(9, t + 1.0 / 48.0);
    report(&mut p, 9, Some(2));
    assert!(p.asked(Ask::Refill));
    assert!(p.meter().refilled());
    assert_eq!(p.said(), before);
}

#[test]
fn what_is_said_names_the_frames_held_for_or_why_none_are() {
    let (held, t) = pacing_3x();
    let said = |change: &dyn Fn(&mut Pacer)| {
        let mut p = held.clone();
        change(&mut p);
        p.said().to_string()
    };
    let holds =
        "pacing holds the game: 2 generated frames per real frame, each on a refresh of its own";
    assert_eq!(
        said(&|_| {}),
        format!("{holds}; no Reflex sleep: holding at present")
    );
    assert_eq!(
        said(&|p| {
            p.wake_at(t);
        }),
        format!("{holds}; held in Reflex's sleep")
    );
    let passes = |why: &str| format!("pacing passes frames through: {why}");
    assert_eq!(
        Pacer::default().said().to_string(),
        passes("no frame generation batch yet")
    );
    assert_eq!(said(&|p| p.set_mode(Mode::Uncapped)), passes("uncapped"));
    assert_eq!(
        said(&|p| p.display(None)),
        passes("the screen's refresh rate is not known")
    );
    assert_eq!(
        said(&|p| {
            for _ in 0..HIDDEN_AFTER {
                p.shown(0.0, true, None);
            }
        }),
        passes("the window shows nothing")
    );
    // A real frame older than the one before: not paced, by none of these.
    assert_eq!(
        said(&|p| {
            p.content(9, t - 0.1);
            report(p, 9, Some(2));
            p.present(t + GAME_WORK);
        }),
        passes("the batches are not steady yet")
    );
}

#[test]
fn a_reflex_cap_below_the_refresh_lengthens_the_sleep() {
    let (mut p, t) = pacing_3x();
    p.set_target(Some(48.0));
    p.wake_at(t);
    let next = p.wake_at(t);
    assert!((next - (t + 3.0 / 48.0)).abs() < 1e-12, "{next}");
}

/// How many refreshes later than before one late frame the frames of a
/// capped game are shown 20 frames after it: 2x on 100 Hz, 50 frames a
/// second, the late one by 20 ms.
fn later_under_a_cap(sleeps: bool) -> f64 {
    let mut p = Pacer::default();
    p.display(Some(0.01));
    p.set_ring(3);
    p.shown(0.5, false, None);
    p.set_target(Some(50.0));
    if sleeps {
        p.wake_at(1.0);
    }
    let after: Vec<f64> = (0..40)
        .map(|n| {
            let t = 1.0 + 0.04 * n as f64;
            p.shown(t, true, None);
            p.content(n, t);
            report(&mut p, n, Some(1));
            let late = if n == 20 { 0.02 } else { 0.0 };
            p.present(t + 0.005 + late);
            p.present(t + 0.005 + late);
            p.placed_last().map_or(f64::NAN, |(at, _)| at - t)
        })
        .collect();
    ((after[39] - after[19]) / 0.01).round()
}

/// Held in `Sleep`, the game begins the frames after the late one on time.
/// Held at its presents alone it has only the times they are given to keep
/// its pace by.
#[test]
fn a_capped_game_makes_up_for_a_late_frame_where_it_sleeps() {
    assert_eq!(later_under_a_cap(true), 0.0);
    assert_eq!(later_under_a_cap(false), 2.0);
}

#[test]
fn uncapped_or_hidden_the_games_sleep_never_waits() {
    let (mut p, t) = pacing_3x();
    p.set_mode(Mode::Uncapped);
    p.wake_at(t);
    assert_eq!(p.wake_at(t), t);
    let (mut p, t) = pacing_3x();
    for _ in 0..HIDDEN_AFTER {
        p.shown(0.0, true, None);
    }
    assert!(p.hidden());
    p.wake_at(t);
    assert_eq!(p.wake_at(t), t);
}

#[test]
fn a_pacer_passes_a_presents_hold_to_the_meter() {
    // As in the meter's test: place 1 of 4 (1.005) presented at 1.026
    // needs 26 ms unheld, 16 ms held 10 ms.
    let delay = |held: f64| {
        let mut p = Pacer::default();
        p.display(Some(0.01));
        p.set_ring(8);
        p.shown(0.5, false, None);
        p.content(1, 1.0);
        report(&mut p, 1, Some(0));
        p.present(1.0);
        p.content(2, 1.02);
        report(&mut p, 2, Some(3));
        p.held(1.026 - held, 1.026);
        p.present(1.026);
        p.meter().delay()
    };
    assert!((delay(0.0) - 0.026).abs() < 1e-9, "{}", delay(0.0));
    assert!((delay(0.01) - 0.016).abs() < 1e-9, "{}", delay(0.01));
}

/// A pacer on 100 Hz with batch 2 (3 generated) reported before the
/// marker that names it.
fn unnamed_pacer() -> Pacer {
    let mut p = Pacer::default();
    p.display(Some(0.01));
    p.set_ring(8);
    p.shown(0.5, false, None);
    p.content(1, 1.0);
    report(&mut p, 1, Some(0));
    p.present(1.0);
    p.content(2, 1.02);
    p.batch(2, 2, 3, READY);
    for _ in 1..3 {
        p.encoded();
    }
    p
}

#[test]
fn no_present_waits_for_its_batchs_name() {
    let mut p = unnamed_pacer();
    assert!(p.free_at(1.026) <= 1.026 + 1e-12);
}

/// Batch `frame` (3 generated) reported, its content `t`, named by its
/// marker after its first present, as a game held close to the display
/// sends it: the slots of its four presents, None for one passed through.
fn named_after_its_first(p: &mut Pacer, frame: u64, t: f64) -> Vec<Option<f64>> {
    p.content(frame, t);
    p.batch(frame, frame, 3, READY);
    for _ in 1..3 {
        p.encoded();
    }
    let mut slots = Vec::new();
    for k in 0..4 {
        if k == 1 {
            p.start(frame, frame);
        }
        let (fate, _) = p.present(t + 0.006 + 0.001 * f64::from(k));
        slots.push(match fate {
            Fate::CopyAt { slot, .. } => Some(slot),
            Fate::CopyNow | Fate::Drop => None,
        });
    }
    slots
}

/// Every batch named after its first present, from the second on (the
/// first has no gap to estimate by): each present is paced, on a refresh
/// of its own after the one before.
#[test]
fn batches_named_after_their_first_present_are_paced_in_order() {
    let mut p = unnamed_pacer();
    p.present(1.026);
    p.start(2, 2);
    for _ in 0..3 {
        p.present(1.027);
    }
    let mut last = 0.0;
    for (k, frame) in (3..40).enumerate() {
        let t = 1.05 + 0.04 * k as f64;
        p.shown(t, true, None);
        for slot in named_after_its_first(&mut p, frame, t) {
            let slot = slot.unwrap_or_else(|| panic!("batch {frame} passed a present through"));
            assert!(slot > last, "batch {frame}: {slot} after {last}");
            last = slot;
        }
    }
}

/// Refreshes Core Animation itself takes from a present to the screen: a
/// drawable presented before a vblank is shown at the one after (copy to
/// shown 8.6 ms at 144 Hz with nothing queued, in traced runs).
const CA_REFRESHES: usize = 1;
/// Core Animation's drawables per layer: `nextDrawable` waits while as many
/// frames are still to be shown. A window's frame on screen has been
/// composited, and its drawable is free (six traced runs: no wait behind
/// two frames, up to a refresh behind three).
const CA_POOL: usize = 3;
/// Real frames in [`queued`]'s run: 16.7 s at 36 a second.
const QUEUED_FRAMES: u64 = 600;

/// What [`queued`]'s presenter hears of a frame.
enum Heard {
    /// Its copy-out took this long.
    Copied(f64),
    /// It was shown, placed at this slot, its copy-out ended then.
    Shown { slot: f64, ready: f64 },
}

/// What became of a paced run shown through Core Animation's queue.
#[derive(Debug, Default)]
struct Queued {
    /// Frames counted, by refreshes from their slot to the screen.
    late: Vec<usize>,
    /// Counted frames shown more than one refresh after the one before:
    /// repeats.
    repeats: usize,
    /// Counted frames shown at the first refresh their copy-out could make:
    /// Core Animation had no other frame queued.
    alone: usize,
    /// Counted frames' present to screen, in seconds.
    delay: Vec<f64>,
    /// Counted real frames' start to screen, in seconds.
    lag: Vec<f64>,
    /// When each of those was shown, in seconds from the start.
    lag_at: Vec<f64>,
    /// The refreshes pacing went by, each with when it began to, in seconds
    /// from the start.
    paced_by: Vec<(f64, f64)>,
    /// Batches drained.
    drains: u64,
    /// Batches refilled.
    refills: u64,
    /// Refreshes the game's clock was moved later and earlier.
    clock: (u64, u64),
    /// Refreshes from the end of the last stall to each drained batch's
    /// dropped present.
    after_stall: Vec<usize>,
    /// Refreshes from a slot to the screen the drain took as Core
    /// Animation's own, at the end.
    floor: u32,
    /// The meter's steady delay L at each counted real frame, in seconds.
    l: Vec<f64>,
    /// When each counted repeat was shown, in seconds from the start.
    repeat_at: Vec<f64>,
    /// Seconds the drain's next probe waits, at the end.
    probe_wait: f64,
}

impl Queued {
    /// The `q` quantile of present to screen, in seconds.
    fn delay_at(&self, q: f64) -> f64 {
        quantile(&self.delay, q)
    }

    /// The `q` quantile of a real frame's start to screen, in seconds.
    fn lag_at(&self, q: f64) -> f64 {
        quantile(&self.lag, q)
    }
}

fn quantile(times: &[f64], q: f64) -> f64 {
    let mut times = times.to_vec();
    times.sort_by(f64::total_cmp);
    times[((times.len() - 1) as f64 * q) as usize]
}

/// A game at 36 real frames a second, 4x on 144 Hz, its copy-outs shown
/// through Core Animation's queue of [`CA_POOL`] drawables, the display
/// flipping nothing for `stall` refreshes every `every` (a window server
/// hitch, about every 1.08 s in some traced runs). The pacer is told each
/// frame was shown `told_late` refreshes later than it was (a Mac whose
/// Core Animation reports later than here). Every `miss_every`th real
/// frame comes a refresh late (0: none; [`Game::late`]), leaving a slot of
/// the schedule empty. With a `drain` spacing, the generator drains the
/// batches the pacer asks for, as the shim does.
fn queued(
    stall: usize,
    every: usize,
    told_late: usize,
    drain: Option<(Depth, Spacing)>,
    miss_every: u64,
) -> Queued {
    queued_game(stall, every, told_late, drain, miss_every, KEEPS_PACE)
}

/// How [`queued_game`]'s game makes its frames.
#[derive(Clone, Copy)]
struct Game {
    /// Generated frames before each real one: 36 real frames a second at 3,
    /// 72 at 1.
    generated: u32,
    /// Its first frames made at once, as by a game held only at its
    /// presents, or before it first sleeps: it then runs that far ahead of
    /// the display, and the schedule places its frames behind their
    /// content.
    ahead: u64,
    /// Real frames in the run.
    frames: u64,
    /// Real frames it makes a second by itself.
    rate: f64,
    /// Whether it makes its frames faster than the display shows them and
    /// is held in Reflex's `Sleep` before each, as Streamline's games are;
    /// else it keeps `rate`.
    sleeps: bool,
    /// How long a frame takes it from its begin to its presents, in
    /// seconds, a quarter more or less from one to the next.
    work: f64,
    /// The most a frame begins off the time it keeps, in seconds, either
    /// way.
    jitter: f64,
    /// How late its late frames begin, in refreshes.
    late: f64,
}

/// [`queued`]'s game: 4x, 36 a second by itself, none ahead.
const KEEPS_PACE: Game = Game {
    generated: 3,
    ahead: 0,
    frames: QUEUED_FRAMES,
    rate: 36.0,
    sleeps: false,
    work: 0.0,
    jitter: 0.0,
    late: 1.0,
};

/// [`queued`], with a game that `sleeps`.
fn queued_as(
    stall: usize,
    every: usize,
    told_late: usize,
    drain: Option<(Depth, Spacing)>,
    miss_every: u64,
    sleeps: bool,
) -> Queued {
    let game = Game {
        sleeps,
        ..KEEPS_PACE
    };
    queued_game(stall, every, told_late, drain, miss_every, game)
}

/// [`queued`] for `frames` real frames, with the game's first `ahead` made
/// at once.
fn queued_ahead(
    stall: usize,
    every: usize,
    told_late: usize,
    drain: Option<(Depth, Spacing)>,
    miss_every: u64,
    ahead: u64,
    frames: u64,
) -> Queued {
    let game = Game {
        ahead,
        frames,
        ..KEEPS_PACE
    };
    queued_game(stall, every, told_late, drain, miss_every, game)
}

/// [`queued`], its game as `game` says.
fn queued_game(
    stall: usize,
    every: usize,
    told_late: usize,
    drain: Option<(Depth, Spacing)>,
    miss_every: u64,
    game: Game,
) -> Queued {
    queued_on(&|_| false, stall, every, told_late, drain, miss_every, game)
}

/// [`queued_game`] on a screen that shows no new frame at the refreshes it
/// `leaves_out`, counted from the start.
fn queued_on(
    leaves_out: &dyn Fn(usize) -> bool,
    stall: usize,
    every: usize,
    told_late: usize,
    drain: Option<(Depth, Spacing)>,
    miss_every: u64,
    game: Game,
) -> Queued {
    let hz = 144.0;
    let refresh = 1.0 / hz;
    let index = |t: f64| ((t - 1.0) / refresh - 1e-9).ceil().max(0.0) as usize;
    let at = |k: usize| 1.0 + k as f64 * refresh;
    let stalled = |k: usize| (every > 0 && k % every < stall) || leaves_out(k);
    let mut p = Pacer::default();
    let batch = game.generated + 1;
    // Frames presented and not yet copied out.
    let ring = batch as usize + 1;
    p.display(Some(refresh));
    p.set_ring(ring);
    p.set_latency(batch);
    p.shown(1.0, false, None);
    let (depth, spacing) = drain.unwrap_or_default();
    p.set_drain_depth(depth);
    p.set_drain_spacing(spacing);
    // Shown times, in order: copy j's drawable is free again once it is on
    // screen.
    let mut shown: Vec<f64> = Vec::new();
    // What the presenter hears and when, delivered in order.
    let mut later: Vec<(f64, Heard)> = Vec::new();
    // The shim's flag: what a pacer asked of the next batch.
    let mut asked = Ask::Nothing;
    let mut presenter_free: f64 = 1.0;
    let mut copying: Vec<f64> = Vec::new();
    let mut r = Queued::default();
    let mut now: f64 = 1.0;
    // What the game's own late frames come to so far.
    let mut missed = 0.0;
    let mut random = Random::new(1);
    for frame in 0..game.frames {
        let misses = miss_every > 0 && frame % miss_every == miss_every - 1;
        let late = if misses { game.late * refresh } else { 0.0 };
        if !game.sleeps {
            missed += late;
            now = now.max(1.0 + frame.saturating_sub(game.ahead) as f64 / game.rate + missed);
        } else if frame >= game.ahead {
            now = p.wake_at(now) + late;
        }
        now += random.uniform(0.0, 2.0 * game.jitter);
        let began = now;
        if frame >= SETTLED {
            r.l.push(p.meter().delay());
        }
        p.content(frame, now);
        report(&mut p, frame, Some(game.generated));
        if game.work > 0.0 {
            now += game.work * random.uniform(0.75, 1.25);
        }
        // The generator makes the batches past 2x alone.
        let ask = if drainable(game.generated) {
            std::mem::take(&mut asked)
        } else {
            Ask::Nothing
        };
        let taken = ask != Ask::Nothing && p.asked(ask);
        // A refilled batch's extra frame: encoded with its last generated
        // frame, presented after it.
        let refilled = taken && ask == Ask::Refill;
        if refilled {
            p.encoded();
        }
        let presents = batch + u32::from(refilled);
        for place in 0..presents {
            // The extra frame is Cuvee's own, presented right after the one
            // before it from a slot kept for it: it waits for nothing.
            let extra = refilled && place == game.generated;
            if !extra {
                now += 0.0005;
                let asked = now;
                now = now.max(p.free_at(now));
                // The ring: a present waits for a slot while all are still
                // to be copied out.
                copying.retain(|&end| end > now);
                if copying.len() >= ring {
                    copying.sort_by(f64::total_cmp);
                    now = now.max(copying[copying.len() - ring]);
                    copying.retain(|&end| end > now);
                }
                p.held(asked, now);
            }
            later.sort_by(|a, b| a.0.total_cmp(&b.0));
            while later.first().is_some_and(|e| e.0 <= now) {
                match later.remove(0) {
                    (_, Heard::Copied(took)) => p.copied(took),
                    (seen, Heard::Shown { slot, ready }) => {
                        p.shown(seen, true, Some(ready));
                        p.reached(slot, seen);
                        let by = p.meter().refresh();
                        if r.paced_by.last().is_none_or(|&(_, last)| last != by) {
                            r.paced_by.push((seen - 1.0, by));
                        }
                        if let Some(ask) = p.drain_signal() {
                            asked = if drain.is_some() { ask } else { Ask::Nothing };
                        }
                    }
                }
            }
            let (fate, _) = p.present(now);
            if let Some(ask) = p.drain_signal() {
                asked = if drain.is_some() { ask } else { Ask::Nothing };
            }
            if fate == Fate::Drop && every > 0 {
                let k = index(now);
                let end = k - k % every + stall;
                r.after_stall.push(k.saturating_sub(end));
            }
            let Fate::CopyAt { copy_at, slot } = fate else {
                continue;
            };
            let mut start = copy_at.max(now).max(presenter_free);
            let j = shown.len();
            if j >= CA_POOL {
                start = start.max(shown[j - CA_POOL]);
            }
            let took = 0.0004;
            let end = start + took;
            presenter_free = end;
            if !extra {
                copying.push(end);
            }
            let first = index(end) + CA_REFRESHES;
            let mut k = first;
            if let Some(&last) = shown.last() {
                k = k.max(index(last) + 1);
            }
            while stalled(k) {
                k += 1;
            }
            let seen = at(k);
            if frame >= SETTLED {
                if shown
                    .last()
                    .is_some_and(|&last| seen - last > 1.5 * refresh)
                {
                    r.repeats += 1;
                    r.repeat_at.push(seen - 1.0);
                }
                r.alone += usize::from(k == first);
                r.delay.push(seen - now);
                if place == presents - 1 {
                    r.lag.push(seen - began);
                    r.lag_at.push(seen - 1.0);
                }
                let off = ((seen - slot) / refresh).round().max(0.0) as usize;
                if r.late.len() <= off {
                    r.late.resize(off + 1, 0);
                }
                r.late[off] += 1;
            }
            shown.push(seen);
            later.push((end, Heard::Copied(took)));
            let told = seen + told_late as f64 * refresh;
            later.push((told, Heard::Shown { slot, ready: end }));
        }
    }
    r.drains = p.drain().drains();
    r.refills = p.drain().refills();
    r.clock = (p.drain().later(), p.drain().earlier());
    r.floor = p.drain().floor();
    r.probe_wait = p.drain().probe_wait();
    r
}

/// Drains to Core Animation alone, in a row and spaced.
const FULL: Option<(Depth, Spacing)> = Some((Depth::Full, Spacing::InARow));
const FULL_SPACED: Option<(Depth, Spacing)> = Some((Depth::Full, Spacing::Spaced));
/// The default: the spare kept and refilled, drains in a row.
const SPARE: Option<(Depth, Spacing)> = Some((Depth::Spare, Spacing::InARow));

/// As in some traced runs: a stall of 2 refreshes about every 1.08 s.
const STALL: usize = 2;
const STALL_EVERY: usize = 155;

#[test]
fn without_stalls_the_drain_changes_nothing() {
    let (plain, drained) = (queued(0, 0, 0, None, 0), queued(0, 0, 0, FULL, 0));
    assert_eq!(drained.drains, 0);
    assert_eq!(drained.repeats, 0);
    assert_eq!(drained.late, plain.late);
    assert_eq!(drained.delay, plain.delay);
}

/// The share of frames, in percent, a drained run shows at its depth
/// where a stall of [`STALL`] refreshes comes every [`STALL_EVERY`]: the
/// rest wait for a steady reading (32 of every 155 refreshes) and for the
/// stall's drains to land.
const MOSTLY: usize = 65;

#[test]
fn after_each_stall_the_drain_brings_frames_back_to_core_animations_refresh() {
    let plain = queued(STALL, STALL_EVERY, 0, None, 0);
    let drained = queued(STALL, STALL_EVERY, 0, FULL, 0);
    // Each stall repeats a frame for every refresh it holds; the drain adds
    // none.
    assert_eq!(drained.repeats, plain.repeats);
    assert!(plain.repeats > 0);
    // A drain for each refresh a stall put the display behind.
    let stalls = plain.repeats as u64;
    assert!(
        drained.drains >= stalls && drained.drains <= stalls * STALL as u64 + 1,
        "{drained:?}"
    );
    // Most frames at Core Animation's own refresh: the rest are a stall's,
    // until its drains have landed (a round starts once a steady reading
    // of frames has been shown after the stall, and each drain waits for
    // the one before to be seen, about 6 refreshes).
    let counted: usize = drained.late.iter().sum();
    assert!(
        drained.late[CA_REFRESHES] * 100 > counted * MOSTLY,
        "{:?}",
        drained.late
    );
    assert!(plain.late[CA_REFRESHES] * 2 < counted, "{:?}", plain.late);
    // Present to screen at least two refreshes shorter.
    let refresh = 1.0 / 144.0;
    assert!(
        drained.delay_at(0.5) + 2.0 * refresh < plain.delay_at(0.5),
        "{} vs {}",
        drained.delay_at(0.5),
        plain.delay_at(0.5)
    );
    assert_eq!(drained.floor, crate::pacing::drain::FLOOR);
}

/// A stall of one refresh every 4.9 s: 12 a minute, as traced runs have.
const SELDOM: usize = 700;

/// The least share of frames, in percent, a run with a stall every
/// [`SELDOM`] shows at its depth: the rest wait for a steady reading (32 of
/// every 700 refreshes) and for the stall's drain to land.
const NEARLY_ALL: usize = 90;

/// A game whose frames begin up to a millisecond either side of the time
/// they keep, its content times near a refresh's edge: slots are left empty
/// and shared in turn. The drain works for the stalls alone.
#[test]
fn a_game_that_jitters_across_a_refreshs_edge_is_drained_for_its_stalls_alone() {
    let game = Game {
        jitter: 0.001,
        frames: 4 * QUEUED_FRAMES,
        ..KEEPS_PACE
    };
    let r = queued_game(1, SELDOM, 0, SPARE, 0, game);
    // Each stall repeats one frame, and one drain follows it.
    assert!(r.repeats > 10, "{r:?}");
    assert_eq!(r.drains, r.repeats as u64, "{:?}", r.late);
    // The spare is filled once, at the start.
    assert_eq!(r.refills, 1, "{:?}", r.late);
    let counted: usize = r.late.iter().sum();
    assert!(
        r.late[CA_REFRESHES + 1] * 100 > counted * NEARLY_ALL,
        "{:?}",
        r.late
    );
}

/// The most frames, in percent, that find no other frame in Core Animation's
/// queue while a spare is kept: those before the spare is first there.
const SELDOM_ALONE: usize = 1;

/// A game held in `Sleep`, two of its frames due at one refresh now and then:
/// the later one and those after it go a refresh on, which the drain counts as
/// the spare. They wait in Core Animation's queue, not in the ring, so Core
/// Animation has a frame ready at every refresh.
#[test]
fn the_spare_waits_in_core_animations_queue_when_frames_share_a_refresh() {
    for generated in [1, 2] {
        let game = Game {
            generated,
            sleeps: true,
            jitter: 0.0005,
            frames: 4 * QUEUED_FRAMES,
            ..KEEPS_PACE
        };
        let r = queued_game(0, 0, 0, SPARE, 0, game);
        let counted: usize = r.late.iter().sum();
        assert!(r.alone * 100 < counted * SELDOM_ALONE, "{r:?}");
    }
}

/// Real frames in two minutes at 36 a second.
const TWO_MINUTES: u64 = 120 * 36;
/// Repeats the probes may add in the first minute, where Core Animation
/// truly reports a refresh later: the rise that learns it and the failed
/// probes after waits of 1, 2, 4, 8 and 16 s, [`MISSES`] each.
const FIRST_MINUTE_PROBES: u32 = 6;
/// Failed probes a minute once the wait is at its most, 32 s.
const LATER_MINUTE_PROBES: u32 = 2;

/// Repeats shown in the minute from `from` seconds.
fn in_minute(r: &Queued, from: f64) -> usize {
    r.repeat_at
        .iter()
        .filter(|&&t| t >= from && t < from + 60.0)
        .count()
}

#[test]
fn where_core_animation_reports_later_the_probes_cost_a_bounded_few_repeats() {
    let plain = queued_ahead(STALL, STALL_EVERY, 1, None, 0, 0, TWO_MINUTES);
    let drained = queued_ahead(STALL, STALL_EVERY, 1, FULL, 0, 0, TWO_MINUTES);
    let extra = |from: f64| in_minute(&drained, from).saturating_sub(in_minute(&plain, from));
    let misses = crate::pacing::drain::MISSES as usize;
    eprintln!(
        "repeats a minute: plain {} then {}, drained {} then {}; wait {} s",
        in_minute(&plain, 0.0),
        in_minute(&plain, 60.0),
        in_minute(&drained, 0.0),
        in_minute(&drained, 60.0),
        drained.probe_wait
    );
    assert!(
        extra(0.0) <= FIRST_MINUTE_PROBES as usize * misses,
        "{}",
        extra(0.0)
    );
    assert!(
        extra(60.0) <= LATER_MINUTE_PROBES as usize * misses,
        "{}",
        extra(60.0)
    );
    assert_eq!(drained.probe_wait, crate::pacing::drain::PROBE_MOST_WAIT);
    assert!(drained.drains > 0);
}

/// Real frames the game makes at once at the start of
/// [`a_schedule_behind_its_content_is_drained_and_the_floor_stays`]: two
/// batches ahead of the display, as in a traced run.
const GAME_AHEAD: u64 = 2;

/// The steady part of a traced run: the schedule placed frames behind their
/// content, so a drained batch's frames took the slots in a row and the
/// drop shortened that backlog, every frame after it a refresh nearer its
/// content but none nearer its placed slot. Read from the placed slot, each
/// drain looked like a repeat and the floor rose to its most; read from the
/// content slot, each is a drain that worked.
#[test]
fn a_schedule_behind_its_content_is_drained_and_the_floor_stays() {
    let plain = queued_ahead(STALL, STALL_EVERY, 0, None, 0, GAME_AHEAD, QUEUED_FRAMES);
    let drained = queued_ahead(STALL, STALL_EVERY, 0, SPARE, 0, GAME_AHEAD, QUEUED_FRAMES);
    assert_eq!(drained.floor, crate::pacing::drain::FLOOR, "{drained:?}");
    assert!(drained.drains > 0, "{drained:?}");
    // Present to screen shorter than with no drain.
    assert!(
        drained.delay_at(0.5) < plain.delay_at(0.5),
        "{} vs {}",
        drained.delay_at(0.5),
        plain.delay_at(0.5)
    );
}

/// Real frames made at once at the start: at 2x, three batches more than the
/// display has shown by then, as many as wait in the ring and in Core
/// Animation's queue.
const FAR_AHEAD: u64 = 5;

/// A game held in `Sleep` that starts ahead of the display keeps that lead:
/// each frame begins a batch's span after the last. It is taken back, at 2x
/// by the game's clock.
#[test]
fn a_game_that_starts_ahead_of_the_display_is_brought_back() {
    for generated in [1, 2, 3] {
        let lag = |ahead| {
            let game = Game {
                generated,
                ahead,
                sleeps: true,
                ..KEEPS_PACE
            };
            queued_game(0, 0, 0, SPARE, 0, game).lag_at(0.5)
        };
        let (ahead, never) = (lag(FAR_AHEAD), lag(0));
        assert!(
            ahead < never + 1.0 / 144.0,
            "{}x: {ahead} s, {never} s never ahead",
            generated + 1
        );
    }
}

#[test]
#[ignore = "prints the drain's numbers: cargo test -- --ignored --nocapture"]
fn drain_numbers() {
    let seconds = QUEUED_FRAMES as f64 / 36.0;
    for (stall, every, told_late) in [
        (0, 0, 0),
        (1, 155, 0),
        (2, 155, 0),
        (3, 300, 0),
        (0, 0, 1),
        (2, 155, 1),
    ] {
        for drain in [None, SPARE, FULL, FULL_SPACED] {
            let misses: &[u64] = if told_late == 0 && stall == 2 {
                &[0, MISS_EVERY]
            } else {
                &[0]
            };
            for &miss in misses {
                let mut r = queued(stall, every, told_late, drain, miss);
                r.after_stall.sort_unstable();
                eprintln!(
                    "told late {told_late} stall {stall}/{every} miss every {miss} drain {drain:?}: late {:?}, repeats {}, drains {} ({:.0}/min), refills {} ({:.0}/min), refreshes after the stall {:?}, floor {}, present to screen p50 {:.1} p95 {:.1} ms",
                    r.late,
                    r.repeats,
                    r.drains,
                    r.drains as f64 * 60.0 / seconds,
                    r.refills,
                    r.refills as f64 * 60.0 / seconds,
                    r.after_stall,
                    r.floor,
                    r.delay_at(0.5) * 1e3,
                    r.delay_at(0.95) * 1e3
                );
                let mut l = r.l.clone();
                l.sort_by(f64::total_cmp);
                eprintln!(
                    "    L min {:.1} p50 {:.1} max {:.1} ms",
                    l[0] * 1e3,
                    l[l.len() / 2] * 1e3,
                    l[l.len() - 1] * 1e3
                );
            }
        }
    }
}

/// A pacer on a 144 Hz display that has seen a frame shown a refresh later
/// than Core Animation alone makes it, with batch 1 of `generated` frames
/// reported.
fn behind(generated: u32) -> Pacer {
    let refresh = 1.0 / 144.0;
    let mut p = Pacer::default();
    p.display(Some(refresh));
    p.shown(1.0, false, None);
    let late = f64::from(crate::pacing::drain::FLOOR + 1);
    p.set_drain_depth(Depth::Full);
    steadily(&mut p, 1.0, 1.0 + late * refresh);
    p.content(1, 1.0);
    report(&mut p, 1, Some(generated));
    p
}

/// The frame of `slot` reached the screen at `presented`, and as many as a
/// drain's round starts from before it as late: what it reads is what the
/// queue is.
fn steadily(p: &mut Pacer, slot: f64, presented: f64) {
    for _ in 0..crate::pacing::drain::STEADY {
        p.reached(slot, presented);
    }
}

#[test]
fn a_late_frame_asks_the_generator_once_for_a_drain() {
    let mut p = behind(3);
    assert_eq!(p.drain_signal(), Some(Ask::Drain));
    assert_ne!(p.drain_signal(), Some(Ask::Drain));
    p.asked(Ask::Drain);
    assert_eq!(p.drain().drains(), 1);
    assert!(
        p.drain_signal() != Some(Ask::Drain),
        "the one drain owed is taken"
    );
}

#[test]
fn a_drain_the_generator_calls_off_is_asked_for_again() {
    let mut p = behind(3);
    assert_eq!(p.drain_signal(), Some(Ask::Drain));
    p.asked(Ask::Drain);
    p.called_off();
    assert_eq!(p.drain_signal(), Some(Ask::Drain));
    assert_eq!(p.drain().drains(), 0);
}

#[test]
fn a_batch_too_short_to_drain_asks_the_next() {
    let mut p = behind(1);
    assert_eq!(p.drain_signal(), Some(Ask::Drain));
    p.asked(Ask::Drain);
    assert_eq!(p.drain().drains(), 0);
    assert_eq!(p.drain_signal(), Some(Ask::Drain));
}

#[test]
fn generation_ending_ends_the_drain() {
    let mut p = behind(3);
    assert_eq!(p.drain_signal(), Some(Ask::Drain));
    p.asked(Ask::Drain);
    p.ended();
    assert_ne!(p.drain_signal(), Some(Ask::Drain));
    assert!(!p.meter().drained());
}

#[test]
fn a_spare_used_up_asks_the_generator_once_for_a_refill() {
    let refresh = 1.0 / 144.0;
    let mut p = Pacer::default();
    p.display(Some(refresh));
    p.shown(1.0, false, None);
    let late = f64::from(crate::pacing::drain::FLOOR);
    steadily(&mut p, 1.0, 1.0 + late * refresh);
    p.content(1, 1.0);
    report(&mut p, 1, Some(3));
    assert_eq!(p.drain_signal(), Some(Ask::Refill));
    assert!(p.asked(Ask::Refill));
    assert_eq!(p.drain().refills(), 1);
    assert!(p.meter().refilled());
    // A stall seen while the refill is under way asks nothing more.
    steadily(&mut p, 1.01, 1.01 + (late + 3.0) * refresh);
    assert_eq!(p.drain_signal(), None);
    p.called_off();
    assert!(!p.meter().refilled());
    assert_eq!(p.drain().refills(), 0);
    assert_eq!(p.drain_signal(), Some(Ask::Refill), "asked again");
}

#[test]
fn spaced_drains_add_no_repeats_either() {
    let plain = queued(STALL, STALL_EVERY, 0, None, 0);
    let spaced = queued(STALL, STALL_EVERY, 0, FULL_SPACED, 0);
    assert_eq!(spaced.repeats, plain.repeats);
    let refresh = 1.0 / 144.0;
    assert!(spaced.delay_at(0.5) + 2.0 * refresh < plain.delay_at(0.5));
}

/// A game held in `Sleep` is refilled no more often than one that keeps
/// 36 a second by itself: a refill's extra frame adds nothing to the hold,
/// so no refill leaves the empty slot that asks for the next.
#[test]
fn a_game_held_in_sleep_is_refilled_no_more_than_one_that_keeps_the_pace() {
    for miss_every in [0, MISS_EVERY] {
        let paces = queued(STALL, STALL_EVERY, 0, SPARE, miss_every);
        let held = queued_as(STALL, STALL_EVERY, 0, SPARE, miss_every, true);
        assert!(paces.refills > 0, "{paces:?}");
        assert!(
            held.refills <= paces.refills,
            "misses every {miss_every}: {} refills held, {} keeping the pace",
            held.refills,
            paces.refills
        );
        assert_eq!(held.repeats, paces.repeats);
    }
}

/// The game misses a refresh every 40 real frames: the schedule's own
/// empty slots drain Core Animation's queue too.
const MISS_EVERY: u64 = 40;

/// They show no more often than with the queue left as deep as the stalls
/// make it, but for one repeat: once two late frames have needed a longer
/// delay it grows, and the frame it grows at is shown that much later.
#[test]
fn where_the_game_leaves_slots_empty_the_spare_and_its_refill_hide_them() {
    let plain = queued(STALL, STALL_EVERY, 0, None, MISS_EVERY);
    let spare = queued(STALL, STALL_EVERY, 0, SPARE, MISS_EVERY);
    assert_eq!(spare.repeats, plain.repeats + 1, "{plain:?} {spare:?}");
    assert!(spare.refills > 0, "{spare:?}");
    // A refresh shorter than today's at least, the spare's one longer than
    // Core Animation alone.
    let refresh = 1.0 / 144.0;
    assert!(
        spare.delay_at(0.5) + refresh < plain.delay_at(0.5),
        "{} vs {}",
        spare.delay_at(0.5),
        plain.delay_at(0.5)
    );
}

/// Late by a part of a refresh, and by a refresh and a part: a batch's
/// frames then come one refresh later, or two.
const LATE_BY_ONE: f64 = 0.9;
const LATE_BY_TWO: f64 = 1.5;

/// A 4x game of [`queued`], every [`MISS_EVERY`]th real frame `late`
/// refreshes late, the spare kept.
fn late_at_4x(sleeps: bool, late: f64) -> Queued {
    let game = Game {
        sleeps,
        late,
        ..KEEPS_PACE
    };
    queued_game(0, 0, 0, SPARE, MISS_EVERY, game)
}

/// The spare hides a frame a refresh late. A game held in `Sleep` begins the
/// next on time: its frames share the slots, and the spare is back by itself.
/// One that keeps its own pace is a refresh later from then on, and the spare
/// is refilled each time. There the delay grows once two frames have needed
/// it, which shows once.
#[test]
fn a_late_frame_is_refilled_only_where_the_game_stays_late() {
    let made_up = late_at_4x(true, LATE_BY_ONE);
    // The spare is filled once, at the start.
    assert_eq!((made_up.refills, made_up.drains), (1, 0));
    assert_eq!(made_up.repeats, 0, "{:?}", made_up.repeat_at);
    let later = late_at_4x(false, 1.0);
    let late_frames = QUEUED_FRAMES / MISS_EVERY;
    assert!(
        (late_frames - 1..=late_frames + 1).contains(&later.refills),
        "{} refills for {late_frames} late frames",
        later.refills
    );
    assert_eq!((later.drains, later.repeats), (0, 1));
}

/// Frames two refreshes late, one more than the spare hides: the first two
/// show, and from then on the frames they left queued stay there and hide
/// each one after them, with nothing drained, refilled or repeated.
#[test]
fn late_frames_the_spare_does_not_hide_are_hidden_from_the_third_on() {
    let r = late_at_4x(true, LATE_BY_TWO);
    assert_eq!((r.refills, r.drains), (1, 0));
    let third = (3 * MISS_EVERY - 1) as f64 / KEEPS_PACE.rate;
    assert!(
        r.repeats > 0 && r.repeat_at.iter().all(|&at| at < third),
        "{:?}",
        r.repeat_at
    );
}

/// [`queued`]'s game at `rate` real frames a second on 144 Hz.
fn queued_at(rate: f64) -> Queued {
    let game = Game { rate, ..KEEPS_PACE };
    queued_game(0, 0, 0, SPARE, 0, game)
}

/// 140 frames a second leave 4 refreshes a second empty: each uses the
/// spare up, and it is back before the next.
#[test]
fn a_game_a_little_slower_than_the_display_shows_no_repeats() {
    let slower = queued_at(35.0);
    assert_eq!(slower.repeats, 0, "{:?}", slower.late);
    assert_eq!(slower.drains, 0);
}

/// At 28.8 real frames a second a frame more in every batch fills 144 Hz.
#[test]
fn a_game_no_refill_keeps_up_is_not_refilled() {
    assert!(queued_at(29.0).refills > 0);
    assert_eq!(queued_at(28.6).refills, 0);
}

#[test]
fn draining_to_core_animation_alone_shows_the_games_empty_slots() {
    let plain = queued(STALL, STALL_EVERY, 0, None, MISS_EVERY);
    let full = queued(STALL, STALL_EVERY, 0, FULL, MISS_EVERY);
    assert!(full.repeats > plain.repeats, "{plain:?} {full:?}");
    assert_eq!(full.refills, 0);
}

#[test]
fn after_each_stall_the_spare_is_all_that_stays_queued() {
    let plain = queued(STALL, STALL_EVERY, 0, None, 0);
    let spare = queued(STALL, STALL_EVERY, 0, SPARE, 0);
    assert_eq!(spare.repeats, plain.repeats);
    let counted: usize = spare.late.iter().sum();
    let at_spare = CA_REFRESHES + crate::pacing::drain::SPARE as usize;
    assert!(
        spare.late[at_spare] * 100 > counted * MOSTLY,
        "{:?}",
        spare.late
    );
}

/// A pacer pacing steady 4x batches at 36 fps on 144 Hz, draining to
/// `depth`, and the content time of its last batch.
fn pacing_4x(depth: Depth) -> (Pacer, f64) {
    let (mut p, t) = pacing(3);
    p.set_drain_depth(depth);
    (p, t)
}

/// Batch 4 of [`pacing_4x`], drained or refilled as `ask`s, presented in
/// full: each decision and the slot its frame went to (None: not shown).
fn asked_batch(p: &mut Pacer, t: f64, ask: Ask) -> Vec<(Decision, Option<f64>)> {
    asked_batch_at(p, 4, t + 1.0 / 36.0, ask)
}

/// Batch `frame`, its content at `t`, drained or refilled as `ask`s,
/// presented in full: each decision and the slot its frame went to (None:
/// not shown).
fn asked_batch_at(p: &mut Pacer, frame: u64, t: f64, ask: Ask) -> Vec<(Decision, Option<f64>)> {
    p.content(frame, t);
    report(p, frame, Some(3));
    // A batch asked nothing is split as always.
    assert!(ask == Ask::Nothing || p.asked(ask));
    let mut presents = 4;
    if ask == Ask::Refill {
        // The extra frame, encoded with the last generated one.
        p.encoded();
        presents += 1;
    }
    (0..presents)
        .map(|_| {
            let (fate, decision) = p.present(t + GAME_WORK);
            let slot = match fate {
                Fate::CopyAt { slot, .. } => Some(slot),
                _ => None,
            };
            (decision, slot)
        })
        .collect()
}

/// The frame of `slot` reached the screen `late` refreshes after it.
fn reached(p: &mut Pacer, slot: f64, late: u32) {
    steadily(p, slot, slot + f64::from(late) * HZ144);
}

#[test]
fn a_refills_round_ends_once_a_frame_after_its_extra_frame_is_shown() {
    let floor = crate::pacing::drain::FLOOR;
    let (mut p, t) = pacing_4x(Depth::Spare);
    reached(&mut p, t, floor);
    assert_eq!(p.drain_signal(), Some(Ask::Refill));
    let batch = asked_batch(&mut p, t, Ask::Refill);
    let slots: Vec<f64> = batch.iter().map(|&(_, slot)| slot.unwrap()).collect();
    let extra = batch
        .iter()
        .position(|(d, _)| !d.real && d.index == d.generated)
        .unwrap();
    assert!(batch[extra + 1].0.real);
    // Every frame up to the extra one is read during the round.
    for (i, &slot) in slots[..=extra].iter().enumerate() {
        reached(&mut p, slot, floor);
        assert_eq!(p.drain_signal(), None, "frame {i}");
    }
    // The real frame after it ends the round: still short of the spare, a
    // refill is asked again.
    reached(&mut p, slots[extra + 1], floor);
    assert_eq!(p.drain_signal(), Some(Ask::Refill));
}

/// Batch 4 of [`pacing_4x`] reported and asked to be refilled, its extra
/// frame encoded, and its three generated frames of D3DMetal's presented:
/// the time of its presents.
fn refilled_up_to_its_extra_frame(p: &mut Pacer, t: f64) -> f64 {
    let t = t + 1.0 / 36.0;
    p.content(4, t);
    report(p, 4, Some(3));
    assert!(p.asked(Ask::Refill));
    p.encoded();
    for _ in 0..3 {
        assert!(!p.present(t + GAME_WORK).1.real);
    }
    t + GAME_WORK
}

#[test]
fn a_refill_whose_extra_frame_is_lost_is_owed_again_and_the_batch_ends_on_its_real_frame() {
    let (mut p, t) = pacing_4x(Depth::Spare);
    reached(&mut p, t, crate::pacing::drain::FLOOR);
    assert_eq!(p.drain_signal(), Some(Ask::Refill));
    let now = refilled_up_to_its_extra_frame(&mut p, t);
    assert_eq!(p.drain().refills(), 1);
    assert_eq!(p.drain_signal(), None, "the refill is under way");
    p.extra_lost();
    assert!(!p.meter().refilled());
    assert_eq!(p.drain().refills(), 0, "the refill did not happen");
    assert!(p.present(now).1.real);
    assert_eq!(p.drain_signal(), Some(Ask::Refill), "asked again");
}

#[test]
fn a_batch_that_is_not_refilled_loses_no_extra_frame() {
    let (mut p, t) = pacing_4x(Depth::Full);
    reached(&mut p, t, crate::pacing::drain::FLOOR + 1);
    assert_eq!(p.drain_signal(), Some(Ask::Drain));
    let t = t + 1.0 / 36.0;
    p.content(4, t);
    report(&mut p, 4, Some(3));
    assert!(p.asked(Ask::Drain));
    p.extra_lost();
    assert!(p.meter().drained());
    assert_eq!(p.drain().drains(), 1, "the drain stands");
}

#[test]
fn a_dropped_frame_that_bypasses_the_ring_still_ends_the_drains_round() {
    let late = crate::pacing::drain::FLOOR + 1;
    let (mut p, t) = pacing_4x(Depth::Full);
    reached(&mut p, t, late);
    assert_eq!(p.drain_signal(), Some(Ask::Drain));
    let t = t + 1.0 / 36.0;
    p.content(4, t);
    report(&mut p, 4, Some(3));
    assert!(p.asked(Ask::Drain));
    for _ in 0..2 {
        p.present(t + GAME_WORK);
    }
    // The frame to drop comes on a drawable outside the ring.
    p.skip();
    let (fate, real) = p.present(t + GAME_WORK);
    assert!(real.real);
    let Fate::CopyAt { slot, .. } = fate else {
        panic!("{fate:?}");
    };
    reached(&mut p, slot, late);
    assert_eq!(p.drain_signal(), Some(Ask::Drain), "the next round begins");
}

#[test]
fn a_batch_drained_for_anothers_ask_is_none_of_this_drains_round() {
    let late = crate::pacing::drain::FLOOR + 1;
    let (mut p, t) = pacing_4x(Depth::Full);
    // The generator drained batch 4, and this pacer asked for nothing.
    let batch = asked_batch(&mut p, t, Ask::Drain);
    assert!(batch.iter().any(|(d, _)| d.what == What::Dropped));
    assert_eq!(p.drain().drains(), 0, "not this drain's");
    // Its own rounds go on as ever: asked, drained, and asked again once
    // a frame after the drop is shown.
    let last = batch
        .iter()
        .filter_map(|&(_, slot)| slot)
        .next_back()
        .unwrap();
    reached(&mut p, last, late);
    assert_eq!(p.drain_signal(), Some(Ask::Drain));
    // Frames are seen shown, so the window counts as visible.
    p.shown(last + f64::from(late) * HZ144, true, None);
    let t = t + 2.0 / 36.0;
    p.content(5, t);
    report(&mut p, 5, Some(3));
    assert!(p.asked(Ask::Drain));
    assert_eq!(p.drain().drains(), 1);
    let shown: Vec<f64> = (0..4)
        .filter_map(|_| match p.present(t + GAME_WORK).0 {
            Fate::CopyAt { slot, .. } => Some(slot),
            _ => None,
        })
        .collect();
    assert_eq!(shown.len(), 3, "one dropped");
    reached(&mut p, shown[2], late);
    assert_eq!(p.drain_signal(), Some(Ask::Drain), "the next round begins");
}

#[test]
fn a_drains_round_ends_once_a_frame_after_its_drop_is_shown() {
    let late = crate::pacing::drain::FLOOR + 1;
    let (mut p, t) = pacing_4x(Depth::Full);
    reached(&mut p, t, late);
    assert_eq!(p.drain_signal(), Some(Ask::Drain));
    let batch = asked_batch(&mut p, t, Ask::Drain);
    let dropped = batch
        .iter()
        .position(|(d, _)| d.what == What::Dropped)
        .unwrap();
    let shown: Vec<f64> = batch.iter().filter_map(|&(_, slot)| slot).collect();
    for (i, &slot) in shown[..dropped].iter().enumerate() {
        reached(&mut p, slot, late);
        assert_eq!(p.drain_signal(), None, "frame {i}");
    }
    // Still as late after it: the next round drains again.
    reached(&mut p, shown[dropped], late);
    assert_eq!(p.drain_signal(), Some(Ask::Drain));
}

#[test]
fn a_drained_batchs_own_empty_slot_leaves_the_next_drain_owed() {
    let (mut p, t) = pacing_4x(Depth::Full);
    reached(&mut p, t, crate::pacing::drain::FLOOR + 2);
    assert_eq!(p.drain_signal(), Some(Ask::Drain));
    asked_batch(&mut p, t, Ask::Drain);
    assert_eq!(p.drain().wants(), Ask::Drain);
}

#[test]
fn a_pacer_spaces_its_drains_as_set() {
    let (mut p, t) = pacing_4x(Depth::Full);
    p.set_drain_spacing(Spacing::Spaced);
    reached(&mut p, t, crate::pacing::drain::FLOOR + 2);
    assert_eq!(p.drain_signal(), Some(Ask::Drain));
    asked_batch(&mut p, t, Ask::Drain);
    assert_eq!(
        p.drain().wants(),
        Ask::Nothing,
        "a batch begins between two drains"
    );
}

/// Batches a steady reading of frames takes at 4x.
const STEADY_BATCHES: u64 = crate::pacing::drain::STEADY as u64 / 4;

/// A 4x pacer draining to Core Animation alone, its schedule a refresh
/// behind its content from batch 5 on (batch 4 came a refresh early), and
/// the slots of batch 5's frames with the content time of batch 5.
fn behind_content() -> (Pacer, Vec<f64>, f64) {
    let (mut p, t) = pacing_4x(Depth::Full);
    let t = t + 1.0 / 36.0 - HZ144;
    p.shown(t, true, None);
    asked_batch_at(&mut p, 4, t, Ask::Nothing);
    let t = t + 1.0 / 36.0;
    p.shown(t, true, None);
    let slots = asked_batch_at(&mut p, 5, t, Ask::Nothing)
        .into_iter()
        .filter_map(|(_, slot)| slot)
        .collect();
    (p, slots, t)
}

#[test]
fn a_frame_placed_behind_its_content_is_remembered_with_its_content_slot() {
    let (p, slots, _) = behind_content();
    assert_eq!(slots.len(), 4);
    let Some((slot, content)) = p.placed_last() else {
        panic!("placed");
    };
    assert_eq!(Some(&slot), slots.last());
    assert!((slot - content - HZ144).abs() < 1e-9, "{slot} {content}");
}

/// What the drain of [`behind_content`]'s pacer asks once a steady reading of its
/// frames is in, each shown Core Animation's own refresh after the slot it
/// was placed at, `lag` batches after it was placed.
fn read_behind(lag: usize) -> Option<Ask> {
    let (mut p, slots, mut t) = behind_content();
    let mut flying = std::collections::VecDeque::from([slots]);
    let mut asked = None;
    for n in 6..6 + lag as u64 + STEADY_BATCHES {
        t += 1.0 / 36.0;
        p.shown(t, true, None);
        let slots: Vec<f64> = asked_batch_at(&mut p, n, t, Ask::Nothing)
            .into_iter()
            .filter_map(|(_, slot)| slot)
            .collect();
        flying.push_back(slots);
        if flying.len() <= lag {
            continue;
        }
        for slot in flying.pop_front().unwrap_or_default() {
            p.reached(slot, slot + f64::from(crate::pacing::drain::FLOOR) * HZ144);
            asked = asked.or(p.drain_signal());
        }
    }
    asked
}

#[test]
fn frames_behind_their_content_are_read_from_their_content_slots() {
    // From the slots they were placed at they are at Core Animation's own
    // refresh; from their content, a refresh deeper.
    assert_eq!(read_behind(1), Some(Ask::Drain));
    // 16 frames in flight, as a full ring at 8x and Core Animation's queue
    // hold.
    assert_eq!(read_behind(3), Some(Ask::Drain));
}

#[test]
fn a_frame_with_more_placed_after_it_than_can_be_in_flight_is_read_from_its_slot() {
    assert_eq!(read_behind(4), None);
}

#[test]
fn the_games_own_empty_slots_take_their_drains_off_the_round() {
    let (mut p, t) = pacing_4x(Depth::Full);
    reached(&mut p, t, crate::pacing::drain::FLOOR + 3);
    assert_eq!(p.drain().round_state(), (Ask::Drain, 3, 0));
    // The game's next frame comes a refresh late: one slot stays empty.
    let t = t + 1.0 / 36.0 + HZ144;
    p.shown(t, true, None);
    asked_batch_at(&mut p, 4, t, Ask::Nothing);
    assert_eq!(p.drain().round_state(), (Ask::Drain, 2, 0));
}

#[test]
fn a_refilled_batch_told_its_real_frame_before_its_last_generated_one_is_owed_its_refill_again() {
    let (mut p, t) = pacing_4x(Depth::Spare);
    reached(&mut p, t, crate::pacing::drain::FLOOR);
    assert_eq!(p.drain_signal(), Some(Ask::Refill));
    let t = t + 1.0 / 36.0;
    p.content(4, t);
    report(&mut p, 4, Some(3));
    assert!(p.asked(Ask::Refill));
    p.encoded();
    for shows in &whole(4)[..2] {
        assert_eq!(p.handed(*shows), Lost::default());
        assert!(!p.present(t + GAME_WORK).1.real);
    }
    assert_eq!(p.drain().refills(), 1);
    // The game left the third generated frame out.
    let lost = p.handed(whole(4)[3]);
    assert_eq!((lost.extras, lost.generated, lost.drops), (1, 1, 0));
    assert!(!p.meter().refilled());
    assert_eq!(p.drain().refills(), 0, "the refill did not happen");
    assert!(p.present(t + GAME_WORK).1.real);
    assert_eq!(p.drain_signal(), Some(Ask::Refill), "asked again");
}

#[test]
fn a_drained_batch_whose_frame_to_drop_never_came_still_ends_the_drains_round() {
    let late = crate::pacing::drain::FLOOR + 1;
    let (mut p, t) = pacing_4x(Depth::Full);
    reached(&mut p, t, late);
    assert_eq!(p.drain_signal(), Some(Ask::Drain));
    let t = t + 1.0 / 36.0;
    p.content(4, t);
    report(&mut p, 4, Some(3));
    assert!(p.asked(Ask::Drain));
    for shows in &whole(4)[..2] {
        p.handed(*shows);
        p.present(t + GAME_WORK);
    }
    // The game left out the frame to drop: the real frame comes next.
    let lost = p.handed(whole(4)[3]);
    assert_eq!((lost.extras, lost.generated, lost.drops), (0, 1, 1));
    let (fate, real) = p.present(t + GAME_WORK);
    assert!(real.real);
    let Fate::CopyAt { slot, .. } = fate else {
        panic!("{fate:?}");
    };
    reached(&mut p, slot, late);
    assert_eq!(p.drain_signal(), Some(Ask::Drain), "the next round begins");
}

#[test]
fn a_refilled_batch_whose_end_is_never_told_leaves_a_later_one_to_be_refilled() {
    let floor = crate::pacing::drain::FLOOR;
    let (mut p, t) = pacing_4x(Depth::Spare);
    reached(&mut p, t, floor);
    assert_eq!(p.drain_signal(), Some(Ask::Refill));
    for n in 4..=9u32 {
        let t = t + f64::from(n - 3) / 36.0;
        p.content(n.into(), t);
        report(&mut p, n.into(), Some(3));
        let whole = whole(n.into());
        let mut told = &whole[..];
        if n == 4 {
            assert!(p.asked(Ask::Refill));
            // Its last generated frame is left out and its real frame not
            // told: the next batch's first one comes next.
            told = &whole[..2];
        }
        for &handed in told {
            p.handed(handed);
            let (fate, decision) = p.present(t + GAME_WORK);
            assert_eq!(decision.frame, n.into());
            let Fate::CopyAt { slot, .. } = fate else {
                panic!("batch {n}: {fate:?}");
            };
            p.shown(slot + f64::from(floor) * HZ144, true, None);
            reached(&mut p, slot, floor);
        }
    }
    assert_eq!(p.drain_signal(), Some(Ask::Refill));
}

#[test]
fn a_batch_told_in_full_changes_nothing_of_the_drain() {
    let (mut p, t) = pacing_4x(Depth::Full);
    let mut counted = p.clone();
    let t = t + 1.0 / 36.0;
    for p in [&mut p, &mut counted] {
        p.content(4, t);
        report(p, 4, Some(3));
    }
    for shows in whole(4) {
        assert_eq!(p.handed(shows), Lost::default());
        assert_eq!(p.present(t + GAME_WORK), counted.present(t + GAME_WORK));
    }
    assert_eq!(p.drain().round_state(), counted.drain().round_state());
}

#[test]
fn a_drained_batch_whose_first_frame_never_came_keeps_its_own_empty_slot_apart() {
    // A round of three drains; the first is taken by batch 4.
    let late = crate::pacing::drain::FLOOR + 3;
    let (mut p, t) = pacing_4x(Depth::Full);
    reached(&mut p, t, late);
    assert_eq!(p.drain_signal(), Some(Ask::Drain));
    assert_eq!(p.drain().round_state(), (Ask::Drain, 3, 0));
    let t = t + 1.0 / 36.0;
    p.shown(t, true, None);
    p.content(4, t);
    report(&mut p, 4, Some(3));
    assert!(p.asked(Ask::Drain));
    assert_eq!(p.drain().round_state(), (Ask::Drain, 2, 1));
    // The game left the batch's first frame out. Two of the batch's slots
    // are empty: the drain's own, and the one of the frame that never came,
    // which drains the queue as a drop would and is one drain fewer to owe.
    // Taken together they would count for two.
    assert_eq!(p.handed(generated(4, 2)).generated, 1);
    p.present(t + GAME_WORK);
    p.handed(generated(4, 3));
    assert_eq!(p.present(t + GAME_WORK).0, Fate::Drop);
    p.handed(whole(4)[3]);
    assert!(p.present(t + GAME_WORK).1.real);
    assert_eq!(p.drain().round_state(), (Ask::Drain, 1, 0));
}

#[test]
fn a_drained_batch_whose_first_frame_never_came_has_its_empty_slot_judged() {
    use crate::pacing::drain::{FLOOR, MISSES};
    let (mut p, mut t) = pacing_4x(Depth::Full);
    let mut before = p.placed_last().expect("batch 3's real frame").0;
    for n in (4..).take(MISSES as usize) {
        assert_eq!(p.drain().rises(), 0, "batch {n}");
        reached(&mut p, before, FLOOR + 1);
        assert_eq!(p.drain_signal(), Some(Ask::Drain), "batch {n}");
        t += 1.0 / 36.0;
        p.shown(t, true, None);
        p.content(n, t);
        report(&mut p, n, Some(3));
        assert!(p.asked(Ask::Drain));
        for shows in &whole(n)[1..] {
            p.handed(*shows);
            p.present(t + GAME_WORK);
        }
        // The real frame, past the empty slot, as late as the one before
        // the batch: a refresh repeated a frame.
        before = p.placed_last().expect("its real frame").0;
        p.reached(before, before + f64::from(FLOOR + 1) * HZ144);
    }
    assert_eq!(p.drain().rises(), 1);
}

/// A drained batch that ended without its real frame has no slot known to be
/// empty: the next batch's real frame, as late as the one before the drained
/// batch, says nothing of the floor.
#[test]
fn a_drained_batch_that_lost_its_real_frame_has_no_empty_slot_judged() {
    use crate::pacing::drain::{FLOOR, MISSES};
    let (mut p, mut t) = pacing_4x(Depth::Full);
    let mut before = p.placed_last().expect("batch 3's real frame").0;
    for drained in (4..).step_by(2).take(MISSES as usize) {
        reached(&mut p, before, FLOOR + 1);
        assert_eq!(p.drain_signal(), Some(Ask::Drain), "batch {drained}");
        for n in [drained, drained + 1] {
            t += 1.0 / 36.0;
            p.shown(t, true, None);
            p.content(n, t);
            report(&mut p, n, Some(3));
            let mut told = &whole(n)[..];
            if n == drained {
                assert!(p.asked(Ask::Drain));
                told = &told[..3];
            }
            for shows in told {
                p.handed(*shows);
                p.present(t + GAME_WORK);
            }
        }
        before = p.placed_last().expect("the next batch's real frame").0;
        p.reached(before, before + f64::from(FLOOR + 1) * HZ144);
    }
    assert_eq!(p.drain().rises(), 0);
}

/// Refilled batches that are over with none of their frames presented are
/// each owed their refill again.
#[test]
fn refilled_batches_that_never_came_are_owed_their_refills() {
    let (mut p, t) = pacing_4x(Depth::Spare);
    reached(&mut p, t, crate::pacing::drain::FLOOR);
    assert_eq!(p.drain_signal(), Some(Ask::Refill));
    for n in 4..=6u32 {
        p.content(n.into(), t + f64::from(n - 3) / 36.0);
        report(&mut p, n.into(), Some(3));
        assert!(n == 6 || p.asked(Ask::Refill), "batch {n}");
    }
    assert_eq!(p.drain().round_state(), (Ask::Refill, 0, 2));
    assert_eq!(p.handed(generated(6, 1)).extras, 2);
    assert_eq!(p.drain().round_state(), (Ask::Refill, 2, 0));
}

/// Two batches of a round of three drains are over with none of their frames
/// presented: neither's drop is waited for.
#[test]
fn drained_batches_that_never_came_have_had_their_drops() {
    let (mut p, t) = pacing_4x(Depth::Full);
    reached(&mut p, t, crate::pacing::drain::FLOOR + 3);
    for n in 4..=6u32 {
        p.content(n.into(), t + f64::from(n - 3) / 36.0);
        report(&mut p, n.into(), Some(3));
        if n < 6 {
            assert_eq!(p.drain_signal(), Some(Ask::Drain), "batch {n}");
            assert!(p.asked(Ask::Drain));
        }
    }
    assert_eq!(p.drain().round_state(), (Ask::Drain, 1, 2));
    assert_eq!(p.handed(generated(6, 1)).drops, 2);
    assert_eq!(p.drain().round_state(), (Ask::Drain, 1, 0));
}

/// The plain frames on their way when a batch is reported come before it on
/// screen: a drained batch's empty slot is read from the last of them.
#[test]
fn a_plain_frame_is_none_of_a_drained_batchs() {
    let (mut p, t) = pacing_4x(Depth::Full);
    reached(&mut p, t, crate::pacing::drain::FLOOR + 1);
    assert_eq!(p.drain_signal(), Some(Ask::Drain));
    let t = t + 1.0 / 36.0;
    p.content(4, t);
    report(&mut p, 4, Some(3));
    assert!(p.asked(Ask::Drain));
    assert_eq!(p.handed(None), Lost::default());
    let (last, _) = p.placed_last().expect("batch 3's real frame");
    let (fate, plain) = p.present(last - HZ144);
    assert_eq!((plain.index, plain.real), (0, false));
    let Fate::CopyAt { slot, .. } = fate else {
        panic!("behind the frames scheduled before it: {fate:?}");
    };
    assert_eq!(p.drained_from, None);
    p.handed(generated(4, 1));
    p.present(t + GAME_WORK);
    assert_eq!(p.drained_from, Some((4, slot)));
    assert_eq!(p.drain().round_state(), (Ask::Drain, 0, 1));
}

/// A drained batch that ends without its real frame leaves its first slot to
/// none after it.
#[test]
fn a_drained_batchs_empty_slot_is_read_from_the_frame_before_that_batch() {
    let (mut p, t) = pacing_4x(Depth::Full);
    reached(&mut p, t, crate::pacing::drain::FLOOR + 3);
    let mut before = 0.0;
    for (n, told) in [(4u64, 0..3), (5, 1..3)] {
        let t = t + (n - 3) as f64 / 36.0;
        p.shown(t, true, None);
        p.content(n, t);
        assert_eq!(p.drain_signal(), Some(Ask::Drain));
        report(&mut p, n, Some(3));
        assert!(p.asked(Ask::Drain));
        before = p.placed_last().expect("the frame before").1;
        for shows in &whole(n)[told] {
            p.handed(*shows);
            p.present(t + GAME_WORK);
        }
        assert_eq!(p.drained_from, Some((n, before)));
    }
    p.handed(whole(5)[3]);
    p.present(t + 2.0 / 36.0 + GAME_WORK);
    assert_eq!(p.drained_from, None);
    assert!(before > 0.0);
}

/// Batch 4 of [`pacing_4x`] told in full, with a round of drains asked for
/// after it.
fn told_with_a_round_begun() -> (Pacer, f64) {
    let (mut p, t) = pacing_4x(Depth::Full);
    let t = t + 1.0 / 36.0;
    p.content(4, t);
    report(&mut p, 4, Some(3));
    for shows in whole(4) {
        p.handed(shows);
        p.present(t + GAME_WORK);
    }
    let (slot, _) = p.placed_last().expect("its real frame");
    reached(&mut p, slot, crate::pacing::drain::FLOOR + 3);
    assert_eq!(p.drain_signal(), Some(Ask::Drain));
    assert_eq!(p.drain().round_state(), (Ask::Drain, 3, 0));
    (p, t)
}

/// A game can stop frame generation without letting its feature go, as in a
/// menu: what the drain read and asked for is of no use to the frames that
/// come once it is back.
#[test]
fn frame_generation_that_stops_without_a_word_starts_the_drain_over() {
    // The next present is a plain one, or a batch reported before the switch
    // never comes.
    for reported in [false, true] {
        let (mut p, t) = told_with_a_round_begun();
        let mut plain = 1;
        if reported {
            p.content(5, t + 1.0 / 36.0);
            report(&mut p, 5, Some(3));
            plain += crate::pacing::meter::MOST_PLAIN;
        }
        for k in 1..=plain {
            assert_eq!(p.drain().round_state(), (Ask::Drain, 3, 0), "{k}");
            p.handed(None);
            p.present(t + 0.03 + 0.007 * f64::from(k));
        }
        assert_eq!(
            p.drain().round_state(),
            Pacer::default().drain().round_state()
        );
        assert_eq!(p.drain_signal(), Some(Ask::Nothing), "the ask is stale");
        assert_eq!(p.drain_signal(), None);
    }
}

#[test]
fn a_plain_frame_shown_past_the_ring_stops_frame_generation_as_well() {
    let (mut p, _) = told_with_a_round_begun();
    p.skip();
    assert_eq!(p.drain_signal(), Some(Ask::Nothing));
}

/// The drain starts over once, not at every plain frame: what it reads of
/// the next batches is kept.
#[test]
fn the_drain_starts_over_once_when_frame_generation_stops() {
    let (mut p, t) = told_with_a_round_begun();
    for k in 1..=2 {
        p.handed(None);
        p.present(t + 0.03 + 0.007 * f64::from(k));
        if k == 1 {
            reached(&mut p, t, crate::pacing::drain::FLOOR + 3);
        }
    }
    assert_eq!(p.drain().round_state(), (Ask::Drain, 3, 0));
}

#[test]
fn a_refilled_batchs_shared_slot_covers_no_empty_one_of_the_games() {
    let (mut p, t) = pacing_4x(Depth::Full);
    p.shown(t, true, None);
    asked_batch(&mut p, t, Ask::Refill);
    let t = t + 1.0 / 36.0;
    reached(&mut p, t, crate::pacing::drain::FLOOR + 3);
    assert_eq!(p.drain().round_state(), (Ask::Drain, 3, 0));
    // The game's next frame comes a refresh late, as in
    // `the_games_own_empty_slots_take_their_drains_off_the_round`: one slot
    // stays empty.
    let t = t + 1.0 / 36.0 + HZ144;
    p.shown(t, true, None);
    asked_batch_at(&mut p, 5, t, Ask::Nothing);
    assert_eq!(p.drain().round_state(), (Ask::Drain, 2, 0));
}

#[test]
fn a_time_without_frame_generation_leaves_no_slots_empty() {
    let late = f64::from(crate::pacing::drain::FLOOR + 1) * HZ144;
    let placed = |p: &Pacer| p.placed_last().map_or(0.0, |(slot, _)| slot);
    let (mut p, t) = pacing_4x(Depth::Full);
    let before = placed(&p);
    p.ended();
    // It starts again a second later.
    let mut t = t + 1.0;
    for n in 10..14u64 {
        t += 1.0 / 36.0;
        p.shown(t, true, None);
        asked_batch_at(&mut p, n, t, Ask::Nothing);
    }
    // The last frame of before is told as late as the ones since: taken to
    // be a second of empty slots less deep, it would hold the drain off.
    p.reached(before, before + late);
    let after = placed(&p);
    for _ in 1..crate::pacing::drain::STEADY {
        assert_eq!(p.drain_signal(), None);
        p.reached(after, after + late);
    }
    assert_eq!(p.drain_signal(), Some(Ask::Drain));
}

/// The refreshes, counted from the start, in which the screen of
/// [`on_a_held_screen`] shows half the frames it is told to: from 5 s to 13 s.
const HELD: std::ops::Range<usize> = 720..1872;
/// And one frame in 49 comes a refresh late, the next in its own time.
const LATE_ONCE_IN: usize = 98;

/// A game on a screen told as 144 Hz that takes 72 frames a second in
/// [`HELD`], drained to `depth`: its run, and the middle of its real frames'
/// start to screen, in refreshes told, from `from` to `to` seconds in.
fn on_a_held_screen(game: Game, depth: Depth) -> (Queued, impl Fn(f64, f64) -> f64) {
    let leaves_out = |k: usize| {
        HELD.contains(&k)
            && match k % LATE_ONCE_IN {
                0 => true,
                1 => false,
                k => k % 2 == 1,
            }
    };
    let drain = Some((depth, Spacing::InARow));
    let r = queued_on(&leaves_out, 0, 0, 0, drain, 0, game);
    let lag: Vec<(f64, f64)> = r.lag_at.iter().copied().zip(r.lag.clone()).collect();
    let middle = move |from: f64, to: f64| {
        let lag: Vec<f64> = lag
            .iter()
            .filter(|&&(at, _)| (from..to).contains(&at))
            .map(|&(_, lag)| lag / HZ144)
            .collect();
        quantile(&lag, 0.5)
    };
    (r, middle)
}

/// macOS tells nothing of a screen that takes fewer frames: paced as told,
/// every queue before it stood full, and each frame came many refreshes
/// late. Paced by what it takes, the frames of a batch take twice as long to
/// show and no more of them wait than before. With the spare turned off one
/// is kept there all the same: without, no frame would be ready early, and
/// pacing would go by the refresh told again every other second.
#[test]
fn a_screen_that_takes_fewer_frames_than_told_is_paced_by_what_it_takes() {
    for (generated, depth) in [
        (1, Depth::Spare),
        (2, Depth::Spare),
        (3, Depth::Spare),
        (1, Depth::Full),
        (2, Depth::Full),
        (3, Depth::Full),
    ] {
        let game = Game {
            generated,
            frames: 20 * 144 / u64::from(generated + 1),
            sleeps: true,
            jitter: 0.0005,
            ..KEEPS_PACE
        };
        let (r, lag) = on_a_held_screen(game, depth);
        let what = format!("{}x, {depth:?}: {:?}", generated + 1, r.paced_by);
        let by: Vec<f64> = r.paced_by.iter().map(|&(_, by)| by / HZ144).collect();
        assert_eq!(by, [1.0, 2.0, 1.0], "{what}");
        assert!(r.paced_by[1].0 < 5.5, "{what}");
        assert!(r.paced_by[2].0 < 13.6, "{what}");
        let (before, held, after) = (lag(3.0, 5.0), lag(10.0, 13.0), lag(17.0, 20.0));
        // Kept there alone, the spare is one of the held screen's refreshes
        // more.
        let spare = if depth == Depth::Full { 2.0 } else { 0.0 };
        assert!(held < 2.0 * before + spare + 1.0, "{what}: {before} {held}");
        assert!(after < before + 1.5, "{what}: {before} {after}");
    }
}

/// A 4x game under a frame cap of `rate`, if any, on a screen told as 144 Hz
/// that was seen to take 72 frames a second. Its frames come to an empty
/// queue from then on, each at its slot. How long until pacing goes by the
/// 144 again, None after 10 s. `wait` has the game wait before a present,
/// told which, from 0, and when it is.
fn paced_as_told_after(rate: Option<f64>, wait: impl Fn(&mut Pacer, u64, f64)) -> Option<f64> {
    let (mut p, mut at) = pacing(3);
    p.set_target(rate);
    for _ in 0..=crate::pacing::screen::WATCHED {
        let ready = at - 2.1 * HZ144;
        at += 2.0 * HZ144;
        p.held(at - 0.001, at);
        p.shown(at, true, Some(ready));
    }
    assert_eq!(p.screen().held(), Some(2.0 * HZ144));
    let from = at;
    let apart = p.meter().pace();
    (0..(10.0 / apart) as u64).find_map(|n| {
        wait(&mut p, n, at);
        let batch = 4 + n / 4;
        if n % 4 == 0 {
            p.content(batch, at);
            report(&mut p, batch, Some(3));
        }
        p.present(at);
        at += apart;
        p.shown(at, true, Some(at - 0.5 * HZ144));
        p.screen().held().is_none().then_some(at - from)
    })
}

/// Frames that come to an empty queue tell that a held screen takes more
/// again only of a game that the display holds up: one held by its own frame
/// cap, or by nothing, makes no more than the screen may still be held to.
#[test]
fn a_held_screen_is_judged_by_frames_of_a_game_that_waits_for_it() {
    let at_presents = |every: u64, wait: f64| {
        move |p: &mut Pacer, n: u64, t: f64| {
            p.held(t, if n.is_multiple_of(every) { t + wait } else { t });
        }
    };
    // It sleeps from 2 ms before each of its frames is due.
    let in_sleep = |p: &mut Pacer, n: u64, t: f64| {
        if n.is_multiple_of(4) {
            p.wake_at(if n == 0 { t } else { t - 0.002 });
        }
    };
    let half_a_second = 0.3..0.5;
    let lately = 5.0..5.2;
    for (what, after, expected) in [
        (
            "at each present",
            paced_as_told_after(None, at_presents(1, 0.001)),
            Some(&half_a_second),
        ),
        (
            "once in two batches",
            paced_as_told_after(None, at_presents(8, 0.001)),
            Some(&half_a_second),
        ),
        (
            "less than once in two batches",
            paced_as_told_after(None, at_presents(9, 0.001)),
            None,
        ),
        (
            "no longer than a slot takes to get",
            paced_as_told_after(None, at_presents(1, 0.0004)),
            Some(&lately),
        ),
        (
            "in Reflex's sleep",
            paced_as_told_after(None, in_sleep),
            Some(&half_a_second),
        ),
        (
            "in it by a cap above the 72",
            paced_as_told_after(Some(100.0), in_sleep),
            Some(&half_a_second),
        ),
        (
            "in it by a cap below the 72",
            paced_as_told_after(Some(60.0), in_sleep),
            Some(&lately),
        ),
    ] {
        match expected {
            Some(expected) => assert!(
                after.is_some_and(|after| expected.contains(&after)),
                "waits {what}: {after:?}"
            ),
            None => assert_eq!(after, None, "waits {what}"),
        }
    }
}

/// A frame that goes out as soon as it is made waits behind all others made
/// before it, on any screen, and one of a game that need not wait may come
/// late for other reasons: only those pacing gave a refresh, of a game that
/// waits, tell whether the screen takes one every refresh.
#[test]
fn only_scheduled_frames_of_a_game_that_waits_tell_of_the_screen() {
    let held = Some(2.0 * HZ144);
    for (scheduled, wait, expected) in [
        (false, 0.001, None),
        (true, 0.0004, None),
        (true, 0.001, held),
    ] {
        let (mut p, mut at) = pacing(3);
        for _ in 0..=crate::pacing::screen::WATCHED {
            let ready = at - 2.1 * HZ144;
            at += 2.0 * HZ144;
            p.held(at - wait, at);
            p.shown(at, scheduled, Some(ready));
        }
        let what = format!("scheduled: {scheduled}, waits {wait} s");
        assert_eq!(p.screen().held(), expected, "{what}");
    }
}

/// A game that makes about as many frames as a held screen takes leaves its
/// queue empty now and then by itself, no sign of a screen that takes more
/// again: pacing does not go back and forth between the two.
#[test]
fn a_game_about_as_fast_as_a_held_screen_hardly_changes_its_pace() {
    for generated in [1, 2, 3] {
        for speed in [0.95, 0.97, 0.99, 1.01] {
            let batch = f64::from(generated + 1);
            let game = Game {
                generated,
                frames: 20 * 144 / u64::from(generated + 1),
                sleeps: true,
                work: batch / (72.0 * speed) - 0.0005 * batch,
                ..KEEPS_PACE
            };
            let (r, _) = on_a_held_screen(game, Depth::Spare);
            // The rate is measured closer all the time; from one screen's to
            // the other's it doubles or halves.
            let changes = r
                .paced_by
                .windows(2)
                .filter(|w| (w[1].1 / w[0].1).ln().abs() > 0.5 && w[1].0 < 13.0)
                .count();
            let what = format!("{}x, {speed} as fast: {:?}", generated + 1, r.paced_by);
            assert!(changes <= 3, "{what}");
        }
    }
}

#[test]
fn a_hold_as_short_as_it_takes_to_go_on_is_no_wait() {
    let mut p = Pacer::default();
    for _ in 0..10 {
        p.present(0.0);
    }
    assert!(!p.waits());
    p.held(0.0, LEAST_WAIT);
    assert!(!p.waits());
    p.held(0.0, 2.0 * LEAST_WAIT);
    assert!(p.waits());
}

#[test]
fn another_refresh_starts_the_drain_over() {
    let (mut p, _) = told_with_a_round_begun();
    p.display(Some(HZ144));
    let round = p.drain().round_state();
    assert_eq!(round, (Ask::Drain, 3, 0), "told the same again");
    p.display(Some(2.0 * HZ144));
    let round = p.drain().round_state();
    assert_eq!(round, Pacer::default().drain().round_state());
    assert_eq!(p.drain_signal(), Some(Ask::Nothing), "the ask is stale");
    assert!(p.meter().pacing(), "frames are paced on");
}

/// The refreshes past a frame's slot the drain aims for with the spare kept.
const AIM: u32 = crate::pacing::drain::FLOOR + crate::pacing::drain::SPARE;

/// [`pacing`] at 2x, its game asking to sleep and its frames read `late`
/// refreshes past their slots.
fn clocked_2x(late: u32) -> (Pacer, f64) {
    let (mut p, t) = pacing(1);
    p.wake_at(t);
    reached(&mut p, t, late);
    (p, t)
}

/// How much later than a batch's span after the one before each of the next
/// `frames` frames of a 2x game may begin, in refreshes, asked as soon as it
/// can.
fn moved(p: &mut Pacer, t: f64, frames: usize) -> Vec<f64> {
    let mut woke = t;
    (0..frames)
        .map(|_| {
            let next = p.wake_at(t);
            (next - std::mem::replace(&mut woke, next)) / HZ144 - 2.0
        })
        .collect()
}

#[test]
fn at_2x_the_games_clock_does_the_drains_rounds() {
    for (late, step, clock) in [(AIM + 1, 0.25, (1, 0)), (AIM - 1, -0.25, (0, 1))] {
        let (mut p, t) = clocked_2x(late);
        assert_eq!(p.drain_signal(), None, "the generator is asked nothing");
        let moved = moved(&mut p, t, 6);
        for (k, (moved, expected)) in moved
            .iter()
            .zip([step, step, step, step, 0.0, 0.0])
            .enumerate()
        {
            assert!((moved - expected).abs() < 1e-9, "frame {k}: {moved}");
        }
        assert_eq!((p.drain().later(), p.drain().earlier()), clock);
    }
}

#[test]
fn where_the_games_clock_is_not_the_displays_the_generator_keeps_the_rounds() {
    let asked = |generated: u32, change: &dyn Fn(&mut Pacer, f64)| {
        let (mut p, t) = pacing(generated);
        change(&mut p, t);
        reached(&mut p, t, AIM + 1);
        (p.drain_signal(), p.sleep.shifting())
    };
    let sleeps = |p: &mut Pacer, t: f64| {
        p.wake_at(t);
    };
    let kept = (Some(Ask::Drain), false);
    assert_eq!(asked(1, &sleeps), (None, true), "at 2x the clock's");
    assert_eq!(asked(1, &|_, _| {}), kept, "the game never sleeps");
    assert_eq!(asked(2, &sleeps), kept, "its batches can be retimed");
    let capped = |rate: f64| {
        asked(1, &move |p, t| {
            p.set_target(Some(rate));
            p.wake_at(t);
        })
    };
    assert_eq!(capped(143.0), kept, "its cap leaves slots empty");
    assert_eq!(capped(144.0), (None, true), "its cap leaves none");
    let uncapped = |p: &mut Pacer, t: f64| {
        p.set_mode(Mode::Uncapped);
        p.wake_at(t);
    };
    assert_eq!(asked(1, &uncapped), kept, "it is not held");
}

#[test]
fn the_clocks_next_round_reads_only_frames_after_its_last_step() {
    let (mut p, t) = clocked_2x(AIM + 1);
    let read = |p: &mut Pacer| {
        p.reached(t, t + f64::from(AIM + 1) * HZ144);
        assert_eq!(p.drain_signal(), None);
        p.drain().later()
    };
    assert_eq!(p.drain_signal(), None);
    // A batch's two frames are shown between one step and the next.
    while p.sleep.shifting() {
        assert_eq!((read(&mut p), read(&mut p)), (1, 1));
        p.wake_at(t);
    }
    for k in 1..crate::pacing::drain::STEADY {
        assert_eq!(read(&mut p), 1, "frame {k}");
    }
    assert_eq!(read(&mut p), 2);
}

/// A game faster than the display at 2x, held in `Sleep`, 33 s of it: its
/// frames begin up to a millisecond after they may.
const HELD_2X: Game = Game {
    generated: 1,
    frames: 4 * QUEUED_FRAMES,
    sleeps: true,
    jitter: 0.0005,
    ..KEEPS_PACE
};

/// Real frames from one late frame to the next at 2x: 1.4 s, enough between
/// them for a reading, and 6.9 s, longer than the game's stalls are made up
/// for ([`LATELY`](crate::pacing::late::LATELY)).
const LATE_NOW_AND_THEN: u64 = 100;
const LATE_SELDOM: u64 = 500;

/// Frames shown later than the drain aims for.
fn deeper(r: &Queued) -> usize {
    r.late.iter().skip(AIM as usize + 1).sum()
}

#[test]
fn at_2x_the_games_clock_empties_the_queue_after_each_stall() {
    let r = queued_game(1, SELDOM, 0, SPARE, 0, HELD_2X);
    // A stall repeats one frame and queues one more, and the clock moves a
    // refresh for it: no other repeat, and no frame dropped or added.
    assert!(r.repeats > 5, "{r:?}");
    assert_eq!(r.clock.0, r.repeats as u64, "{:?}", r.late);
    assert!(r.clock.1 <= 1, "{:?}", r.clock);
    assert_eq!((r.drains, r.refills), (0, 0));
    let counted: usize = r.late.iter().sum();
    assert!(
        deeper(&r) * 100 < counted * (100 - NEARLY_ALL),
        "{:?}",
        r.late
    );
}

/// A game that keeps its time but for a late frame now and then: the clock
/// puts the spare in place before the first of them. The frame after one
/// late by less than a refresh, on time again, brings it back. One late by
/// more loses the game a refresh where it is the first in a while, and the
/// clock brings that back.
#[test]
fn at_2x_the_games_clock_keeps_the_spare_that_covers_late_frames() {
    let late = |late, every| {
        let game = Game {
            jitter: 0.0001,
            late,
            ..HELD_2X
        };
        queued_game(0, 0, 0, SPARE, every, game)
    };
    let seldom = HELD_2X.frames / LATE_SELDOM;
    for (by, every, lost) in [
        (LATE_BY_ONE, LATE_NOW_AND_THEN, 0),
        (LATE_BY_TWO, LATE_NOW_AND_THEN, 1),
        (LATE_BY_TWO, LATE_SELDOM, seldom),
    ] {
        let r = late(by, every);
        let what = format!("{by} late every {every}: {r:?}");
        assert_eq!(r.repeats, 0, "{what}");
        assert_eq!(r.clock, (0, 1 + lost), "{what}");
    }
}

/// Two minutes at 2x where Core Animation takes two refreshes more than the
/// drain takes it to: the floor rises, and only its probes repeat a frame.
#[test]
fn at_2x_the_floor_rises_where_the_clocks_empty_slots_repeat() {
    let game = Game {
        frames: 2 * TWO_MINUTES,
        ..HELD_2X
    };
    let r = queued_game(0, 0, 2, SPARE, 0, game);
    let misses = crate::pacing::drain::MISSES;
    assert_eq!(r.probe_wait, crate::pacing::drain::PROBE_MOST_WAIT);
    assert!(r.clock.0 > 0, "{:?}", r.clock);
    let (first, second) = (in_minute(&r, 0.0), in_minute(&r, 60.0));
    assert!(first <= (FIRST_MINUTE_PROBES * misses) as usize, "{first}");
    assert!(
        second <= (LATER_MINUTE_PROBES * misses) as usize,
        "{second}"
    );
}

use crate::pacing::late::LATELY;
use std::collections::BTreeSet;

use super::*;
use crate::pacing::handed::Handed;
use crate::pacing::sim::Random;

/// Reports real frame `frame`'s batch as the generator does: its first
/// encode, then one for each later generated frame; None ends
/// frame generation.
fn report(m: &mut Meter, frame: u64, generated: Option<u32>) {
    // Start number `frame` presented frame `frame`: the batch names it.
    m.start(frame, frame);
    match generated {
        Some(generated) => m.batch(frame, frame, generated, READY),
        None => m.ended(),
    }
    for _ in 1..generated.unwrap_or(0) {
        m.encoded();
    }
}

/// A fixed 144 Hz display, the commonest fixed refresh among gaming
/// monitors.
const REFRESH: f64 = 1.0 / 144.0;
/// When a batch was reported, where no present is held: any time will do.
const READY: f64 = 0.0;
/// Game frame time variation, one standard deviation.
const JITTER: f64 = 0.08;
/// How far shown times wander from one refresh to the next, in seconds: a
/// tenth of a microsecond, measured.
const WANDERS: f64 = 1e-7;
/// From `SIMULATION_START` to the batch's presents: the frame's CPU and GPU
/// work.
const WORK: f64 = 0.004;
const BATCHES: usize = 2000;
/// Core Animation's drawables per layer (`maximumDrawableCount` 3, as
/// D3DMetal leaves it).
const DRAWABLES: usize = 3;
/// A wider ring than a batch needs, to show the limits hold either way.
const RING_WIDE: usize = 6;

/// The ring for `generated` frames per batch: one slot per frame of the
/// batch, plus one being shown.
fn ring_for(generated: u32) -> usize {
    generated as usize + 2
}

/// One stretch of the game: `batches` real frames at `base` a second with
/// `generated` frames each, or each batch's count in turn from `pattern`
/// (dynamic frame generation). At batch `hitch` the game stalls `stall`
/// seconds once.
#[derive(Clone)]
struct Stage {
    base: f64,
    generated: u32,
    batches: usize,
    hitch: Option<usize>,
    stall: f64,
    pattern: Vec<u32>,
}

fn stage(base: f64, generated: u32, batches: usize) -> Stage {
    Stage {
        base,
        generated,
        batches,
        hitch: None,
        stall: 0.0,
        pattern: Vec::new(),
    }
}

#[derive(Debug, Default)]
struct Run {
    shown: usize,
    passed: usize,
    shared_refresh: usize,
    real_pushed: usize,
    /// Real frames shown before their content time plus L.
    real_early: usize,
    overflow: u32,
    most_in_ring: usize,
    drawables_held: i32,
    seconds: f64,
    first_delay: f64,
    last_delay: f64,
    worst_delay: f64,
    worst_lead: f64,
    // The last stage alone.
    last_shown: usize,
    last_shared: usize,
    last_seconds: f64,
    last_worst_lead: f64,
}

impl Run {
    fn rate(&self) -> f64 {
        self.shown as f64 / self.seconds
    }

    fn last_rate(&self) -> f64 {
        self.last_shown as f64 / self.last_seconds
    }
}

/// Runs `stages` through one meter with a ring of `ring` slots, on a
/// display that shows each scheduled frame at its slot. The game is held
/// as the shim holds it: each present waits for a free slot
/// ([`Meter::room_at`]), and a frame starts once the batch before it was
/// presented. With `anchored` false no frame was ever shown, so no phase
/// is known.
fn run(stages: &[Stage], ring: usize, anchored: bool) -> Run {
    let mut m = Meter::default();
    m.display(REFRESH);
    m.set_ring(ring);
    let mut random = Random::new(7);
    let mut r = Run::default();
    let mut t = 1.0;
    let phase = t - 0.5 * REFRESH;
    if anchored {
        m.shown(phase, false);
    }
    let mut on_screen: Vec<f64> = Vec::new();
    let mut refreshes = BTreeSet::new();
    let mut real_delays = Vec::new();
    let mut shown_times = Vec::new();
    let mut n = 0u64;
    let mut ready = t;
    for (i, s) in stages.iter().enumerate() {
        let last = i + 1 == stages.len();
        let began = t;
        for b in 0..s.batches {
            t += (1.0 + random.normal(JITTER)).max(0.2) / s.base;
            if s.hitch == Some(b) {
                t += s.stall;
            }
            t = t.max(ready);
            m.content(n, t);
            let mut now = t + WORK;
            let generated = if s.pattern.is_empty() {
                s.generated
            } else {
                s.pattern[b % s.pattern.len()]
            };
            report(&mut m, n, Some(generated));
            let mut real_slot = None;
            for k in 0..=generated {
                now = now.max(m.room_at(now));
                on_screen.sort_by(f64::total_cmp);
                while on_screen.first().is_some_and(|&at| at <= now) {
                    m.shown(on_screen.remove(0), true);
                }
                let d = m.present(now);
                // The last present of a batch is its real frame.
                let real = k == generated;
                assert_eq!(d.real, real, "batch {n}, present {k}");
                match d.what {
                    What::Dropped => unreachable!("no batch is drained"),
                    What::PassThrough => r.passed += 1,
                    What::PresentAt(at) => {
                        if !refreshes.insert(((at - phase) / REFRESH).round() as i64) {
                            r.shared_refresh += 1;
                            r.last_shared += usize::from(last);
                        }
                        r.last_shown += usize::from(last);
                        r.worst_lead = r.worst_lead.max(at - now);
                        if last {
                            r.last_worst_lead = r.last_worst_lead.max(at - now);
                        }
                        on_screen.push(at);
                        shown_times.push(at);
                        r.shown += 1;
                        if real {
                            if at < t + m.delay() - 1e-9 {
                                r.real_early += 1;
                            }
                            real_slot = Some(at);
                            if n > 0 {
                                real_delays.push(at - t);
                            }
                        }
                    }
                }
            }
            // The real frame's slot is where its own content time plus L, at
            // the earliest, puts it.
            if let Some(at) = real_slot
                && n > 0
                && at
                    > (t + m.delay()).max(now + crate::pacing::lead::FIRST_LEAD * REFRESH)
                        + REFRESH
                        + 1e-9
            {
                r.real_pushed += 1;
            }
            n += 1;
            ready = now;
        }
        if last {
            r.last_seconds = t - began;
        }
    }
    r.seconds = t - 1.0;
    r.overflow = m.overflow();
    r.most_in_ring = m.most_in_ring();
    // The presenter holds a drawable from its copy-out, at most a refresh
    // before its slot (the longest lead), until the slot.
    let mut edges: Vec<(f64, i32)> = shown_times
        .iter()
        .flat_map(|&at| [(at - REFRESH, 1), (at, -1)])
        .collect();
    edges.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut held = 0;
    for (_, step) in edges {
        held += step;
        r.drawables_held = r.drawables_held.max(held);
    }
    if real_delays.len() > 400 {
        let mean = |d: &[f64]| d.iter().sum::<f64>() / d.len() as f64;
        r.first_delay = mean(&real_delays[200..400]);
        r.last_delay = mean(&real_delays[real_delays.len() - 200..]);
        r.worst_delay = real_delays[200..].iter().copied().fold(0.0, f64::max);
    }
    r
}

fn steady(base: f64, generated: u32, ring: usize) -> Run {
    run(&[stage(base, generated, BATCHES)], ring, true)
}

#[test]
fn steady_batches_get_one_refresh_each_and_keep_every_real_frame() {
    for (base, generated, name) in [
        (58.0, 3, "4x/58"),
        (36.0, 3, "4x/36"),
        (72.0, 1, "2x/72"),
        (45.0, 2, "3x/45"),
    ] {
        for ring in [ring_for(generated), RING_WIDE] {
            let r = steady(base, generated, ring);
            let what = format!("{name}, ring of {ring}: {r:?}");
            assert_eq!(r.shared_refresh, 0, "{what}");
            let offered = base * f64::from(generated + 1);
            // Held to the display, the batches come one after another and
            // the queue, not the content time, places the real frame. Below
            // the display's rate only a jittered batch that comes early is
            // held and its real frame pushed a refresh: never a frame dropped
            // to make room.
            if offered < 144.0 {
                assert!(r.real_pushed * 10 < BATCHES, "{what}");
            }
            assert_eq!(r.real_early, 0, "{what}");
            assert_eq!(r.overflow, 0, "{what}");
            assert!(r.most_in_ring <= ring_for(generated), "{what}");
            // Frames scheduled a refresh or more ahead wait in the ring: a
            // batch's are there together.
            assert!(r.most_in_ring > 1, "{what}");
            assert!(
                r.drawables_held < DRAWABLES as i32,
                "one drawable always free: {what}"
            );
            assert!(r.rate() >= offered.min(144.0) * 0.9, "{what}");
        }
    }
}

#[test]
fn the_delay_stays_steady_and_bounded() {
    let r = steady(72.0, 1, ring_for(1));
    assert!(
        (r.last_delay - r.first_delay).abs() < REFRESH,
        "2x/72: {r:?}"
    );
    let r = steady(58.0, 3, ring_for(3));
    assert!(
        (r.last_delay - r.first_delay).abs() < REFRESH,
        "4x/58: {r:?}"
    );
    assert!(r.worst_delay < 0.1, "4x/58: {r:?}");
}

#[test]
fn without_a_shown_time_for_the_phase_every_present_passes_through() {
    let r = run(&[stage(72.0, 1, 50)], DRAWABLES, false);
    assert_eq!((r.passed, r.shown), (100, 0), "{r:?}");
}

#[test]
fn without_a_refresh_every_present_passes_through() {
    let mut m = Meter::default();
    m.shown(0.5, false);
    m.content(1, 1.0);
    report(&mut m, 1, Some(1));
    m.content(2, 1.02);
    report(&mut m, 2, Some(1));
    assert!(!m.active());
    assert_eq!(m.present(1.024).what, What::PassThrough);
}

/// A meter on a 144 Hz display with its phase known and one batch of
/// `generated` frames begun (frame 2 at 1.02 s, after frame 1 at 1.0 s).
fn begun(generated: Option<u32>) -> Meter {
    let mut m = Meter::default();
    m.display(REFRESH);
    m.set_ring(RING_WIDE);
    m.shown(0.5, false);
    m.content(1, 1.0);
    report(&mut m, 1, Some(0));
    m.present(1.004);
    m.content(2, 1.02);
    report(&mut m, 2, generated);
    m
}

/// The refresh `d` was placed at; None for a present passed through or
/// dropped.
fn at(d: Decision) -> Option<f64> {
    match d.what {
        What::PresentAt(at) => Some(at),
        What::PassThrough | What::Dropped => None,
    }
}

/// A present the meter did not pace, presented after frames scheduled up to
/// `last`: it takes the refresh after, never one before.
fn after(last: Option<f64>, d: Decision) {
    assert_eq!(at(d), last.map(|last| last + REFRESH), "{d:?}");
}

#[test]
fn a_present_beyond_the_batch_count_goes_after_the_batch() {
    let mut m = begun(Some(1));
    assert!(matches!(m.present(1.024).what, What::PresentAt(_)));
    let last = at(m.present(1.025));
    let pending = m.pending();
    let extra = m.present(1.026);
    after(last, extra);
    assert_eq!(extra.index, 3);
    assert!(!extra.real);
    assert_eq!(
        m.pending(),
        pending + 1,
        "scheduled, so pending until shown"
    );
}

/// Passed through while the window looks hidden, a present still goes
/// after the frames scheduled before it.
#[test]
fn a_present_passed_through_goes_after_the_frames_scheduled_before() {
    let mut m = begun(Some(1));
    m.present(1.024);
    let last = at(m.present(1.025)).unwrap_or(0.0);
    assert_eq!(m.behind_scheduled(1.026), What::PresentAt(last + REFRESH));
    assert_eq!(m.behind_scheduled(last + 1.0), What::PassThrough);
}

/// A shown frame puts the refreshes a hair before or after where the last
/// slot was placed. The earliest refresh the present could make is still
/// that slot's own, and it goes on the one after.
#[test]
fn a_present_passed_through_goes_after_the_last_frame_as_the_phase_wanders() {
    for off in [-WANDERS, WANDERS] {
        let mut m = begun(Some(1));
        m.present(1.024);
        let last = at(m.present(1.025)).unwrap_or(0.0);
        m.shown(last - REFRESH + off, true);
        let What::PresentAt(slot) = m.behind_scheduled(last - 0.75 * REFRESH) else {
            panic!("passed through before the frame at {last}");
        };
        assert!((slot - last - REFRESH - off).abs() < 1e-9, "{slot}, {last}");
    }
}

/// With the display's refresh lost, there is no grid: through at once.
#[test]
fn a_present_passed_through_without_a_known_refresh_goes_at_once() {
    let mut m = begun(Some(1));
    m.present(1.024);
    m.present(1.025);
    m.display(0.0);
    assert_eq!(m.behind_scheduled(1.026), What::PassThrough);
}

/// Unpaced, a present goes out at once once nothing scheduled is ahead of
/// it.
#[test]
fn an_unpaced_present_with_nothing_scheduled_ahead_passes_through() {
    let mut m = begun(Some(1));
    m.present(1.024);
    let last = at(m.present(1.025)).unwrap_or(0.0);
    let extra = m.present(last + 0.001);
    assert_eq!(extra.what, What::PassThrough);
}

/// An evaluation that failed reports no batch: D3DMetal still presents
/// the real frame, which must not be paced as part of the batch before,
/// and the next batch reported paces from its first frame again.
#[test]
fn a_batch_never_reported_carries_nothing_over() {
    let mut m = begun(Some(1));
    assert!(matches!(m.present(1.024).what, What::PresentAt(_)));
    assert!(matches!(m.present(1.025).what, What::PresentAt(_)));
    m.content(3, 1.04);
    m.start(3, 3);
    let unreported = m.present(1.044);
    assert!(!unreported.real);
    m.content(4, 1.06);
    report(&mut m, 4, Some(1));
    let first = m.present(1.064);
    assert!(matches!(first.what, What::PresentAt(_)), "{first:?}");
    assert_eq!((first.index, first.real), (1, false));
    let real = m.present(1.065);
    assert!(matches!(real.what, What::PresentAt(_)), "{real:?}");
    assert_eq!((real.index, real.real), (2, true));
}

/// Two meters fed the same batches, frame 3's content time known to one
/// only: the batch is paced by its estimate in the other, frame 2's time
/// plus the gap from frame 1's.
#[test]
fn a_batch_without_its_real_frames_content_time_is_paced_by_its_estimate() {
    let (mut known, mut unknown) = (begun(Some(1)), begun(Some(1)));
    for m in [&mut known, &mut unknown] {
        m.present(1.024);
        m.present(1.025);
    }
    known.content(3, 1.04);
    report(&mut known, 3, Some(1));
    report(&mut unknown, 3, Some(1));
    for t in [1.044, 1.045] {
        let (k, u) = (known.present(t), unknown.present(t));
        assert!(at(u).is_some() && at(u) == at(k), "{u:?} {k:?}");
    }
    // The batch after is paced from the estimate.
    unknown.content(4, 1.06);
    report(&mut unknown, 4, Some(1));
    assert!(at(unknown.present(1.064)).is_some());
}

/// A batch whose marker comes after its first present: that present is
/// placed by the estimate, the rest by the name, in order, and as a batch
/// named in time would be when the estimate was right.
#[test]
fn a_batch_named_after_its_first_present_is_paced_from_its_first() {
    let (mut early, mut late) = (begun(Some(1)), begun(Some(1)));
    for m in [&mut early, &mut late] {
        m.present(1.024);
        m.present(1.025);
        m.content(3, 1.04);
    }
    report(&mut early, 3, Some(1));
    late.batch(3, 3, 1, READY);
    let (e1, l1) = (early.present(1.044), late.present(1.044));
    assert_eq!(l1.frame, 0, "not named yet");
    late.start(3, 3);
    let (e2, l2) = (early.present(1.045), late.present(1.045));
    assert_eq!(l2.frame, 3);
    assert!(at(l1).is_some() && at(l1) == at(e1), "{l1:?} {e1:?}");
    assert!(at(l2) == at(e2) && at(l2) > at(l1), "{l2:?} {e2:?}");
}

/// The gap the estimate adds is measured between named frames only: an
/// estimated time never sets it.
#[test]
fn the_estimate_adds_the_gap_between_named_frames() {
    let mut m = begun(Some(1));
    m.present(1.024);
    m.present(1.025);
    // Frame 3 never named: estimated at 1.04. Frame 4 named at 1.07: the
    // gap stays 0.02, so frame 5 is estimated at 1.09, not 1.10.
    report(&mut m, 3, Some(1));
    m.present(1.044);
    m.present(1.045);
    m.content(4, 1.07);
    report(&mut m, 4, Some(1));
    m.present(1.074);
    m.present(1.075);
    m.batch(5, 5, 1, READY);
    let mut named = m.clone();
    named.content(5, 1.09);
    named.start(5, 5);
    let (u, n) = (m.present(1.094), named.present(1.094));
    assert!(at(u).is_some() && at(u) == at(n), "{u:?} {n:?}");
}

#[test]
fn a_batch_whose_count_is_not_known_passes_through() {
    let mut m = begun(None);
    let d = m.present(1.024);
    assert_eq!(d.what, What::PassThrough);
    assert!(
        d.real,
        "without a count the first present is taken as the real frame"
    );
}

#[test]
fn a_batch_whose_content_time_goes_back_goes_after_the_last() {
    for (time, why) in [(1.01, "an earlier time"), (1.02, "an equal time: no gap")] {
        let mut m = begun(Some(1));
        m.present(1.024);
        let last = at(m.present(1.025));
        m.content(3, time);
        report(&mut m, 3, Some(1));
        let d = m.present(1.03);
        assert!(last.is_some(), "{why}");
        after(last, d);
    }
}

#[test]
fn content_times_are_remembered_for_the_last_frames_only() {
    let mut m = Meter::default();
    m.display(REFRESH);
    m.set_ring(RING_WIDE);
    m.shown(0.5, false);
    let time = |frame: u64| 1.0 + frame as f64 / 72.0;
    m.content(1, time(1));
    for frame in 10..10 + FRAMES as u64 {
        m.content(frame, time(frame));
    }
    // Frame 1 aged out: the batch after its batch has no gap to divide.
    report(&mut m, 1, Some(1));
    report(&mut m, 10, Some(1));
    m.present(time(1) + WORK);
    m.present(time(1) + WORK);
    assert_eq!(m.present(time(10) + WORK).what, What::PassThrough);
    m.present(time(10) + WORK);
    // Frame 10 is the oldest kept.
    report(&mut m, 11, Some(1));
    assert!(matches!(
        m.present(time(11) + WORK).what,
        What::PresentAt(_)
    ));
}

#[test]
fn a_full_ring_drops_nothing_and_counts_the_frames_that_found_it_full() {
    let mut m = Meter::default();
    m.display(REFRESH);
    m.set_ring(1);
    m.shown(0.5, false);
    // 4x at a 36 base: the batch arrives at once, WORK after its start.
    let second = 1.0 + 1.0 / 36.0;
    let now = second + WORK;
    m.content(1, 1.0);
    report(&mut m, 1, Some(0));
    m.present(1.0 + WORK);
    m.content(2, second);
    report(&mut m, 2, Some(3));
    // The first generated frame waits in the one slot until its copy-out,
    // half a refresh before its refresh, so the others find it taken: the
    // game was not held (the wait ran out), yet each still gets a refresh
    // of its own, in order.
    let slots: Vec<f64> = (0..4)
        .map(|_| match m.present(now).what {
            What::PresentAt(at) => at,
            other => panic!("{other:?}"),
        })
        .collect();
    assert!(
        slots
            .windows(2)
            .all(|w| ((w[1] - w[0]) / REFRESH - 1.0).abs() < 1e-6),
        "{slots:?}"
    );
    assert_eq!(m.overflow(), 3, "the second, the third and the real frame");
    assert_eq!(m.pending(), 4);
}

#[test]
fn a_skipped_present_takes_its_place_in_the_batch() {
    let mut m = begun(Some(1));
    m.pass();
    let d = m.present(1.025);
    assert!(d.real, "{d:?}");
    assert_eq!(d.index, 2);
}

#[test]
fn shown_frames_free_their_pending_place_and_set_the_phase() {
    let mut m = begun(Some(1));
    let PresentAt(at) = m.present(1.024).what else {
        panic!("scheduled");
    };
    assert_eq!(m.pending(), 1);
    // A dropped drawable (time 0) frees its place but sets no phase.
    m.shown(0.0, true);
    assert_eq!(m.pending(), 0);
    m.shown(0.0, true);
    assert_eq!(m.pending(), 0, "never below zero");
    // An unscheduled one sets the phase and frees nothing.
    let PresentAt(_) = m.present(1.025).what else {
        panic!("scheduled");
    };
    m.shown(at + 0.001, false);
    assert_eq!(m.pending(), 1);
    m.content(3, 1.04);
    report(&mut m, 3, Some(1));
    let PresentAt(next) = m.present(1.044).what else {
        panic!("scheduled");
    };
    let phase = ((next - (at + 0.001)) / REFRESH).fract();
    assert!(phase.min(1.0 - phase) < 1e-6, "on the new phase: {next}");
}

use What::PresentAt;

#[test]
fn content_faster_than_the_display_stays_within_the_lead_limit() {
    // 2x at an uncapped 300 base: more real frames than refreshes.
    let r = steady(300.0, 1, ring_for(1));
    assert!(r.worst_lead <= MOST_BATCHES * 2.0 * REFRESH + 1e-9, "{r:?}");
    assert!(r.rate() >= 0.9 * 144.0, "{r:?}");
    assert_eq!(r.shared_refresh, 0, "{r:?}");
}

#[test]
fn generation_off_passes_every_present_through() {
    let r = steady(300.0, 0, ring_for(0));
    assert_eq!((r.passed, r.shown), (BATCHES, 0), "{r:?}");
}

#[test]
fn an_uncapped_stage_without_generation_does_not_run_the_next_stage_ahead() {
    let r = run(
        &[stage(300.0, 0, 600), stage(36.0, 3, BATCHES)],
        ring_for(3),
        true,
    );
    assert!(
        r.last_worst_lead <= MOST_BATCHES * 4.0 * REFRESH + 1e-9,
        "{r:?}"
    );
    assert!(r.last_rate() >= 0.9 * 144.0, "{r:?}");
    assert_eq!(r.last_shared, 0, "{r:?}");
}

#[test]
fn generation_turned_off_keeps_order_until_the_last_scheduled_frame() {
    let mut m = begun(Some(3));
    for _ in 0..4 {
        m.present(1.024);
    }
    m.content(3, 1.03);
    report(&mut m, 3, Some(0));
    // The batch before is still ahead on screen: this one is scheduled
    // after it, not passed through ahead of it.
    let d = m.present(1.034);
    let PresentAt(at) = d.what else {
        panic!("scheduled after the frames still ahead: {d:?}");
    };
    // Once they are shown it passes through.
    m.content(4, at + 0.01);
    report(&mut m, 4, Some(0));
    assert_eq!(m.present(at + 0.014).what, What::PassThrough);
}

#[test]
fn a_stall_does_not_set_the_steady_delay() {
    let stalled = Stage {
        hitch: Some(100),
        stall: 0.15,
        ..stage(36.0, 3, BATCHES)
    };
    let r = run(&[stage(36.0, 3, 400), stalled], ring_for(3), true);
    assert!(r.worst_lead <= MOST_BATCHES * 4.0 * REFRESH + 1e-9, "{r:?}");
    assert!(r.last_rate() >= 0.9 * 144.0, "{r:?}");
}

#[test]
fn the_first_batch_after_a_change_of_count_keeps_the_larger_counts_lead_limit() {
    let mut m = begun(Some(3));
    let four = m.most_lead();
    for _ in 0..4 {
        m.present(1.024);
    }
    m.content(3, 1.03);
    report(&mut m, 3, Some(0));
    assert_eq!(m.most_lead(), four, "the old pace's frames are still ahead");
    m.content(4, 1.04);
    report(&mut m, 4, Some(0));
    assert!(m.most_lead() < four, "then the new count's alone");
    m.content(5, 1.05);
    report(&mut m, 5, Some(3));
    assert_eq!(m.most_lead(), four, "a larger new count sets it at once");
}

#[test]
fn a_change_of_count_starts_a_new_delay() {
    let mut m = begun(Some(3));
    for _ in 0..4 {
        m.present(1.03);
    }
    assert!(m.delay() > 0.0);
    m.content(3, 1.05);
    report(&mut m, 3, Some(3));
    assert!(m.delay() > 0.0, "the same count keeps L");
    for _ in 0..4 {
        m.present(1.055);
    }
    m.content(4, 1.07);
    report(&mut m, 4, Some(1));
    assert_eq!(m.delay(), 0.0, "a new count drops L");
}

#[test]
fn counts_changing_between_stages_keep_every_real_frame() {
    for (from, to, name) in [
        (
            stage(36.0, 3, 400),
            stage(72.0, 1, BATCHES),
            "4x/36 then 2x/72",
        ),
        (
            stage(72.0, 1, 400),
            stage(36.0, 3, BATCHES),
            "2x/72 then 4x/36",
        ),
    ] {
        let r = run(&[from, to], ring_for(3), true);
        assert!(r.last_rate() >= 0.9 * 144.0, "{name}: {r:?}");
        assert_eq!(r.last_shared, 0, "{name}: {r:?}");
    }
}

#[test]
fn dynamic_counts_from_the_generator_keep_every_real_frame() {
    let dynamic = Stage {
        pattern: vec![3, 3, 2, 3, 1, 3, 3, 3, 2, 2, 3, 1],
        ..stage(36.0, 3, BATCHES)
    };
    let r = run(&[stage(36.0, 3, 400), dynamic], ring_for(3), true);
    assert_eq!(r.last_shared, 0, "{r:?}");
}

#[test]
fn short_batches_do_not_overrule_the_generators_count() {
    // Two batches in a row bring one present fewer: an evaluation failed,
    // so its frame was never encoded nor presented. Each still ends at its
    // real frame, and the full batch after them has its real frame last:
    // the places come from the generator's encodes, not from the count.
    let mut m = begun(Some(3));
    for _ in 0..4 {
        m.present(1.024);
    }
    let mut t = 1.02;
    for frame in 3..9 {
        t += 1.0 / 36.0;
        m.content(frame, t);
        let short = frame >= 7;
        m.start(frame, frame);
        m.batch(frame, frame, 3, READY);
        for _ in 0..if short { 1 } else { 2 } {
            m.encoded();
        }
        let places: Vec<bool> = (0..if short { 3 } else { 4 })
            .map(|_| m.present(t + WORK).real)
            .collect();
        assert_eq!(places.last(), Some(&true), "frame {frame}");
    }
    t += 1.0 / 36.0;
    m.content(9, t);
    report(&mut m, 9, Some(3));
    let places: Vec<bool> = (0..4).map(|_| m.present(t + WORK).real).collect();
    assert_eq!(places, [false, false, false, true]);
}

#[test]
fn the_meter_is_active_once_it_has_a_refresh_and_a_phase() {
    let mut m = Meter::default();
    assert!(!m.active());
    m.display(REFRESH);
    assert_eq!(m.refresh(), REFRESH);
    assert!(!m.active());
    m.shown(0.0, false);
    assert!(!m.active(), "a dropped drawable sets no phase");
    m.shown(0.5, false);
    assert!(m.active());
    m.display(0.0);
    assert!(!m.active());
}

/// A meter on a 100 Hz grid through 0.5 with one batch of `generated`
/// frames begun: the frame before at 1.0, this one at `current`.
fn on_100_hz(generated: u32, current: f64) -> Meter {
    let mut m = Meter::default();
    m.display(0.01);
    m.set_ring(RING_WIDE);
    m.shown(0.5, false);
    m.content(1, 1.0);
    report(&mut m, 1, Some(0));
    m.present(1.0);
    m.content(2, current);
    report(&mut m, 2, Some(generated));
    m
}

fn slot_of(d: Decision) -> Option<f64> {
    match d.what {
        PresentAt(at) => Some((at * 1000.0).round() / 1000.0),
        _ => None,
    }
}

#[test]
fn a_refresh_whose_copy_out_has_begun_is_missed() {
    // 1.03's copy-out began at 1.025, half a refresh before it: the first
    // refresh a present at 1.026 can make is 1.04.
    let mut m = on_100_hz(3, 1.02);
    assert_eq!(slot_of(m.present(1.026)), Some(1.04));
    let mut m = on_100_hz(3, 1.02);
    assert_eq!(
        slot_of(m.present(1.024)),
        Some(1.03),
        "1.03's copy-out is ahead"
    );
    // A measured lead of 7 ms: 1.03's copy-out began at 1.023.
    let mut m = on_100_hz(3, 1.02);
    m.set_ahead(0.007);
    assert_eq!(slot_of(m.present(1.024)), Some(1.04));
}

#[test]
fn every_frame_of_a_late_batch_keeps_a_refresh_and_the_real_frame_goes_last() {
    // 4x with every frame due at once: the third generated frame reaches
    // 1.06, the real frame's own slot, so the real frame takes the next
    // refresh rather than a generated frame being dropped.
    let mut m = on_100_hz(3, 1.02);
    let slots: Vec<Option<f64>> = (0..4).map(|_| slot_of(m.present(1.0295))).collect();
    assert_eq!(slots, [Some(1.04), Some(1.05), Some(1.06), Some(1.07)]);
}

/// The slots of `m`'s next `n` presents at 1.0295 and when their copy-outs
/// start, in milliseconds past 1 s.
fn slots_and_copies(m: &mut Meter, n: usize) -> Vec<(f64, f64)> {
    let ms = |t: f64| ((t - 1.0) * 1e6).round() / 1e3;
    (0..n)
        .map(|_| {
            let slot = at(m.present(1.0295)).expect("placed");
            (ms(slot), ms(m.copy_at()))
        })
        .collect()
}

#[test]
fn a_frame_whose_refresh_is_taken_is_copied_out_for_it_behind_the_one_there() {
    // 4x with every frame late: the first and the second are both due at
    // 1.04, so the second goes on 1.05 and pushes the third and the real
    // frame, both due there. Copy-outs start half a refresh ahead.
    let mut m = on_100_hz(3, 1.02);
    assert_eq!(
        slots_and_copies(&mut m, 4),
        [(40.0, 35.0), (50.0, 35.0), (60.0, 45.0), (70.0, 45.0)]
    );
}

#[test]
fn a_frame_with_a_refresh_free_before_it_is_copied_out_for_its_slot_alone() {
    // Capped at 80 a second on 100 Hz: the second frame is due at 1.05, but
    // the pace puts it on 1.06. Core Animation would show it on 1.05, were
    // it there. The third follows it on the next refresh.
    let mut m = on_100_hz(3, 1.02);
    m.set_target(Some(80.0));
    assert_eq!(
        slots_and_copies(&mut m, 3),
        [(40.0, 35.0), (60.0, 55.0), (70.0, 55.0)]
    );
}

#[test]
fn a_frame_behind_another_is_known_when_the_phase_wanders() {
    // The grid's phase, a shown time, comes 3 microseconds later: the third
    // frame's slot is that much more than a refresh after the second's.
    let mut m = on_100_hz(3, 1.02);
    assert_eq!(slots_and_copies(&mut m, 2), [(40.0, 35.0), (50.0, 35.0)]);
    m.shown(1.030_003, true);
    assert_eq!(slots_and_copies(&mut m, 1), [(60.003, 45.003)]);
}

#[test]
fn copy_outs_stay_in_order_when_the_lead_grows() {
    // The second frame shares the first's refresh: a millisecond more lead
    // would have it copied out first.
    let mut m = on_100_hz(3, 1.02);
    assert_eq!(slots_and_copies(&mut m, 1), [(40.0, 35.0)]);
    m.set_ahead(0.006);
    assert_eq!(slots_and_copies(&mut m, 2), [(50.0, 35.0), (60.0, 44.0)]);
}

#[test]
fn a_frame_copied_out_sooner_lets_the_game_run_no_further_ahead() {
    // As above: the third and the fourth frame are copied out at 1.045 and
    // 1.055, a refresh before a copy-out for their slots.
    let mut m = on_100_hz(3, 1.02);
    m.set_ring(2);
    slots_and_copies(&mut m, 4);
    let room = m.room_at(1.0455);
    assert!((room - 1.055).abs() < 1e-9, "{room}");
}

#[test]
fn the_game_is_held_once_a_batch_waits_in_the_ring() {
    // 3x due at once on 100 Hz: three frames wait (copied out at 1.035,
    // 1.045, 1.055); the next may go once the first copy-out leaves room.
    let mut m = on_100_hz(2, 1.02);
    m.set_ring(4);
    assert_eq!(m.room_at(1.0295), 1.0295, "room for the batch");
    for _ in 0..3 {
        m.present(1.0295);
    }
    let room = m.room_at(1.0295);
    assert!((room - 1.035).abs() < 1e-9, "{room}");
    assert_eq!(m.room_at(1.036), 1.036, "room after the first copy-out");
    // A ring smaller than the batch holds the game at its own size.
    let mut m = on_100_hz(2, 1.02);
    m.set_ring(2);
    m.present(1.0295);
    m.present(1.0295);
    assert!((m.room_at(1.0295) - 1.035).abs() < 1e-9);
}

#[test]
fn content_times_keep_the_newest_frames_across_gaps_and_repeats() {
    // Frames far apart in number and time, three windows' worth, each sent
    // twice: one insert adds at most one entry, so the newest FRAMES stay.
    let mut m = Meter::default();
    let count = 3 * FRAMES as u64;
    for k in 0..count {
        let frame = k * 1000;
        let t = k as f64 * 5.0;
        m.content(frame, t);
        m.content(frame, t);
        assert!(m.times.len() <= FRAMES, "{}", m.times.len());
    }
    assert_eq!(m.times.len(), FRAMES);
    assert_eq!(
        m.times.first_key_value(),
        Some((
            &((count - FRAMES as u64) * 1000),
            &((count - FRAMES as u64) as f64 * 5.0)
        ))
    );
}

#[test]
fn a_delay_of_half_a_second_lasts_until_one_frame_comes_on_time() {
    let mut m = on_100_hz(3, 1.02);
    m.need(0.5, 1);
    assert_eq!(m.delay(), 0.5);
    assert_eq!(slot_of(m.present(1.0295)), Some(1.04));
    assert!(m.delay() < 0.04, "{}", m.delay());
    assert_eq!(
        slot_of(m.present(1.0295)),
        Some(1.05),
        "then a refresh apart"
    );
    assert_eq!(m.restarts(), 0);
}

#[test]
fn a_slot_past_the_lead_limit_starts_the_delay_again() {
    // Three 4x batches at once at 1.0295 on 100 Hz: two spans are 80 ms, so
    // the frame for 1.11 is one too many. It still follows the one before.
    let mut m = on_100_hz(3, 1.02);
    for k in 0..3 {
        if k > 0 {
            m.content(2 + k, 1.02 + 0.04 * k as f64);
            report(&mut m, 2 + k, Some(3));
        }
        for _ in 0..4 {
            assert_eq!(m.restarts(), 0);
            let at = slot_of(m.present(1.0295));
            if at > Some(1.1) {
                assert_eq!(at, Some(1.11));
                assert_eq!((m.restarts(), m.delay()), (1, 0.0));
                return;
            }
        }
    }
    panic!("never past the limit");
}

/// L after frames that needed delays of `needs`, in turn, each of a 4x
/// batch of its own on 100 Hz: a batch's span is 40 ms.
fn delay_after(needs: &[f64]) -> f64 {
    let mut m = on_100_hz(3, 1.02);
    for (batch, &need) in (0..).zip(needs) {
        m.need(need, batch);
    }
    m.delay()
}

#[test]
fn a_batch_late_by_itself_leaves_l_as_it_was() {
    let (usual, later, latest) = (0.02, 0.03, 0.04);
    assert_eq!(delay_after(&[usual, usual, latest, usual]), usual);
    // As much as two of them need.
    assert_eq!(delay_after(&[usual, latest, usual, later, usual]), later);
    // However many of its frames are.
    let mut m = on_100_hz(3, 1.02);
    for (need, batch) in [
        (usual, 1),
        (usual, 2),
        (later, 3),
        (latest, 3),
        (later, 3),
        (usual, 4),
    ] {
        m.need(need, batch);
    }
    assert_eq!(m.delay(), usual);
    m.need(later, 5);
    assert_eq!(m.delay(), later);
}

#[test]
fn a_first_batch_has_the_delay_its_latest_frame_needs() {
    let mut m = on_100_hz(3, 1.02);
    for need in [0.02, 0.03, 0.01] {
        m.need(need, 1);
    }
    assert_eq!(m.delay(), 0.03);
}

#[test]
fn l_takes_a_late_frame_up_to_a_batch_past_the_least_needed() {
    // However long the game's frames take: it is no hitch by itself.
    for usual in [0.01, 0.05, 0.12] {
        let late = usual + 0.04;
        let needs = [usual, usual, late, late, usual];
        assert_eq!(delay_after(&needs), late, "{usual}");
        let hitch = usual + 0.041;
        let needs = [usual, usual, hitch, hitch, usual];
        assert_eq!(delay_after(&needs), usual, "{usual}");
    }
}

/// [`on_100_hz`] in a 4x batch, 40 ms on screen, after real frames `gaps`
/// apart, with nothing learned yet of the delay they need.
fn after_gaps(gaps: &[f64]) -> Meter {
    let mut m = on_100_hz(3, 1.02);
    let mut t = 1.02;
    for (frame, gap) in (3..).zip(gaps) {
        for _ in 0..4 {
            m.present(t);
        }
        t += gap;
        m.content(frame, t);
        report(&mut m, frame, Some(3));
    }
    m.needs.clear();
    m
}

#[test]
fn a_batch_lasts_as_long_as_the_games_frame_where_that_is_longer() {
    let hitch = [&[0.03; GAPS - 1][..], &[0.5]].concat();
    let slower = |frames: usize| [&[0.03; GAPS][..], &vec![0.1; frames]].concat();
    for (gaps, span, why) in [
        (vec![0.03; GAPS], 0.04, "the game fills the display"),
        (vec![0.1; GAPS], 0.1, "it does not"),
        (vec![0.1, 0.03, 0.1], 0.04, "as fast as its shortest frame"),
        (hitch, 0.04, "one long frame"),
        (slower(GAPS - 1), 0.04, "a few long frames"),
        (slower(GAPS), 0.1, "slower for good"),
    ] {
        let mut m = after_gaps(&gaps);
        let lead = MOST_BATCHES * span;
        assert!((m.most_lead() - lead).abs() < 1e-9, "{why}: the lead");
        m.need(0.02, 1);
        m.need(0.02 + span, 2);
        m.need(0.02 + span, 3);
        assert_eq!(m.delay(), 0.02 + span, "{why}: a frame's own delay");
        m.need(0.021 + span, 4);
        m.need(0.021 + span, 5);
        assert_eq!(m.delay(), 0.02 + span, "{why}: a hitch");
    }
}

/// At 4x on 100 Hz a batch and a frame more take 50 ms on screen.
#[test]
fn a_game_fills_the_display_when_a_frame_more_in_each_batch_would() {
    for (gaps, cap, fills, why) in [
        (vec![], None, true, "nothing known yet"),
        (vec![0.049; GAPS], None, true, "just fast enough"),
        (vec![0.051; GAPS], None, false, "a little too slow"),
        (
            vec![0.04; GAPS],
            Some(120.0),
            true,
            "a cap above the display",
        ),
        (vec![0.04; GAPS], Some(80.0), false, "a cap below it"),
    ] {
        let mut m = after_gaps(&gaps);
        m.set_target(cap);
        assert_eq!(m.fills(3), fills, "{why}");
    }
}

/// A batch's frames come together once its real frame is done, so its first
/// generated frame, the earliest in content, needs the longest delay: most
/// of a game's frame time more than its real frame.
#[test]
fn every_frame_keeps_its_moment_however_much_faster_the_display_is() {
    for (hz, base, generated) in [
        (340.0, 36.0, 3),
        (340.0, 72.0, 1),
        (240.0, 45.0, 2),
        (144.0, 20.0, 3),
        (144.0, 36.0, 3),
    ] {
        let what = format!("{generated} generated at {base} a second on {hz} Hz");
        let (refresh, frame) = (1.0 / hz, 1.0 / base);
        let mut m = Meter::default();
        m.display(refresh);
        m.set_ring(ring_for(generated));
        m.shown(0.5, false);
        for n in 0..4 * RECENT as u64 {
            let t = 1.0 + n as f64 * frame;
            m.content(n, t);
            report(&mut m, n, Some(generated));
            for k in 0..=generated {
                let now = t + WORK + f64::from(k) * 0.0002;
                assert_eq!(m.room_at(now), now, "{what}: never held");
                let d = m.present(now);
                // The first batch has no gap to divide, and L is learned
                // from the first few.
                if n < RECENT as u64 {
                    continue;
                }
                let content = t - frame + frame * f64::from(k + 1) / f64::from(generated + 1);
                let off = at(d).expect("paced") - content - m.delay();
                assert!(
                    (-1e-9..refresh).contains(&off),
                    "{what}: frame {k} of batch {n} {off} s off"
                );
            }
        }
        assert_eq!(m.restarts(), 0, "{what}");
    }
}

#[test]
fn a_hitch_among_the_first_frames_is_left_out_once_one_comes_on_time() {
    assert_eq!(delay_after(&[0.1]), 0.1, "nothing to tell it by");
    assert_eq!(delay_after(&[0.1, 0.11, 0.05]), 0.05);
}

#[test]
fn a_game_whose_frames_take_longer_for_good_is_followed() {
    let after = |frames: usize| {
        let mut needs = vec![0.02; 50];
        needs.extend(vec![0.08; frames]);
        delay_after(&needs)
    };
    assert_eq!(after(RECENT - 1), 0.02, "a long hitch so far");
    assert_eq!(after(RECENT), 0.08);
    // To the delay its slowest frames need, though the newest needs less.
    let mut needs = vec![0.02; 50];
    needs.extend([0.1, 0.08].repeat(RECENT / 2));
    assert_eq!(delay_after(&needs), 0.1);
}

/// The least delay needed moves a refresh, from 20 to 30 ms and back, and
/// the limit with it, from 60 to 70 ms: a hitch's 65 ms is past the one and
/// not the other.
#[test]
fn a_hitchs_frame_left_out_once_stays_out() {
    let mut m = on_100_hz(3, 1.02);
    let mut batches = 0..;
    let mut need = |m: &mut Meter, need| {
        m.need(need, batches.next().expect("endless"));
    };
    for late in [0.03, 0.03, 0.02, 0.065, 0.065] {
        need(&mut m, late);
    }
    for least in [0.03, 0.02, 0.03, 0.02] {
        for n in 0..RECENT {
            need(&mut m, least);
            assert_eq!(m.delay(), 0.03, "frame {n} at {least}");
        }
    }
}

#[test]
fn a_game_whose_frames_take_less_drops_the_old_delay_at_once() {
    let mut needs = vec![0.08; 50];
    needs.push(0.02);
    assert_eq!(delay_after(&needs), 0.02);
}

#[test]
fn a_frame_takes_the_refresh_after_the_lasts_when_the_phase_moves() {
    // The second frame is placed at 1.05. Then the refreshes come at 1.0466
    // and 1.0566, as on another display: the frame shows at the one nearest
    // its slot, and the next at the one after.
    let mut m = on_100_hz(3, 1.02);
    assert_eq!(slot_of(m.present(1.0295)), Some(1.04));
    assert_eq!(slot_of(m.present(1.0295)), Some(1.05));
    m.shown(1.0366, true);
    let slot = at(m.present(1.0295)).expect("placed");
    assert!((slot - 1.0566).abs() < 1e-9, "{slot}");
}

#[test]
fn a_frame_a_refresh_after_the_last_leaves_none_empty_as_the_phase_wanders() {
    // The first frame came late: its time is a refresh, 1.04. The second's
    // own, 1.045, is before the next. That one comes a hair before 1.05, and
    // a refresh after the first's time is past it.
    let mut m = on_100_hz(3, 1.02);
    assert_eq!(slot_of(m.present(1.0295)), Some(1.04));
    m.shown(1.03 - WANDERS, true);
    assert_eq!(slot_of(m.present(1.0295)), Some(1.05));
}

#[test]
fn a_cap_at_half_the_refresh_rate_takes_every_other_refresh_as_the_phase_wanders() {
    // 50 a second on 100 Hz, the first frame's time a refresh.
    let mut m = on_100_hz(3, 1.02);
    m.set_target(Some(50.0));
    for (n, off) in [0.0, -WANDERS, WANDERS, -WANDERS].into_iter().enumerate() {
        m.shown(1.03 + off, true);
        assert_eq!(slot_of(m.present(1.0295)), Some(1.04 + 0.02 * n as f64));
    }
}

/// How much shorter the display's refresh is than the one told: three
/// millionths, as measured on a display of 144 Hz.
const SHORTER: f64 = 3e-6;

/// A steady 2x game on a display told as 100 Hz: 2000 refreshes in a row
/// with a frame each, over which the refreshes told come 60 microseconds
/// late.
#[test]
fn slots_stay_on_the_displays_refreshes_while_every_one_gets_a_frame() {
    let refresh = 0.01 * (1.0 - SHORTER);
    let own = |n: i32| 1.02 + f64::from(n) * refresh;
    let mut m = on_100_hz(1, own(0));
    m.shown(own(0), false);
    for batch in 0..1000 {
        let start = own(2 * batch);
        if batch > 0 {
            let frame = 2 + batch as u64;
            m.content(frame, start);
            report(&mut m, frame, Some(1));
        }
        for n in 2 * batch + 1..=2 * batch + 2 {
            let slot = at(m.present(start + 0.002)).expect("placed");
            assert!((slot - own(n)).abs() < 1e-6, "{n}: {slot}, {}", own(n));
            m.shown(own(n - 2), true);
        }
    }
}

#[test]
fn the_meter_tells_the_batch_it_is_in() {
    let m = on_100_hz(3, 1.02);
    assert_eq!(m.generated(), 3);
    assert_eq!(m.current(), Some(1.02));
    let mut m = m;
    report(&mut m, 9, None);
    assert_eq!(m.generated(), 0, "unknown counts as none");
    assert_eq!(m.current(), None, "no content time for frame 9");
}

/// The real frame presented after the next batch's first encode, as
/// D3DMetal does while the game is held (a batch's presents read
/// `A1 A2 A3`, then the next batch's report, then its real frame): it stays
/// its own batch's real frame, and the next batch's frames follow it.
#[test]
fn a_real_frame_presented_after_the_next_batch_began_stays_in_its_batch() {
    let mut m = begun(Some(3));
    let generated: Vec<_> = (0..3).map(|_| m.present(1.024)).collect();
    assert!(
        generated
            .iter()
            .all(|d| !d.real && matches!(d.what, What::PresentAt(_)))
    );
    m.content(3, 1.05);
    report(&mut m, 3, Some(3));
    let real = m.present(1.044);
    assert_eq!(
        (real.index, real.real, real.frame),
        (4, true, 2),
        "{real:?}"
    );
    assert!(matches!(real.what, What::PresentAt(_)), "{real:?}");
    let next: Vec<_> = (0..4).map(|_| m.present(1.06)).collect();
    let places: Vec<_> = next.iter().map(|d| (d.index, d.real, d.frame)).collect();
    assert_eq!(
        places,
        [(1, false, 3), (2, false, 3), (3, false, 3), (4, true, 3)]
    );
    assert!(next.iter().all(|d| matches!(d.what, What::PresentAt(_))));
    assert!(m.pacing());
}

/// Batches reported while the real frame they wait for never comes: past
/// [`MOST_QUEUED`] the oldest begins, so the meter never falls further
/// behind the generator.
#[test]
fn past_the_most_batches_waiting_the_oldest_begins() {
    let mut m = begun(Some(1));
    m.present(1.024);
    for frame in 3..3 + MOST_QUEUED as u64 {
        m.content(frame, 1.0 + frame as f64 / 50.0);
        report(&mut m, frame, Some(1));
    }
    assert_eq!(m.present(1.03).frame, 2, "still waiting for its real frame");
    let mut m = begun(Some(1));
    m.present(1.024);
    for frame in 3..4 + MOST_QUEUED as u64 {
        m.content(frame, 1.0 + frame as f64 / 50.0);
        report(&mut m, frame, Some(1));
    }
    let d = m.present(1.03);
    assert_eq!((d.frame, d.index), (3, 1), "{d:?}");
}

/// Batch `n` (from 2, [`on_100_hz`]'s) of a 2x game whose real frames begin
/// `gap` apart from 1.02 on, presented `work` after its own began: the
/// slots of its two frames.
fn next_batch(m: &mut Meter, n: u64, gap: f64, work: f64) -> [Option<f64>; 2] {
    let t = 1.02 + gap * (n - 2) as f64;
    batch_at(m, n, t, t + work)
}

/// Batch `n` of a 2x game, its real frame begun at `t` and both frames
/// presented at `now`: their slots.
fn batch_at(m: &mut Meter, n: u64, t: f64, now: f64) -> [Option<f64>; 2] {
    if n > 2 {
        m.content(n, t);
        report(m, n, Some(1));
    }
    std::array::from_fn(|_| slot_of(m.present(now)))
}

/// A game held to the display begins its frames at about one place between
/// two refreshes. Those begun a little later than the rest are ready for the
/// same refresh, and shown at it.
#[test]
fn frames_begun_a_little_later_wait_no_refresh_more() {
    let mut m = on_100_hz(1, 1.02);
    for n in 2..60 {
        let begins = 1.02 + 0.02 * (n - 2) as f64;
        let later = if n % 3 == 0 { 0.0003 } else { 0.0 };
        let t = begins + later;
        let slots = batch_at(&mut m, n, t, t + 0.004);
        let expected = [0.01, 0.02].map(|on| Some(((begins + on) * 1000.0).round() / 1000.0));
        assert_eq!(slots, expected, "batch {n}");
    }
}

/// The delay the frames of a 2x game that fills two of three refreshes at
/// 100 Hz need: 4 ms from its start to its presents, the copy-out's 5 ms
/// lead, and the 15 ms its generated frame's time is before its own.
const TWO_OF_THREE: f64 = 0.024;

/// A meter after batches 2 to 9 of that game.
fn two_of_three() -> Meter {
    let mut m = on_100_hz(1, 1.02);
    for n in 2..10 {
        next_batch(&mut m, n, 0.03, 0.004);
    }
    assert!((m.delay() - TWO_OF_THREE).abs() < 1e-9, "{}", m.delay());
    m
}

#[test]
fn a_frame_in_time_for_the_refresh_after_the_lasts_needs_no_longer_delay() {
    // Its generated frame is ready 1 ms before that refresh's copy-out.
    let mut m = two_of_three();
    for n in 10..14 {
        next_batch(&mut m, n, 0.03, 0.0049);
        assert!((m.delay() - TWO_OF_THREE).abs() < 1e-9, "{}", m.delay());
    }
    // Too late for it, it leaves a refresh without a new frame: two such
    // batches have the delay they need.
    let late = 0.0011;
    next_batch(&mut m, 14, 0.03, 0.004 + late);
    assert!((m.delay() - TWO_OF_THREE).abs() < 1e-9, "{}", m.delay());
    next_batch(&mut m, 15, 0.03, 0.004 + late);
    assert!(
        (m.delay() - TWO_OF_THREE - late).abs() < 1e-9,
        "{}",
        m.delay()
    );
}

#[test]
fn the_first_frame_of_a_new_count_sets_the_delay_though_in_time() {
    let mut m = two_of_three();
    let t = 1.02 + 0.03 * 8.0;
    m.content(10, t);
    report(&mut m, 10, Some(2));
    m.present(t + 0.004);
    // A third of the gap after the frame before: 20 ms before its own.
    assert!((m.delay() - 0.029).abs() < 1e-9, "{}", m.delay());
}

/// A refilled 4x batch's frames are fifths of its gap apart, not fourths:
/// its first is due sooner, by 4 ms in a gap of 80.
#[test]
fn a_refilled_batchs_frames_have_the_delay_they_need() {
    let mut m = on_100_hz(3, 1.02);
    let mut batch = |n: u64, refill: bool| {
        let t = 1.02 + 0.08 * (n - 2) as f64;
        if n > 2 {
            m.content(n, t);
            report(&mut m, n, Some(3));
        }
        if refill {
            assert!(m.ask(Ask::Refill));
            m.encoded();
        }
        for _ in 0..4 + u32::from(refill) {
            m.present(t + 0.004);
        }
        m.delay()
    };
    // 4 ms to the presents, 5 ms of lead and three fourths of the gap, once
    // the game is known to take that long for its frames.
    let known = 3 + GAPS as u64;
    let usual = (2..=known).map(|n| batch(n, false)).last().expect("some");
    assert!((usual - 0.069).abs() < 1e-9, "{usual}");
    let one = batch(known + 1, true);
    assert!((one - 0.069).abs() < 1e-9, "one batch alone: {one}");
    let two = batch(known + 2, true);
    assert!((two - 0.073).abs() < 1e-9, "{two}");
}

/// The times of a capped game's frames less those they are due at, from one
/// presented 15 ms late on, whose first refresh to make is 20 ms after its
/// time: 2x on 100 Hz, 50 frames a second.
fn late_under_a_cap(sleeps: bool, frames: usize) -> Vec<f64> {
    let mut m = on_100_hz(1, 1.02);
    m.set_target(Some(50.0));
    if sleeps {
        m.set_sleeps();
    }
    let mut late = Vec::new();
    for n in 2.. {
        let t = 1.02 + 0.04 * (n - 2) as f64;
        if n > 2 {
            m.content(n, t);
            report(&mut m, n, Some(1));
        }
        let now = t + if n == 10 { 0.02 } else { 0.005 };
        for content in [t - 0.02, t] {
            m.present(now);
            if n >= 10 {
                late.push(m.ideal.expect("placed") - content - m.delay());
            }
        }
        if late.len() >= frames {
            break;
        }
    }
    late
}

#[test]
fn a_late_frame_under_a_cap_is_caught_up_with_a_little_at_each_after_it() {
    let late = late_under_a_cap(true, 40);
    let mut expected = late[0];
    assert!((expected - 0.02).abs() < 1e-9, "{late:?}");
    for (n, &late) in late.iter().enumerate() {
        assert!((late - expected).abs() < 1e-9, "frame {n}: {late}");
        expected = (expected - (1.0 - CATCH_UP) * 0.02).max(0.0);
    }
    assert_eq!(expected, 0.0, "on time again");
}

#[test]
fn a_game_held_at_its_presents_alone_keeps_a_whole_pace_under_a_cap() {
    let late = late_under_a_cap(false, 40);
    assert!(late.iter().all(|l| (l - 0.02).abs() < 1e-9), "{late:?}");
}

#[test]
fn with_no_cap_no_two_frames_are_less_than_a_refresh_apart() {
    let mut m = on_100_hz(3, 1.02);
    m.set_sleeps();
    let mut last = None;
    for _ in 0..4 {
        m.present(1.026);
        let time = m.ideal.expect("placed");
        if let Some(last) = last {
            assert!(time - last > 0.01 - 1e-9, "{}", time - last);
        }
        last = Some(time);
    }
}

/// How late the game's frames are known to be ([`Meter::latest`]) once a
/// 2x game that fills 100 Hz, known for [`RECENT`] frames, has batch 30
/// presented `late` after its time, the first `held` of it held for a slot.
fn known_late(late: f64, held: f64) -> (Meter, u32) {
    let mut m = on_100_hz(1, 1.02);
    for n in 2..30 {
        next_batch(&mut m, n, 0.02, 0.004);
    }
    assert_eq!(m.latest(), 0);
    let now = 1.02 + 0.02 * 28.0 + 0.004 + late;
    m.held(now - held, now);
    batch_at(&mut m, 30, 1.02 + 0.02 * 28.0, now);
    let latest = m.latest();
    (m, latest)
}

#[test]
fn the_games_late_frames_are_known_in_refreshes() {
    assert_eq!(known_late(0.0, 0.0).1, 0);
    assert_eq!(known_late(0.01, 0.0).1, 1);
    assert_eq!(known_late(0.03, 0.0).1, 3);
    assert_eq!(known_late(0.03, 0.03).1, 0, "held for a slot, not late");
    // As many as wait in the ring and in Core Animation's queue.
    let most = RING_WIDE as u32 + super::DRAWABLES;
    assert_eq!(known_late(0.01 * f64::from(most), 0.0).1, most);
    assert_eq!(known_late(0.01 * f64::from(most + 1), 0.0).1, 0);
}

/// How many frames of a 4x game that fills 100 Hz go by before one 30 ms
/// late is known to be, its third batch refilled or not: all of [`WINDOW`]
/// batches where none is.
fn frames_until_known(refilled: bool) -> usize {
    let mut m = on_100_hz(3, 1.02);
    let mut frames = 0;
    for n in 2..2 + WINDOW as u64 {
        let t = 1.02 + 0.04 * (n - 2) as f64;
        if n > 2 {
            m.content(n, t);
            report(&mut m, n, Some(3));
        }
        let refill = refilled && n == 4;
        if refill {
            assert!(m.ask(Ask::Refill));
            m.encoded();
        }
        for place in 0..4 + u32::from(refill) {
            let mut late = m.clone();
            late.present(t + 0.034);
            if late.latest() > 0 {
                return frames;
            }
            m.present(t + 0.004);
            frames += usize::from(!refill || place != 3);
        }
    }
    frames
}

#[test]
fn a_refills_extra_frame_tells_nothing_of_the_game() {
    // The first frame has none before it to count from.
    assert_eq!(frames_until_known(false), RECENT + 1);
    assert_eq!(frames_until_known(true), RECENT + 1);
}

#[test]
fn a_new_count_forgets_the_late_frames() {
    let (mut m, late) = known_late(0.02, 0.0);
    assert_eq!(late, 2);
    m.content(31, 1.02 + 0.02 * 29.0);
    report(&mut m, 31, Some(2));
    assert_eq!(m.latest(), 0);
}

#[test]
fn another_refresh_forgets_the_late_frames() {
    let (mut m, late) = known_late(0.02, 0.0);
    assert_eq!(late, 2);
    m.display(m.refresh());
    assert_eq!(m.latest(), 2, "told the same again");
    m.display(2.0 * m.refresh());
    assert_eq!(m.latest(), 0);
}

/// L is what two batches of the last [`WINDOW`] frames needed, and stays
/// until neither of the two is among them.
#[test]
fn the_delay_keeps_the_last_window_of_needs() {
    let mut needs = vec![0.01; WINDOW + 1];
    needs[..2].fill(0.02);
    assert_eq!(delay_after(&needs), 0.02, "one is of the last WINDOW");
    needs.push(0.01);
    assert_eq!(delay_after(&needs), 0.01, "now none is");
}

/// A batch reported before the `PRESENT_START` that names it (NGX does
/// not order the two): it is named once that start comes, before its
/// first frame is placed, and paced.
#[test]
fn a_batch_named_by_a_start_that_comes_after_its_report_is_paced() {
    let mut m = begun(Some(1));
    m.present(1.024);
    m.present(1.025);
    m.content(30, 1.04);
    m.batch(3, 3, 1, READY);
    m.start(3, 30);
    let d = m.present(1.044);
    assert_eq!(d.frame, 30);
    assert!(matches!(d.what, What::PresentAt(_)), "{d:?}");
}

/// Batches named by the frame before their own, as those counted after a
/// frame presented without a batch are: the delay learned is a frame longer,
/// so each of their frames is shown where its own name would put it.
#[test]
fn batches_named_a_frame_behind_are_shown_at_their_own_times() {
    const GENERATED: u32 = 3;
    /// 4x just under the display's 144 a second, so no refresh and content
    /// time fall together.
    const BASE: f64 = 35.0;
    let slots = |behind: u64| {
        let mut m = Meter::default();
        m.display(REFRESH);
        m.set_ring(ring_for(GENERATED));
        m.shown(1.0, false);
        let mut slots = Vec::new();
        for n in 1..=3 * WINDOW as u64 {
            let mut now = 1.0 + n as f64 / BASE;
            m.content(n, now);
            m.start(n, n);
            m.batch(n, n - behind, GENERATED, READY);
            now += WORK;
            for k in 0..=GENERATED {
                if (1..GENERATED).contains(&k) {
                    m.encoded();
                }
                now = now.max(m.room_at(now));
                slots.push(at(m.present(now)));
            }
        }
        // Past the frames both runs learn their delay from.
        (m.delay(), slots.split_off(2 * WINDOW))
    };
    let ((own, own_slots), (behind, behind_slots)) = (slots(0), slots(1));
    assert!((behind - own - 1.0 / BASE).abs() < 1e-6, "{own} {behind}");
    for (n, (own, behind)) in own_slots.iter().zip(&behind_slots).enumerate() {
        let apart = own.zip(*behind).map(|(own, behind)| (own - behind).abs());
        assert!(apart.is_some_and(|s| s < 1e-6), "{n}: {own:?} {behind:?}");
    }
}

/// A batch whose start has not come when its frames are presented has no
/// frame: it is paced by its estimated content time.
#[test]
fn a_batch_whose_start_never_came_is_paced_by_its_estimate() {
    let mut m = begun(Some(1));
    m.present(1.024);
    m.present(1.025);
    m.content(3, 1.04);
    m.batch(3, 3, 1, READY);
    let d = m.present(1.044);
    assert_eq!(d.frame, 0, "{d:?}");
    assert!(at(d).is_some(), "paced by its estimate: {d:?}");
}

/// Only the frames of the last [`MOST_STARTS`] starts are kept.
#[test]
fn only_the_last_starts_name_batches() {
    let mut m = begun(Some(1));
    m.present(1.024);
    m.present(1.025);
    m.content(3, 1.04);
    m.start(3, 3);
    for number in 4..4 + MOST_STARTS as u64 {
        m.start(number, number);
    }
    m.batch(3, 3, 1, READY);
    assert_eq!(m.present(1.044).frame, 0, "start 3 aged out");
    let mut m = begun(Some(1));
    m.present(1.024);
    m.present(1.025);
    m.content(3, 1.04);
    for number in 3..3 + MOST_STARTS as u64 {
        m.start(number, number);
    }
    m.batch(3, 3, 1, READY);
    assert_eq!(m.present(1.044).frame, 3, "start 3 is the oldest kept");
}

/// The traced order: batch 120 is reported while 119's frames are still
/// presented; then 119's real frame; then batch 121 is reported before the
/// next present. That present is batch 120's first, not 121's: a batch
/// waiting goes first, whatever the current batch has presented.
#[test]
fn a_batch_reported_after_the_real_frame_waits_behind_the_one_queued() {
    let mut m = begun(Some(3));
    m.present(1.024);
    m.content(3, 1.05);
    report(&mut m, 3, Some(3));
    for _ in 1..4 {
        m.present(1.03);
    }
    m.content(4, 1.08);
    report(&mut m, 4, Some(3));
    let next: Vec<_> = (0..8).map(|_| m.present(1.09)).collect();
    let places: Vec<_> = next.iter().map(|d| (d.frame, d.index, d.real)).collect();
    assert_eq!(
        places,
        [
            (3, 1, false),
            (3, 2, false),
            (3, 3, false),
            (3, 4, true),
            (4, 1, false),
            (4, 2, false),
            (4, 3, false),
            (4, 4, true)
        ]
    );
}

#[test]
fn a_hold_for_a_slot_is_left_out_of_the_delay() {
    // Place 1 of 4 shows 1.005's content. Presented at 1.026 it can be
    // shown from 1.031, half a refresh later: a need of 26 ms, unheld.
    let mut m = on_100_hz(3, 1.02);
    assert_eq!(slot_of(m.present(1.026)), Some(1.04));
    assert!((m.delay() - 0.026).abs() < 1e-9, "{}", m.delay());
    // Held 10 ms for a slot, it would have come at 1.016: the delay is
    // 16 ms, though the frame still takes 1.04.
    let mut m = on_100_hz(3, 1.02);
    m.held(1.016, 1.026);
    assert_eq!(slot_of(m.present(1.026)), Some(1.04));
    assert!((m.delay() - 0.016).abs() < 1e-9, "{}", m.delay());
    // The frames behind it waited with it: place 2 (1.01) at 1.026 would
    // have come at 1.016 too, and place 3 (1.015), itself held from 1.028
    // to 1.032, 14 ms sooner than it did, at 1.018. Both needs are less.
    assert_eq!(slot_of(m.present(1.026)), Some(1.05));
    m.held(1.028, 1.032);
    assert_eq!(slot_of(m.present(1.032)), Some(1.06));
    assert!((m.delay() - 0.016).abs() < 1e-9, "{}", m.delay());
}

/// A meter on 100 Hz with batch 1 presented and the delay each frame needs
/// read back: batch 2's (3 generated), its real frame started at 1.02,
/// `ready` when it was reported.
fn need_of_place_1(ready: f64, holds: &[(f64, f64)]) -> f64 {
    let mut m = Meter::default();
    m.display(0.01);
    m.set_ring(RING_WIDE);
    m.shown(0.5, false);
    m.content(1, 1.0);
    report(&mut m, 1, Some(0));
    m.present(1.0);
    m.content(2, 1.02);
    m.start(2, 2);
    m.batch(2, 2, 3, ready);
    for &(from, until) in holds {
        m.held(from, until);
    }
    m.present(1.046);
    m.delay()
}

#[test]
fn a_hold_counts_from_when_its_batch_was_reported() {
    // Place 1 (1.005) presented at 1.046 can be shown from 1.051: 46 ms.
    let need = need_of_place_1(1.03, &[]);
    assert!((need - 0.046).abs() < 1e-9, "{need}");
    // A present held from 1.02 to 1.04 held a batch reported at 1.03 only
    // from then on: 10 ms.
    let need = need_of_place_1(1.03, &[(1.02, 1.04)]);
    assert!((need - 0.036).abs() < 1e-9, "{need}");
    // One over before it was reported held it not at all.
    let need = need_of_place_1(1.03, &[(1.0, 1.02)]);
    assert!((need - 0.046).abs() < 1e-9, "{need}");
}

#[test]
fn a_batch_reported_while_the_one_before_is_held_leaves_that_hold_out() {
    let mut m = on_100_hz(3, 1.02);
    // Batch 2's first present, held from 1.02 to 1.05 while batch 3 was
    // reported at 1.03: 20 ms of the hold are batch 3's too.
    m.content(3, 1.04);
    m.start(3, 3);
    m.batch(3, 3, 3, 1.03);
    for _ in 1..3 {
        m.encoded();
    }
    m.held(1.02, 1.05);
    for _ in 0..4 {
        m.present(1.05);
    }
    // The needs of batch 2, presented at 1.05 and held 30 ms, are the
    // largest at place 1: 1.025 less 1.005.
    assert!((m.delay() - 0.02).abs() < 1e-9, "{}", m.delay());
    // Batch 3's place 1 (1.025) presented at 1.066 would have come at 1.046
    // and could be shown from 1.051: 26 ms, not the 46 it took.
    m.needs.clear();
    m.present(1.066);
    assert!((m.delay() - 0.026).abs() < 1e-9, "{}", m.delay());
}

/// Place 1 of [`on_100_hz`]'s 2x batch, its content time 1.01, asked for at
/// `asked` and presented at `now`, with the refreshes up to 1.05 taken: how
/// many refreshes past its own it goes.
fn pushed_of_place_1(m: &mut Meter, asked: f64, now: f64) -> u32 {
    m.queue_placed(1.05, 1.045);
    m.held(asked, now);
    assert_eq!(slot_of(m.present(now)), Some(1.06));
    (m.pushed() / 0.01).round() as u32
}

#[test]
fn a_hold_hides_none_of_the_games_lead() {
    // Asked for at 1.026 it can make 1.04, and at 1.016, 1.03: held or not,
    // and however long.
    for (asked, now, pushed) in [
        (1.026, 1.026, 2),
        (1.016, 1.016, 3),
        (1.016, 1.026, 3),
        (1.016, 1.036, 3),
    ] {
        let mut m = on_100_hz(1, 1.02);
        let read = pushed_of_place_1(&mut m, asked, now);
        assert_eq!(read, pushed, "asked for at {asked}, presented at {now}");
    }
}

#[test]
fn a_frame_that_waits_for_its_delay_is_pushed_from_there_alone() {
    // The frames before needed 30.5 ms: its own refresh is 1.05, held or
    // not.
    for asked in [1.026, 1.016] {
        let mut m = on_100_hz(1, 1.02);
        m.need(0.0305, 0);
        m.need(0.0305, 1);
        assert_eq!(pushed_of_place_1(&mut m, asked, 1.026), 1);
    }
}

#[test]
fn a_frames_push_leaves_the_holds_of_the_presents_before_out() {
    // Place 1 was held for 9 ms: place 2, held for 2 ms of its own or not at
    // all, as Cuvee's own extra frame, could have made 1.04.
    for hold in [Some(1.032), None] {
        let mut m = on_100_hz(1, 1.02);
        pushed_of_place_1(&mut m, 1.015, 1.024);
        if let Some(asked) = hold {
            m.held(asked, 1.034);
        }
        assert_eq!(slot_of(m.present(1.034)), Some(1.07));
        assert_eq!((m.pushed() / 0.01).round(), 3.0, "held from {hold:?}");
    }
}

/// How many refreshes past its own the real frame presented at `now` goes, in
/// a 2x game that fills 100 Hz and was `told` these refreshes before its
/// second batch. Its batch's generated frame was held 9 ms, itself only 2,
/// and the refreshes up to 30 ms after its time were taken.
fn pushed_behind_a_hold(told: &[f64], now: f64) -> f64 {
    let mut m = on_100_hz(1, 1.02);
    for &refresh in told {
        m.display(refresh);
    }
    let t = now - 0.024;
    let n = 2 + ((t - 1.02) / 0.02).round() as u64;
    for before in 2..n {
        next_batch(&mut m, before, 0.02, 0.004);
    }
    if n > 2 {
        m.content(n, t);
        report(&mut m, n, Some(1));
    }
    m.queue_placed(t + 0.03, t + 0.025);
    m.held(t - 0.005, t + 0.004);
    m.present(t + 0.004);
    m.held(t + 0.022, now);
    assert!(slot_of(m.present(now)).is_some());
    (m.pushed() / 0.01).round()
}

#[test]
fn lately_after_a_change_of_refresh_a_push_counts_every_hold() {
    // Asked for 22 ms after its time it could have made 30, and 13 after it,
    // with the frame before it not held either, 20. It goes 50 after it.
    let (own, every) = (2.0, 3.0);
    let batch_2 = 1.02 + 0.024;
    let pushed = pushed_behind_a_hold(&[], batch_2);
    assert_eq!(pushed, own, "the first one told");
    let pushed = pushed_behind_a_hold(&[0.01], batch_2);
    assert_eq!(pushed, own, "the same told again");
    assert_eq!(pushed_behind_a_hold(&[0.02, 0.01], batch_2), every);
    let pushed = pushed_behind_a_hold(&[0.0, 0.01], batch_2);
    assert_eq!(pushed, every, "by way of none");
    // From the first frame presented after the change on.
    let until = 1.02 + 0.004 + LATELY;
    assert_eq!(pushed_behind_a_hold(&[0.02, 0.01], until - 0.02), every);
    assert_eq!(pushed_behind_a_hold(&[0.02, 0.01], until), own);
}

/// A batch's frames come together and go one a refresh: each counts from the
/// one before it, and only the refreshes taken before the batch push it.
#[test]
fn a_batchs_own_frames_push_none_of_each_other() {
    for (taken, pushed) in [(None, 0.0), (Some(1.05), 2.0)] {
        for refill in [false, true] {
            let mut m = on_100_hz(3, 1.02);
            if let Some(slot) = taken {
                m.queue_placed(slot, slot);
            }
            if refill {
                assert!(m.ask(Ask::Refill));
                m.encoded();
            }
            for index in 0..4 + u32::from(refill) {
                m.present(1.0295);
                let read = (m.pushed() / 0.01).round();
                assert_eq!(read, pushed, "present {index}, {taken:?} taken");
            }
        }
    }
}

#[test]
fn a_late_frame_is_not_pushed() {
    let mut m = on_100_hz(1, 1.02);
    assert_eq!(pushed_of_place_1(&mut m, 1.052, 1.052), 0);
}

#[test]
fn a_frame_with_no_time_of_its_own_is_not_pushed() {
    let mut m = on_100_hz(1, 1.02);
    assert_eq!(pushed_of_place_1(&mut m, 1.026, 1.026), 2);
    m.present(1.026);
    // Past the batch's real frame: it goes behind the last, as it comes.
    assert_eq!(slot_of(m.present(1.026)), Some(1.08));
    assert_eq!(m.pushed(), 0.0);
}

/// On 100 Hz, batch 1 named and presented, then batch 2 (3 generated)
/// reported before the marker that names it.
fn unnamed_on_100_hz() -> Meter {
    let mut m = Meter::default();
    m.display(0.01);
    m.set_ring(RING_WIDE);
    m.shown(0.5, false);
    m.content(1, 1.0);
    report(&mut m, 1, Some(0));
    m.present(1.0);
    m.content(2, 1.02);
    m.batch(2, 2, 3, READY);
    for _ in 1..3 {
        m.encoded();
    }
    m
}

/// With no gap measured yet there is nothing to estimate by: the batch is
/// paced once its marker names it.
#[test]
fn a_batch_with_no_gap_yet_is_paced_once_named() {
    let mut m = unnamed_on_100_hz();
    assert!(!m.pacing());
    m.start(2, 2);
    assert!(m.pacing());
    assert_eq!(slot_of(m.present(1.026)), Some(1.04));
}

#[test]
fn another_batchs_marker_does_not_name_this_one() {
    let mut m = unnamed_on_100_hz();
    m.start(3, 3);
    assert!(!m.pacing());
    assert_eq!(m.present(1.026).frame, 0);
}

/// Batch 2 of [`begun`] at 4x presented in full, and batch 3 reported a
/// gap of four refreshes later.
fn after_a_4x_batch() -> Meter {
    let mut m = begun(Some(3));
    for k in 0..4 {
        m.present(1.024 + 0.001 * f64::from(k));
    }
    m.content(3, 1.02 + 4.0 * REFRESH);
    report(&mut m, 3, Some(3));
    m
}

/// The decisions for batch 3's four presents.
fn batch_3(m: &mut Meter) -> Vec<Decision> {
    (0..4)
        .map(|k| m.present(1.05 + 0.001 * f64::from(k)))
        .collect()
}

#[test]
fn a_drained_batch_shows_its_generated_frames_at_thirds_and_drops_its_last() {
    let mut plain = after_a_4x_batch();
    let mut drained = plain.clone();
    assert!(drained.ask(Ask::Drain));
    let gap = 4.0 * REFRESH;
    for k in 1..=2 {
        let (content, _) = drained.content_of(k, false).unwrap();
        assert!((content - (1.02 + gap * f64::from(k) / 3.0)).abs() < 1e-9);
        let (content, _) = plain.content_of(k, false).unwrap();
        assert!((content - (1.02 + gap * f64::from(k) / 4.0)).abs() < 1e-9);
    }
    let (p, d) = (batch_3(&mut plain), batch_3(&mut drained));
    assert!(p.iter().all(|d| at(*d).is_some()), "{p:?}");
    assert!(at(d[0]).is_some() && at(d[1]).is_some());
    assert_eq!(d[2].what, What::Dropped);
    assert!(!d[2].real && d[3].real);
    assert_eq!(at(d[3]), at(p[3]), "the real frame keeps its refresh");
}

#[test]
fn a_drained_batch_passed_through_still_drops_its_last_generated_frame() {
    let mut m = after_a_4x_batch();
    assert!(m.ask(Ask::Drain));
    let what: Vec<What> = (0..4).map(|_| m.pass().what).collect();
    assert_eq!(
        what,
        [
            What::PassThrough,
            What::PassThrough,
            What::Dropped,
            What::PassThrough
        ]
    );
}

#[test]
fn a_drain_called_off_shows_every_frame() {
    let mut plain = after_a_4x_batch();
    let mut m = plain.clone();
    assert!(m.ask(Ask::Drain));
    assert!(!m.ask(Ask::Nothing));
    assert_eq!(batch_3(&mut m), batch_3(&mut plain));
}

#[test]
fn a_batch_of_one_generated_frame_is_never_drained() {
    let mut m = begun(Some(1));
    assert!(!m.ask(Ask::Drain), "the batch begun");
    report(&mut m, 3, Some(1));
    assert!(!m.ask(Ask::Drain), "a batch waiting");
    assert!(!m.drained());
}

#[test]
fn a_batch_waiting_behind_the_current_is_drained_when_it_begins() {
    let mut m = begun(Some(3));
    m.content(3, 1.02 + 4.0 * REFRESH);
    report(&mut m, 3, Some(3));
    assert!(m.ask(Ask::Drain));
    assert!(!m.drained(), "batch 2 is not");
    for k in 0..4 {
        m.present(1.024 + 0.001 * f64::from(k));
    }
    assert_eq!(batch_3(&mut m)[2].what, What::Dropped);
}

#[test]
fn a_batch_whose_frame_to_drop_is_presented_is_not_drained() {
    let mut m = after_a_4x_batch();
    for k in 0..3 {
        m.present(1.05 + 0.001 * f64::from(k));
    }
    assert!(!m.ask(Ask::Drain));
    assert!(m.present(1.054).real);
}

/// The decisions for batch 3's `n` presents.
fn batch_3_of(m: &mut Meter, n: u32) -> Vec<Decision> {
    (0..n)
        .map(|k| m.present(1.05 + 0.001 * f64::from(k)))
        .collect()
}

#[test]
fn a_refilled_batch_shows_an_extra_frame_at_fifths_on_the_slot_before_it() {
    let mut plain = after_a_4x_batch();
    let mut refilled = plain.clone();
    assert!(refilled.ask(Ask::Refill));
    assert!(refilled.refilled());
    // The extra frame is encoded with the last generated frame.
    refilled.encoded();
    let gap = 4.0 * REFRESH;
    for k in 1..=4 {
        let (content, _) = refilled.content_of(k, false).unwrap();
        assert!((content - (1.02 + gap * f64::from(k) / 5.0)).abs() < 1e-9);
    }
    let (p, r) = (batch_3(&mut plain), batch_3_of(&mut refilled, 5));
    assert!(r.iter().all(|d| at(*d).is_some()), "{r:?}");
    assert!(r[..4].iter().all(|d| !d.real) && r[4].real, "{r:?}");
    assert_eq!(
        r[3].index, r[3].generated,
        "the extra frame is the last generated"
    );
    assert_eq!(
        at(r[3]),
        at(r[2]),
        "the extra frame shares the slot before it"
    );
    assert_eq!(at(r[4]), at(p[3]), "the real frame keeps its slot");
}

#[test]
fn a_refills_extra_frame_stays_with_the_frame_before_it_when_the_phase_moves() {
    let mut m = after_a_4x_batch();
    assert!(m.ask(Ask::Refill));
    m.encoded();
    let last = batch_3_of(&mut m, 3).pop().and_then(at).unwrap_or(0.0);
    // The refreshes come a fifth of one earlier: the frame before it shows
    // at the one nearest its slot.
    let moved = last - 0.2 * REFRESH;
    m.shown(moved - 2.0 * REFRESH, true);
    let extra = at(m.present(1.053)).expect("placed");
    assert!((extra - moved).abs() < 1e-9, "{extra}, {moved}");
}

/// When each of the game's own presents of batch 3 and batch 4 may go,
/// presented as soon as there is room; batch 3 is refilled or not.
fn presents_with_room(refill: bool) -> Vec<f64> {
    let mut m = after_a_4x_batch();
    m.set_ring(RING_WIDE);
    if refill {
        assert!(m.ask(Ask::Refill));
        // The extra frame is encoded with the last generated frame.
        m.encoded();
    }
    let (mut now, mut went) = (1.05, Vec::new());
    let mut present = |m: &mut Meter, own: bool| {
        if own {
            now = f64::max(now, m.room_at(now));
            went.push(now);
        }
        m.present(now)
    };
    for k in 0..3 {
        assert!(!present(&mut m, true).real, "present {k}");
    }
    if refill {
        // Cuvee presents it, right after the game's last generated frame.
        assert!(!present(&mut m, false).real);
    }
    assert!(present(&mut m, true).real);
    m.content(4, 1.02 + 8.0 * REFRESH);
    report(&mut m, 4, Some(3));
    for k in 0..4 {
        assert_eq!(present(&mut m, true).real, k == 3, "present {k}");
    }
    went
}

#[test]
fn a_refills_extra_frame_holds_the_game_no_longer() {
    let without = presents_with_room(false);
    assert!(
        without.windows(2).any(|w| w[1] - w[0] > REFRESH / 2.0),
        "the game is held: {without:?}"
    );
    assert_eq!(presents_with_room(true), without);
}

#[test]
fn a_refill_called_off_shows_the_batch_as_always() {
    let mut plain = after_a_4x_batch();
    let mut m = plain.clone();
    assert!(m.ask(Ask::Refill));
    assert!(!m.ask(Ask::Nothing));
    assert!(!m.refilled());
    assert_eq!(batch_3(&mut m), batch_3(&mut plain));
}

#[test]
fn a_batch_whose_last_generated_frame_is_presented_is_not_refilled() {
    let mut m = after_a_4x_batch();
    for k in 0..3 {
        m.present(1.05 + 0.001 * f64::from(k));
    }
    assert!(!m.ask(Ask::Refill));
    assert!(m.present(1.054).real);
}

#[test]
fn a_batch_is_drained_or_refilled_never_both() {
    let mut m = after_a_4x_batch();
    assert!(m.ask(Ask::Drain));
    assert!(!m.ask(Ask::Refill));
    assert!(m.drained() && !m.refilled());
    let mut m = after_a_4x_batch();
    assert!(m.ask(Ask::Refill));
    assert!(!m.ask(Ask::Drain));
    assert!(m.refilled() && !m.drained());
}

#[test]
fn a_batch_waiting_behind_the_current_is_refilled_when_it_begins() {
    let mut m = begun(Some(3));
    m.content(3, 1.02 + 4.0 * REFRESH);
    report(&mut m, 3, Some(3));
    assert!(m.ask(Ask::Refill));
    assert!(!m.refilled(), "batch 2 is not");
    m.encoded();
    for k in 0..4 {
        m.present(1.024 + 0.001 * f64::from(k));
    }
    let r = batch_3_of(&mut m, 5);
    assert!(m.refilled());
    assert!(!r[3].real && r[4].real, "{r:?}");
}

#[test]
fn a_second_ask_leaves_the_batch_as_asked() {
    let mut m = after_a_4x_batch();
    assert!(m.ask(Ask::Drain));
    assert!(m.ask(Ask::Drain), "still drained");
    assert!(!m.ask(Ask::Refill), "not refilled as well");
    assert!(m.drained());
}

#[test]
fn a_refilled_batch_begun_after_waiting_keeps_l() {
    let mut m = on_100_hz(3, 1.02);
    m.content(3, 1.06);
    report(&mut m, 3, Some(3));
    assert!(m.ask(Ask::Refill));
    // Place 1 (1.005) presented at 1.04 needs 40 ms.
    for _ in 0..4 {
        m.present(1.04);
    }
    assert!((m.delay() - 0.04).abs() < 1e-9, "{}", m.delay());
    // Batch 3 begins at its first present, whose frame (1.028) needs 32.
    m.present(1.055);
    assert!(m.refilled(), "batch 3 begun");
    assert!((m.delay() - 0.04).abs() < 1e-9, "a refill is no new count");
}

/// The place, whether it is the real frame, and the real frame named, of
/// each decision.
fn places(batch: &[Decision]) -> Vec<(u32, bool, u64)> {
    batch.iter().map(|d| (d.index, d.real, d.frame)).collect()
}

#[test]
fn a_refilled_batch_whose_extra_frame_is_lost_keeps_the_later_batches_in_step() {
    let mut m = after_a_4x_batch();
    assert!(m.ask(Ask::Refill));
    // The extra frame is encoded with the last generated frame.
    m.encoded();
    let generated = batch_3_of(&mut m, 3);
    assert!(
        generated.iter().all(|d| !d.real && d.generated == 4),
        "{generated:?}"
    );
    // Its turn comes, and it is not there to present.
    assert!(m.extra_lost());
    assert!(!m.refilled());
    assert_eq!(m.generated(), 3);
    let real = m.present(1.053);
    assert!(real.real, "the present after is the batch's real frame");
    assert_eq!((real.index, real.generated, real.frame), (4, 3, 3));
    // Every batch after is counted from its own first present.
    for (n, frame) in (4..7).enumerate() {
        m.content(frame, 1.02 + (8.0 + 4.0 * n as f64) * REFRESH);
        report(&mut m, frame, Some(3));
        let batch: Vec<Decision> = (0..4)
            .map(|k| m.present(1.08 + 0.03 * n as f64 + 0.001 * f64::from(k)))
            .collect();
        assert_eq!(
            places(&batch),
            [
                (1, false, frame),
                (2, false, frame),
                (3, false, frame),
                (4, true, frame)
            ]
        );
    }
}

#[test]
fn an_extra_frame_lost_before_it_was_encoded_leaves_the_batchs_own_frames() {
    let mut m = after_a_4x_batch();
    assert!(m.ask(Ask::Refill));
    batch_3_of(&mut m, 3);
    assert!(m.extra_lost());
    assert!(m.present(1.053).real);
}

#[test]
fn a_batchs_own_frames_leave_a_refills_extra_frame_out() {
    let mut m = after_a_4x_batch();
    assert_eq!((m.generated(), m.own_generated()), (3, 3));
    let mut drained = m.clone();
    assert!(drained.ask(Ask::Drain));
    assert_eq!((drained.generated(), drained.own_generated()), (3, 3));
    assert!(m.ask(Ask::Refill));
    assert_eq!((m.generated(), m.own_generated()), (4, 3));
    // Called off, the batch is as it came.
    assert!(!m.ask(Ask::Nothing));
    assert_eq!((m.generated(), m.own_generated()), (3, 3));
}

#[test]
fn only_a_refilled_batch_loses_an_extra_frame() {
    let mut plain = after_a_4x_batch();
    let mut m = plain.clone();
    assert!(!m.extra_lost());
    assert_eq!(batch_3(&mut m), batch_3(&mut plain));
    let mut drained = after_a_4x_batch();
    assert!(drained.ask(Ask::Drain));
    assert!(!drained.extra_lost());
    assert!(drained.drained(), "a drained batch stays drained");
    assert_eq!(batch_3(&mut drained)[2].what, What::Dropped);
}

#[test]
fn a_batch_is_drainable_from_two_generated_frames() {
    assert_eq!(
        [0, 1, 2, 3].map(drainable),
        [false, false, true, true],
        "with one generated frame only its real frame would be left"
    );
}

/// What a present shows.
#[derive(Clone, Copy, Debug)]
enum Shows {
    /// The generated frame of this place, told.
    Generated(u32),
    /// The batch's real frame, told.
    Real,
    /// A frame of the game's, told nothing.
    Untold,
    /// A refilled batch's extra frame, Cuvee's own.
    Extra,
}

/// A 4x batch presented as it was made.
const WHOLE: [Shows; 4] = [
    Shows::Generated(1),
    Shows::Generated(2),
    Shows::Generated(3),
    Shows::Real,
];

/// Presents that show `shows`, told as frames of batch `batch`.
fn told(m: &mut Meter, batch: u64, shows: &[Shows]) -> Vec<(Lost, Decision)> {
    shows
        .iter()
        .enumerate()
        .map(|(k, shows)| {
            let lost = match *shows {
                Shows::Generated(index) => m.handed(Some(Handed::Generated { batch, index })),
                Shows::Real => m.handed(Some(Handed::Real { batch })),
                Shows::Untold => m.handed(None),
                Shows::Extra => Lost::default(),
            };
            (lost, m.present(1.05 + 0.001 * k as f64))
        })
        .collect()
}

/// The places of `presents`, and whether each is a real frame.
fn told_places(presents: &[(Lost, Decision)]) -> Vec<(u32, bool)> {
    presents.iter().map(|(_, d)| (d.index, d.real)).collect()
}

/// `presents` lost nothing.
fn nothing_lost(presents: &[(Lost, Decision)]) -> bool {
    presents.iter().all(|(lost, _)| *lost == Lost::default())
}

/// The places of a 4x batch presented as it was made.
const WHOLE_PLACES: [(u32, bool); 4] = [(1, false), (2, false), (3, false), (4, true)];

/// Batch `batch` reported, a gap of four refreshes after the one before.
fn report_after(m: &mut Meter, batch: u64) {
    m.content(batch, 1.02 + (batch - 2) as f64 * 4.0 * REFRESH);
    report(m, batch, Some(3));
}

#[test]
fn a_batch_told_in_full_is_placed_as_it_is_counted() {
    let mut counted = after_a_4x_batch();
    let mut m = counted.clone();
    let presents = told(&mut m, 3, &WHOLE);
    assert!(nothing_lost(&presents));
    let decisions: Vec<Decision> = presents.iter().map(|(_, d)| *d).collect();
    assert_eq!(decisions, batch_3(&mut counted));
}

#[test]
fn a_batch_whose_last_generated_frame_never_came_ends_at_its_real_frame() {
    // The game ran late and left the third generated frame out: the real
    // frame is the batch's third present.
    let mut m = after_a_4x_batch();
    let short = [Shows::Generated(1), Shows::Generated(2), Shows::Real];
    let presents = told(&mut m, 3, &short);
    assert_eq!(told_places(&presents), [(1, false), (2, false), (3, true)]);
    assert_eq!(
        presents[2].0,
        Lost {
            generated: 1,
            ..Lost::default()
        }
    );
    assert_eq!(presents[2].1.frame, 3);
    // The batch after it starts at its own first frame.
    report_after(&mut m, 4);
    let next = told(&mut m, 4, &WHOLE);
    assert_eq!(told_places(&next), WHOLE_PLACES);
    assert!(nothing_lost(&next));
    assert!(next.iter().all(|(_, d)| d.frame == 4));
}

#[test]
fn a_generated_frame_takes_its_own_place_past_one_that_never_came() {
    let mut m = after_a_4x_batch();
    let short = [Shows::Generated(1), Shows::Generated(3), Shows::Real];
    let presents = told(&mut m, 3, &short);
    assert_eq!(told_places(&presents), [(1, false), (3, false), (4, true)]);
    assert_eq!(presents[1].0.generated, 1);
    assert_eq!(presents[2].0, Lost::default());
    // Its content time is its own place's, not the second's.
    let third = at(presents[1].1).unwrap();
    let mut whole = after_a_4x_batch();
    assert_eq!(Some(third), at(batch_3(&mut whole)[2]));
}

#[test]
fn a_batch_whose_first_frames_never_came_starts_at_the_frame_told() {
    let mut m = after_a_4x_batch();
    let presents = told(&mut m, 3, &[Shows::Generated(3), Shows::Real]);
    assert_eq!(told_places(&presents), [(3, false), (4, true)]);
    assert_eq!(presents[0].0.generated, 2);
}

#[test]
fn a_batch_with_no_generated_frame_presented_is_its_real_frame_alone() {
    let mut m = after_a_4x_batch();
    let presents = told(&mut m, 3, &[Shows::Real]);
    assert_eq!(told_places(&presents), [(1, true)]);
    assert_eq!(presents[0].0.generated, 3);
    assert_eq!(presents[0].1.frame, 3);
}

#[test]
fn a_told_frame_of_a_batch_waiting_begins_it() {
    // Batch 3's real frame is never presented; batch 4 waits behind it.
    let mut m = after_a_4x_batch();
    told(&mut m, 3, &WHOLE[..3]);
    report_after(&mut m, 4);
    let presents = told(&mut m, 4, &WHOLE[..2]);
    assert_eq!(told_places(&presents), [(1, false), (2, false)]);
    assert!(presents.iter().all(|(_, d)| d.frame == 4));
    assert!(nothing_lost(&presents));
}

/// The batches before the one a frame is told of are over, each with what of
/// it never came: here a refilled one with its extra frame, a drained one
/// with its frame to drop, and the first two frames of the one told.
#[test]
fn a_told_frame_leaves_every_batch_before_its_own() {
    let mut m = after_a_4x_batch();
    assert!(m.ask(Ask::Refill));
    m.encoded();
    told(&mut m, 3, &WHOLE[..1]);
    report_after(&mut m, 4);
    assert!(m.ask(Ask::Drain));
    report_after(&mut m, 5);
    let presents = told(&mut m, 5, &[Shows::Generated(3), Shows::Real]);
    assert_eq!(
        presents[0].0,
        Lost {
            generated: 2 + 3 + 2,
            extras: 1,
            drops: 1,
        }
    );
    assert_eq!(told_places(&presents), [(3, false), (4, true)]);
    assert!(presents.iter().all(|(_, d)| d.frame == 5));
    assert!(!m.refilled() && !m.drained());
    // The gap is the one after batch 4, though none of its frames came.
    assert!((m.gap.unwrap() - 4.0 * REFRESH).abs() < 1e-9);
}

#[test]
fn a_frame_told_of_a_batch_not_known_is_a_plain_one() {
    let mut m = after_a_4x_batch();
    for shows in [Shows::Generated(1), Shows::Real] {
        let presents = told(&mut m, 9, &[shows]);
        assert_eq!(told_places(&presents), [(0, false)], "{shows:?}");
        assert_eq!(presents[0].1.frame, 0);
        assert!(nothing_lost(&presents));
    }
    assert_eq!(told_places(&told(&mut m, 3, &WHOLE)), WHOLE_PLACES);
    // Nor is there one while frame generation is off.
    let mut m = begun(None);
    let presents = told(&mut m, 3, &[Shows::Real, Shows::Generated(1)]);
    assert_eq!(told_places(&presents), [(0, false), (0, false)]);
    assert!(presents.iter().all(|(_, d)| d.what == What::PassThrough));
}

#[test]
fn a_frame_told_of_a_place_the_batch_does_not_have_is_counted() {
    let mut m = after_a_4x_batch();
    let presents = told(&mut m, 3, &[Shows::Generated(0), Shows::Generated(4)]);
    assert_eq!(told_places(&presents), [(1, false), (2, false)]);
    assert!(nothing_lost(&presents));
}

#[test]
fn a_present_passed_through_follows_what_it_is_told() {
    let mut m = after_a_4x_batch();
    m.handed(Some(Handed::Generated { batch: 3, index: 1 }));
    assert_eq!((m.pass().index, m.pass().index), (1, 2));
    assert_eq!(m.handed(Some(Handed::Real { batch: 3 })).generated, 1);
    let d = m.pass();
    assert!(d.real && d.index == 3, "{d:?}");
}

#[test]
fn a_drained_batch_whose_frame_to_drop_never_came_drops_nothing() {
    let mut m = after_a_4x_batch();
    assert!(m.ask(Ask::Drain));
    let short = [Shows::Generated(1), Shows::Generated(2), Shows::Real];
    let presents = told(&mut m, 3, &short);
    assert_eq!(told_places(&presents), [(1, false), (2, false), (3, true)]);
    assert!(presents.iter().all(|(_, d)| d.what != What::Dropped));
    assert_eq!(
        presents[2].0,
        Lost {
            generated: 1,
            extras: 0,
            drops: 1,
        }
    );
}

#[test]
fn a_drained_batch_a_frame_short_still_drops_its_last_generated_frame() {
    let mut m = after_a_4x_batch();
    assert!(m.ask(Ask::Drain));
    let short = [Shows::Generated(1), Shows::Generated(3), Shows::Real];
    let presents = told(&mut m, 3, &short);
    assert_eq!(told_places(&presents), [(1, false), (3, false), (4, true)]);
    assert_eq!(presents[1].1.what, What::Dropped);
    assert!(presents.iter().all(|(lost, _)| lost.drops == 0));
}

#[test]
fn a_drained_batch_whose_drop_is_done_loses_no_drop_at_its_real_frame() {
    let mut m = after_a_4x_batch();
    assert!(m.ask(Ask::Drain));
    let presents = told(&mut m, 3, &WHOLE);
    assert_eq!(presents[2].1.what, What::Dropped);
    assert_eq!(presents[3].0, Lost::default());
    assert!(presents[3].1.real);
}

#[test]
fn a_refilled_batch_whose_last_generated_frame_never_came_loses_its_extra_frame() {
    let mut m = after_a_4x_batch();
    assert!(m.ask(Ask::Refill));
    m.encoded();
    let short = [Shows::Generated(1), Shows::Generated(2), Shows::Real];
    let presents = told(&mut m, 3, &short);
    assert_eq!(told_places(&presents), [(1, false), (2, false), (3, true)]);
    assert_eq!(
        presents[2].0,
        Lost {
            generated: 1,
            extras: 1,
            drops: 0,
        }
    );
    assert!(!m.refilled());
    assert_eq!(presents[2].1.generated, 3, "its own frames alone");
}

#[test]
fn a_refilled_batch_is_told_its_own_frames_and_shows_its_extra_one_after_them() {
    let mut m = after_a_4x_batch();
    assert!(m.ask(Ask::Refill));
    m.encoded();
    // A place past the batch's own frames is the extra frame's, which is
    // Cuvee's and never told.
    let past = Some(Handed::Generated { batch: 3, index: 4 });
    assert_eq!(m.handed(past), Lost::default());
    let mut shows = WHOLE.to_vec();
    shows.insert(3, Shows::Extra);
    let presents = told(&mut m, 3, &shows);
    assert_eq!(
        told_places(&presents),
        [(1, false), (2, false), (3, false), (4, false), (5, true)]
    );
    assert!(nothing_lost(&presents));
    assert!(m.refilled());
}

#[test]
fn a_refilled_batch_a_frame_short_in_the_middle_keeps_its_extra_frame() {
    let mut m = after_a_4x_batch();
    assert!(m.ask(Ask::Refill));
    m.encoded();
    let short = [
        Shows::Generated(1),
        Shows::Generated(3),
        Shows::Extra,
        Shows::Real,
    ];
    let presents = told(&mut m, 3, &short);
    assert_eq!(
        told_places(&presents),
        [(1, false), (3, false), (4, false), (5, true)]
    );
    assert_eq!(presents[1].0.generated, 1);
    assert!(presents[3].0.extras == 0 && m.refilled());
}

/// Batch 3 begun by its first encode, with no other counted yet.
fn after_a_4x_batch_one_encoded() -> Meter {
    let mut m = begun(Some(3));
    for k in 0..4 {
        m.present(1.024 + 0.001 * f64::from(k));
    }
    m.content(3, 1.02 + 4.0 * REFRESH);
    m.start(3, 3);
    m.batch(3, 3, 3, READY);
    m
}

/// The frames left out are told as lost though their encodes were not
/// counted by then, and so is the extra frame a refill had made for them.
#[test]
fn a_real_frame_told_before_every_encode_is_counted_loses_the_rest() {
    for refill in [false, true] {
        let mut m = after_a_4x_batch_one_encoded();
        if refill {
            assert!(m.ask(Ask::Refill));
        }
        let presents = told(&mut m, 3, &[Shows::Generated(1), Shows::Real]);
        assert_eq!(presents[0].0, Lost::default());
        assert_eq!(
            presents[1].0,
            Lost {
                generated: 2,
                extras: u32::from(refill),
                drops: 0,
            },
            "refilled {refill}"
        );
        assert_eq!(told_places(&presents), [(1, false), (2, true)]);
    }
}

#[test]
fn a_batch_whose_encodes_were_not_all_counted_takes_the_place_it_is_told() {
    let mut m = after_a_4x_batch_one_encoded();
    m.encoded();
    assert_eq!(told_places(&told(&mut m, 3, &WHOLE)), WHOLE_PLACES);
}

/// [`after_a_4x_batch`] with batch 2 told, so the game's frames are known to
/// be told as they come.
fn after_a_told_batch() -> Meter {
    let mut m = begun(Some(3));
    told(&mut m, 2, &WHOLE);
    report_after(&mut m, 3);
    m
}

/// Switched on, frame generation reports its first batch while the game's
/// last plain frames are still on their way: in a sample scene, one or two
/// were presented after the report. Counted as the batch's, they left every
/// frame after them a batch out for as long as frame generation ran.
#[test]
fn plain_frames_before_a_batchs_first_take_no_place_in_it() {
    for m in [after_a_4x_batch(), after_a_told_batch()] {
        for plain in 1..=MOST_PLAIN as usize {
            let mut m = m.clone();
            let before = told(&mut m, 3, &vec![Shows::Untold; plain]);
            assert!(before.iter().all(|(_, d)| (d.index, d.real) == (0, false)));
            assert!(before.iter().all(|(_, d)| d.frame == 0));
            assert!(nothing_lost(&before));
            assert!(m.pacing(), "the batch is still to come");
            let presents = told(&mut m, 3, &WHOLE);
            assert_eq!(told_places(&presents), WHOLE_PLACES, "{plain} plain");
            assert!(nothing_lost(&presents));
            assert!(presents.iter().all(|(_, d)| d.frame == 3));
        }
    }
}

#[test]
fn a_plain_frame_passed_through_takes_no_place_either() {
    let mut m = after_a_told_batch();
    m.handed(None);
    let d = m.pass();
    assert_eq!((d.index, d.real, d.what), (0, false, What::PassThrough));
    assert_eq!(m.pass().index, 1, "told of the one present alone");
}

/// Switched off, frame generation can leave a batch reported that is never
/// presented. It holds the game no longer than the plain frames that may
/// come before a batch, and what was made for it is accounted for.
#[test]
fn a_batch_that_never_comes_is_over() {
    for ask in [Ask::Nothing, Ask::Drain, Ask::Refill] {
        let mut m = after_a_told_batch();
        assert_eq!(m.ask(ask), ask != Ask::Nothing);
        let plain = vec![Shows::Untold; MOST_PLAIN as usize];
        assert!(nothing_lost(&told(&mut m, 3, &plain)));
        assert!(m.generating() && m.pacing());
        let presents = told(&mut m, 3, &[Shows::Untold; 3]);
        assert!(!m.generating() && !m.pacing());
        assert_eq!(
            presents[0].0,
            Lost {
                generated: 3,
                extras: u32::from(ask == Ask::Refill),
                drops: u32::from(ask == Ask::Drain),
            },
            "{ask:?}"
        );
        assert!(nothing_lost(&presents[1..]), "once");
        assert!(presents.iter().all(|(_, d)| !d.real && d.frame != 2));
        // The next one is paced from its own first frame.
        report_after(&mut m, 4);
        assert!(m.pacing());
        let presents = told(&mut m, 4, &WHOLE);
        assert_eq!(told_places(&presents), WHOLE_PLACES);
        assert!(presents.iter().all(|(_, d)| d.frame == 4));
    }
}

/// A batch's generated frames are to come until its last is presented, a
/// refill's extra one included, or the batch is over; the frames of one
/// waiting behind it are too.
#[test]
fn a_batchs_generated_frames_are_to_come_until_its_last() {
    for refill in [false, true] {
        let mut m = after_a_told_batch();
        let mut shows = WHOLE.to_vec();
        if refill {
            assert!(m.ask(Ask::Refill));
            m.encoded();
            shows.insert(3, Shows::Extra);
        }
        report_after(&mut m, 4);
        let coming: Vec<_> = shows
            .iter()
            .map(|&show| {
                let coming = (m.to_come(3), m.to_come(4));
                told(&mut m, 3, &[show]);
                coming
            })
            .collect();
        let mut expected = vec![(true, true); shows.len()];
        expected[shows.len() - 1] = (false, true);
        assert_eq!(coming, expected, "refilled {refill}");
        assert_eq!(
            [2, 3, 4, 5].map(|n| m.to_come(n)),
            [false, false, true, false]
        );
        m.ended();
        assert!(![0, 4].iter().any(|&n| m.to_come(n)));
    }
    let mut m = after_a_told_batch();
    told(&mut m, 3, &[Shows::Untold; MOST_PLAIN as usize]);
    assert!(m.to_come(3));
    told(&mut m, 3, &[Shows::Untold]);
    assert!(!m.to_come(3), "it never comes");
}

#[test]
fn a_batch_taken_for_over_that_comes_after_all_takes_its_places() {
    let mut m = after_a_told_batch();
    told(&mut m, 3, &[Shows::Untold; MOST_PLAIN as usize + 2]);
    assert!(!m.generating());
    let presents = told(&mut m, 3, &WHOLE);
    assert_eq!(told_places(&presents), WHOLE_PLACES);
    assert!(m.generating());
}

/// Every generated frame is told, so one told nothing within a batch is its
/// real one: the first after the game's textures were made new.
#[test]
fn a_frame_told_nothing_after_a_batchs_first_is_its_real_one() {
    let mut m = after_a_told_batch();
    let short = [Shows::Generated(1), Shows::Generated(2), Shows::Untold];
    let presents = told(&mut m, 3, &short);
    assert_eq!(told_places(&presents), [(1, false), (2, false), (3, true)]);
    assert_eq!(presents[2].0.generated, 1);
    // One more is no frame of the batch.
    let presents = told(&mut m, 3, &[Shows::Untold]);
    assert!(!presents[0].1.real && !m.generating());
    assert!(nothing_lost(&presents));
}

/// Where the game's frames are not seen handed over, they are counted: the
/// first few are taken for plain ones, until one more comes.
#[test]
fn frames_never_told_are_counted() {
    // Batch 3's four are all here.
    let mut m = after_a_4x_batch();
    let presents = told(&mut m, 3, &[Shows::Untold; 4]);
    assert_eq!(
        told_places(&presents),
        [(0, false), (0, false), (0, false), (4, true)]
    );
    assert!(nothing_lost(&presents));
    report_after(&mut m, 4);
    let presents = told(&mut m, 4, &[Shows::Untold; 4]);
    assert_eq!(told_places(&presents), WHOLE_PLACES);
    assert!(nothing_lost(&presents));
}

/// At 2x the plain ones are more than a batch: the count goes on from the
/// frame it would have come to.
#[test]
fn frames_never_told_are_counted_past_the_batch_the_first_were_of() {
    let mut m = begun(Some(1));
    let (mut places, mut t) = (Vec::new(), 1.02);
    for batch in 2..6 {
        if batch > 2 {
            t += 2.0 * REFRESH;
            m.content(batch, t);
            report(&mut m, batch, Some(1));
        }
        for shown in told(&mut m, batch, &[Shows::Untold; 2]) {
            places.push((shown.1.index, shown.1.real, shown.1.frame));
        }
    }
    assert_eq!(
        places,
        [
            (0, false, 0),
            (0, false, 0),
            (0, false, 0),
            (2, true, 3),
            (1, false, 4),
            (2, true, 4),
            (1, false, 5),
            (2, true, 5)
        ]
    );
}

#[test]
fn a_told_frame_takes_its_own_place_whatever_was_counted() {
    // Counted to its end by frames told nothing.
    let mut m = after_a_4x_batch();
    let presents = told(&mut m, 3, &[Shows::Untold; 4]);
    assert_eq!(told_places(&presents)[3], (4, true));
    let mut late = m.clone();
    assert_eq!(told_places(&told(&mut m, 3, &WHOLE)), WHOLE_PLACES);
    let real = told(&mut late, 3, &[Shows::Real]);
    assert_eq!(told_places(&real), [(4, true)]);
    assert!(nothing_lost(&real));
    // From then on the frames are known to be told.
    report_after(&mut m, 4);
    let plain = told(&mut m, 4, &[Shows::Untold]);
    assert_eq!(told_places(&plain), [(0, false)]);
}

/// [`after_a_told_batch`] with frame generation off from batch 3 on: frames
/// 3 to 5 plain, `gap` seconds apart, and batch 6 reported a gap of four
/// refreshes after frame 5. Whether `known`, frame 5's time.
fn after_a_pause(gap: f64, known: bool) -> Meter {
    let mut m = begun(Some(3));
    told(&mut m, 2, &WHOLE);
    let mut t = 1.02;
    for frame in 3..=5 {
        t += gap;
        if known || frame < 5 {
            m.content(frame, t);
        }
        m.start(frame, frame);
        m.handed(None);
        m.present(t + WORK);
    }
    m.content(6, t + 4.0 * REFRESH);
    report(&mut m, 6, Some(3));
    m
}

/// The first batch after plain frames starts from the last of those, not
/// from the last batch's real frame, seconds older: its generated frames
/// are between frames 5 and 6 on screen.
#[test]
fn a_batch_after_plain_frames_starts_from_the_last_of_them() {
    let gap = 0.5;
    let m = after_a_pause(gap, true);
    assert!(m.pacing());
    let from = 1.02 + 3.0 * gap;
    for k in 1..=3 {
        let content = from + f64::from(k) * REFRESH;
        assert_eq!(
            m.content_of(k, false)
                .map(|(t, named)| ((t - content).abs() < 1e-9, named)),
            Some((true, true)),
            "place {k}"
        );
    }
}

/// The time between plain frames, or from one to a batch's real frame, says
/// nothing of how far apart batches come.
#[test]
fn the_time_from_a_plain_frame_is_no_gap_between_batches() {
    let gap = |m: &Meter| m.gap.unwrap();
    let before = {
        let mut m = begun(Some(3));
        told(&mut m, 2, &WHOLE);
        gap(&m)
    };
    let mut m = after_a_pause(0.5, true);
    assert!((gap(&m) - before).abs() < 1e-9);
    told(&mut m, 6, &WHOLE);
    m.content(7, 1.02 + 3.0 * 0.5 + 8.0 * REFRESH);
    report(&mut m, 7, Some(3));
    assert!((gap(&m) - 4.0 * REFRESH).abs() < 1e-9);
}

/// Nor does the time from a plain frame after a batch that never came, however
/// few frames that one has: the next batch does not follow it.
#[test]
fn the_time_after_a_batch_that_never_came_is_no_gap_between_batches() {
    for generated in 1..=3 {
        let mut m = begun(Some(generated));
        let mut shows: Vec<_> = (1..=generated).map(Shows::Generated).collect();
        shows.push(Shows::Real);
        told(&mut m, 2, &shows);
        m.content(3, 1.04);
        report(&mut m, 3, Some(generated));
        let gap = m.gap.unwrap();
        told(&mut m, 3, &[Shows::Untold; MOST_PLAIN as usize + 1]);
        m.content(4, 1.5);
        m.start(4, 4);
        m.content(5, 1.8);
        report(&mut m, 5, Some(generated));
        assert_eq!(m.gap, Some(gap), "{generated} generated");
    }
}

/// The time between two real frames is a gap only where both are known and
/// the second is after the first.
#[test]
fn the_time_from_an_estimate_or_to_no_later_frame_is_no_gap_between_batches() {
    let mut m = begun(Some(3));
    told(&mut m, 2, &WHOLE);
    let gap = m.gap.unwrap();
    // Batch 3's real frame comes without its time.
    report(&mut m, 3, Some(3));
    told(&mut m, 3, &WHOLE);
    m.content(4, 1.2);
    report(&mut m, 4, Some(3));
    assert_eq!(m.gap, Some(gap), "from an estimate");
    told(&mut m, 4, &WHOLE);
    m.content(5, 1.2);
    report(&mut m, 5, Some(3));
    assert_eq!(m.gap, Some(gap), "to a frame no later");
}

#[test]
fn a_batch_after_a_plain_frame_of_no_known_time_passes_through() {
    let mut m = after_a_pause(0.5, false);
    assert!(!m.pacing());
    let presents = told(&mut m, 6, &WHOLE);
    assert_eq!(told_places(&presents), WHOLE_PLACES);
    // The next one starts from its real frame.
    m.content(7, 1.02 + 3.0 * 0.5 + 8.0 * REFRESH);
    report(&mut m, 7, Some(3));
    assert!(m.pacing());
}

/// How late the game's frames came before a pause says nothing of those
/// after it; the delay they needed does, as long as the count is the same.
#[test]
fn a_pause_forgets_how_late_frames_came_and_keeps_the_delay() {
    let (m, late) = known_late(0.02, 0.0);
    assert!(late > 0 && m.delay() > 0.0);
    for plain in [false, true] {
        let mut after = m.clone();
        let mut t = 1.02 + 0.02 * 29.0;
        if plain {
            after.handed(None);
            after.present(t);
            t += 1.0;
        }
        after.content(31, t);
        report(&mut after, 31, Some(1));
        assert_eq!(after.latest(), if plain { 0 } else { late });
        assert_eq!(after.delay(), m.delay());
    }
}

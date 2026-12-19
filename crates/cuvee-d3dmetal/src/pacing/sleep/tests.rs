use super::*;
use crate::pacing::decide::{Fate, Pacer};
use crate::pacing::next_refresh;
use crate::pacing::sim::Random;

#[test]
fn not_held_the_game_begins_at_once() {
    let mut s = Sleep::default();
    assert!(!s.asked());
    assert_eq!(s.wake(1.0, None, 1.0), 1.0);
    assert!(s.asked());
    assert_eq!(s.wake(1.001, None, 1.0), 1.001);
}

#[test]
fn held_frames_begin_a_span_apart() {
    let mut s = Sleep::default();
    assert_eq!(s.wake(1.0, Some(0.03), 1.0), 1.0, "the first at once");
    assert!((s.wake(1.01, Some(0.03), 1.0) - 1.03).abs() < 1e-12);
    assert!((s.wake(1.035, Some(0.03), 1.0) - 1.06).abs() < 1e-12);
}

#[test]
fn a_late_frame_is_not_made_up_for() {
    let mut s = Sleep::default();
    s.wake(1.0, Some(0.03), 1.0);
    assert_eq!(s.wake(1.1, Some(0.03), 1.0), 1.1, "late: at once");
    let next = s.wake(1.11, Some(0.03), 1.0);
    assert!(
        (next - 1.13).abs() < 1e-12,
        "a span after the late one: {next}"
    );
}

/// Encoding one generated frame, or handing a real one on, on Streamline's
/// present thread.
const ENCODE: f64 = 0.0005;

/// A copy-out, from its start to its end.
const COPY: f64 = 0.0005;

/// What a run through Streamline did over its counted part.
#[derive(Debug, Default)]
struct Run {
    /// Generated frames Streamline dropped: the game's next frame came
    /// while they still waited to be presented.
    dropped: usize,
    /// Refreshes counted.
    refreshes: usize,
    /// Refreshes showing the same content as the one before.
    repeats: usize,
    /// Refreshes whose content stepped two ideal steps or more.
    skips: usize,
    /// Real frames a second.
    real_rate: f64,
    /// Time the game was held in `Sleep`.
    slept: f64,
    /// Presents held for a ring slot, and for how long in all.
    held: (usize, f64),
    /// The median and largest time from a real frame's start to its slot.
    delay_p50: f64,
    delay_worst: f64,
}

/// A game through Streamline at `generated` frames a batch on a display of
/// `hz` (`said` the refresh pacing is told), its frames taking
/// `render(frame)` from start to present; `sleeps(t)` when the game calls
/// Reflex's `Sleep` before its frame `t` seconds in. Streamline takes a frame when its
/// present thread is free and the frame before was taken, holding the
/// game's present until then; a generated frame not yet presented when the
/// game's next frame comes is dropped, as Streamline drops it. Counted from
/// `skip` seconds on.
fn streamline(
    hz: f64,
    said: f64,
    generated: u32,
    sleeps: impl Fn(f64) -> bool,
    seconds: f64,
    mut render: impl FnMut(u64) -> f64,
) -> Run {
    let refresh = 1.0 / hz;
    let mut p = Pacer::default();
    p.display(Some(said));
    p.set_ring(generated as usize + 2);
    let first = 1.0;
    p.shown(first - 0.5 * refresh, false);
    let counted = first + seconds / 2.0;
    let end = first + seconds;
    let mut run = Run::default();
    // (time on screen, content time), and real frames' (start, slot).
    let mut shown: Vec<(f64, f64)> = Vec::new();
    let mut reals: Vec<(f64, f64)> = Vec::new();
    let mut waiting: Vec<f64> = Vec::new();
    let mut contents: Vec<f64> = Vec::new();
    // The game begins its next frame at `game`, or has one made at `game`
    // to hand over (`made`); the present thread is free at `presenter`.
    let (mut game, mut presenter) = (first, first);
    let mut made: Option<(u64, f64)> = None;
    let mut frame = 0u64;
    let mut real_count = 0usize;
    // Streamline's queue of one: the frame handed over and when.
    let mut pending: Option<(u64, f64)> = None;
    let mut batch: Vec<(u32, u64)> = Vec::new();
    let deliver = |p: &mut Pacer, waiting: &mut Vec<f64>, now: f64| {
        waiting.sort_by(f64::total_cmp);
        while waiting.first().is_some_and(|&s| s <= now) {
            p.shown(waiting.remove(0), true);
        }
    };
    loop {
        let game_at = match (made, pending) {
            (Some(_), Some(_)) => f64::INFINITY,
            _ => game,
        };
        let presenter_at = match (batch.is_empty(), pending) {
            (false, _) => presenter,
            (true, Some((_, handed))) => presenter.max(handed),
            (true, None) => f64::INFINITY,
        };
        if game_at.min(presenter_at) > end {
            break;
        }
        if game_at <= presenter_at {
            match made.take() {
                Some(done) => {
                    // Handed over: the game begins its next frame.
                    pending = Some((done.0, game));
                    p.start(done.0, done.0);
                }
                None => {
                    let start = if sleeps(game - first) {
                        p.wake_at(game)
                    } else {
                        game
                    };
                    if game >= counted {
                        run.slept += start - game;
                    }
                    p.content(frame, start);
                    contents.push(start);
                    game = start + render(frame);
                    made = Some((frame, start));
                    frame += 1;
                }
            }
            continue;
        }
        if batch.is_empty() {
            // The present thread takes the frame; a game held by it goes
            // on, and the batch is reported as the generator's encodes do.
            let Some((taken, handed)) = pending.take() else {
                continue;
            };
            presenter = presenter.max(handed);
            game = game.max(presenter);
            p.batch(taken, Some(generated));
            for _ in 1..generated {
                p.encoded();
            }
            batch = (1..=generated + 1).rev().map(|k| (k, taken)).collect();
            continue;
        }
        let (place, of) = batch.pop().unwrap_or((0, 0));
        let real = place == generated + 1;
        if !real && pending.is_some() {
            if presenter >= counted {
                run.dropped += 1;
            }
            continue;
        }
        presenter += ENCODE;
        let free = p.free_at(presenter);
        if presenter >= counted && free > presenter + 1e-4 {
            run.held.0 += 1;
            run.held.1 += free - presenter;
        }
        p.held(free - presenter);
        presenter = presenter.max(free);
        deliver(&mut p, &mut waiting, presenter);
        let at = match p.present(presenter).0 {
            Fate::CopyAt { copy_at, .. } => {
                // Flipped on the display's first vblank after its copy-out.
                let at = next_refresh(first, refresh, copy_at.max(presenter) + COPY);
                waiting.push(at);
                at
            }
            Fate::CopyNow => {
                let at = next_refresh(first, refresh, presenter);
                p.shown(at, false);
                at
            }
        };
        let i = of as usize;
        let content = match (real, i.checked_sub(1)) {
            (true, _) | (false, None) => contents[i],
            (false, Some(before)) => {
                contents[before]
                    + (contents[i] - contents[before]) * f64::from(place) / f64::from(generated + 1)
            }
        };
        shown.push((at, content));
        if real {
            reals.push((contents[i], at));
            if contents[i] >= counted {
                real_count += 1;
            }
        }
    }
    shown.sort_by(|a, b| a.0.total_cmp(&b.0));
    let ideal = refresh;
    let mut tick = next_refresh(first, refresh, counted);
    let mut previous: Option<f64> = None;
    let mut on = 0usize;
    while tick < end - 0.1 {
        while on + 1 < shown.len() && shown[on + 1].0 <= tick + 1e-9 {
            on += 1;
        }
        let content = shown[on].1;
        if let Some(previous) = previous {
            let step = (content - previous) / ideal;
            run.refreshes += 1;
            if step.abs() < 0.25 {
                run.repeats += 1;
            } else if step >= 1.75 {
                run.skips += 1;
            }
        }
        previous = Some(content);
        tick += refresh;
    }
    run.real_rate = real_count as f64 / (end - counted);
    let mut delays: Vec<f64> = reals
        .iter()
        .filter(|(start, _)| *start >= counted)
        .map(|(start, at)| at - start)
        .collect();
    delays.sort_by(f64::total_cmp);
    run.delay_p50 = delays.get(delays.len() / 2).copied().unwrap_or(0.0);
    run.delay_worst = delays.last().copied().unwrap_or(0.0);
    run
}

/// A game that would make `rate` frames a second, jittered.
fn game_at(rate: f64, seed: u64) -> impl FnMut(u64) -> f64 {
    let mut random = Random::new(seed);
    move |_| (1.0 + random.normal(0.1)).max(0.5) / rate
}

/// The most a real frame of a game at `rate` held in `Sleep` waits for
/// the display at `hz` with `generated` frames a batch: its jittered work,
/// its batch's generated frames' refreshes, the copy-out's lead and the
/// rounding to a refresh.
fn most_delay(rate: f64, hz: f64, generated: u32) -> f64 {
    1.3 / rate + f64::from(generated + 3) / hz
}

#[test]
fn held_only_at_its_presents_a_fast_game_loses_generated_frames() {
    // The dry run's case: 4x on 144 Hz, a game good for 60 a second.
    let r = streamline(144.0, 1.0 / 144.0, 3, |_| false, 4.0, game_at(60.0, 1));
    assert!(r.dropped > 20, "{r:?}");
    assert!(r.skips > 20, "{r:?}");
}

#[test]
fn held_in_sleep_a_fast_game_loses_none_and_steps_evenly() {
    for (hz, generated, rate) in [
        (144.0, 3, 60.0),
        (144.0, 1, 100.0),
        (240.0, 3, 90.0),
        (240.0, 2, 120.0),
    ] {
        let r = streamline(hz, 1.0 / hz, generated, |_| true, 4.0, game_at(rate, 1));
        let what = format!("{hz} Hz {}x {rate}: {r:?}", generated + 1);
        assert_eq!((r.dropped, r.repeats, r.skips), (0, 0, 0), "{what}");
        assert!(
            (r.real_rate - hz / f64::from(generated + 1)).abs() < 1.0,
            "{what}"
        );
        assert!(r.delay_worst < most_delay(rate, hz, generated), "{what}");
    }
}

#[test]
fn a_game_slower_than_the_display_allows_is_held_only_for_its_quick_frames() {
    // 4x at 30 a second fills 120 of 144 refreshes: only a frame of the
    // jitter quicker than a span (27.8 ms) waits, and only the difference.
    let r = streamline(144.0, 1.0 / 144.0, 3, |_| true, 4.0, game_at(30.0, 1));
    assert_eq!((r.dropped, r.skips), (0, 0), "{r:?}");
    assert!(r.slept < 0.01, "{r:?}");
    assert!((r.real_rate - 30.0).abs() < 1.0, "{r:?}");
}

#[test]
fn a_hitch_shows_as_its_own_gap_and_pacing_goes_on() {
    // One frame of 100 ms in a game good for 60 a second, at 4x on 144 Hz:
    // the screen keeps the last frame through it (14 refreshes at most),
    // the batch after it steps its whole gap in 4, and no frame is lost.
    let mut base = game_at(60.0, 2);
    let r = streamline(
        144.0,
        1.0 / 144.0,
        3,
        |_| true,
        4.0,
        move |f| {
            if f == 110 { 0.1 } else { base(f) }
        },
    );
    assert_eq!(r.dropped, 0, "{r:?}");
    assert!(r.repeats <= 14, "{r:?}");
    assert!(r.skips <= 4, "{r:?}");
    assert!(r.delay_p50 < most_delay(60.0, 144.0, 3), "{r:?}");
}

#[test]
fn a_refresh_known_to_a_twentieth_of_a_percent_costs_at_most_one_step() {
    // The span comes from the refresh pacing is told; the screen's own
    // may differ a little either way.
    for off in [0.9995, 1.0005] {
        let r = streamline(144.0, off / 144.0, 3, |_| true, 8.0, game_at(60.0, 1));
        assert_eq!(r.dropped, 0, "{off}: {r:?}");
        assert!(r.repeats + r.skips <= 1, "{off}: {r:?}");
    }
}

#[test]
fn a_game_a_batch_ahead_when_it_first_sleeps_is_brought_back() {
    // Held at its presents for its first second, the game is a batch
    // ahead and every present waits; from then on Sleep takes it back.
    let late = streamline(144.0, 1.0 / 144.0, 3, |t| t >= 1.0, 6.0, game_at(60.0, 1));
    let always = streamline(144.0, 1.0 / 144.0, 3, |_| true, 6.0, game_at(60.0, 1));
    assert_eq!(
        (late.dropped, late.repeats, late.skips),
        (0, 0, 0),
        "{late:?}"
    );
    assert!(late.delay_worst < most_delay(60.0, 144.0, 3), "{late:?}");
    assert!(
        late.held.0 <= always.held.0 + 5,
        "presents wait no more often than when always held: {late:?} {always:?}"
    );
    assert!(
        late.delay_p50 < always.delay_p50 + 0.003,
        "{late:?} {always:?}"
    );
}

#[test]
fn a_lead_every_frame_shows_is_taken_back_by_half() {
    let mut s = Sleep::default();
    s.wake(1.0, Some(0.03), 1.0);
    s.pushed(0.006);
    s.pushed(0.004);
    let next = s.wake(1.0, Some(0.03), 1.0);
    assert!((next - (1.03 + DRAIN * 0.004)).abs() < 1e-12, "{next}");
    let after = s.wake(1.0, Some(0.03), 1.0);
    assert!((after - (next + 0.03)).abs() < 1e-12, "taken once: {after}");
    s.pushed(0.004);
    s.pushed(0.0);
    let unpushed = s.wake(1.0, Some(0.03), 1.0);
    assert!(
        (unpushed - (after + 0.03)).abs() < 1e-12,
        "one frame not pushed: {unpushed}"
    );
}

#[test]
fn bringing_a_game_back_shows_no_step() {
    // Sleep begins at 0.9 s with the game a batch ahead, and the count at
    // 1 s, past the frames the game made before it slept: the lead is taken
    // back half at a time, with no frame lost, repeated or skipped while it
    // is, and the delay comes down to that of a game always held.
    let r = streamline(144.0, 1.0 / 144.0, 3, |t| t >= 0.9, 2.0, game_at(60.0, 1));
    let always = streamline(144.0, 1.0 / 144.0, 3, |_| true, 2.0, game_at(60.0, 1));
    assert_eq!((r.dropped, r.repeats, r.skips), (0, 0, 0), "{r:?}");
    assert!(r.delay_p50 < always.delay_p50 + 0.003, "{r:?} {always:?}");
}

#[test]
fn one_sleep_takes_back_at_most_a_quarter_refresh() {
    let mut s = Sleep::default();
    s.wake(1.0, Some(0.03), 0.01);
    s.pushed(0.02);
    let next = s.wake(1.0, Some(0.03), 0.01);
    assert!((next - (1.03 + DRAIN_MOST * 0.01)).abs() < 1e-12, "{next}");
}

use super::*;
use crate::pacing::decide::{Fate, Pacer};
use crate::pacing::drain::Ask;
use crate::pacing::handed::Handed;
use crate::pacing::meter::drainable;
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

/// 4x at 128 Hz: a refresh and a batch's span that binary floats hold
/// exactly, so a start can be late by exactly a refresh.
const REFRESH: f64 = 1.0 / 128.0;
const SPAN: f64 = 4.0 * REFRESH;

/// Begins the game's next frame `late` after the time it gets, and tells
/// how long after that start the frame after it begins. The game asks for
/// both early.
fn after_late(s: &mut Sleep, late: f64) -> f64 {
    let at = s.wake(0.0, Some(SPAN), REFRESH) + late;
    s.began(at, REFRESH);
    s.clone().wake(0.0, Some(SPAN), REFRESH) - at
}

#[test]
fn the_frame_after_a_stall_makes_up_a_part_of_a_refresh_alone() {
    for refreshes in [1.0, 1.25, 3.0, 5.75] {
        let mut s = Sleep::default();
        s.wake(1.0, Some(SPAN), REFRESH);
        let part = refreshes % 1.0 * REFRESH;
        assert_eq!(after_late(&mut s, refreshes * REFRESH), SPAN - part);
    }
}

#[test]
fn a_start_less_than_a_refresh_late_is_no_stall() {
    for late in [0.0, 0.5 * REFRESH, 0.75 * REFRESH] {
        let mut s = Sleep::default();
        s.wake(1.0, Some(SPAN), REFRESH);
        assert_eq!(after_late(&mut s, late), SPAN - late);
        let stalled = after_late(&mut s, 3.0 * REFRESH);
        assert_eq!(stalled, SPAN, "{late} was no stall");
    }
}

#[test]
fn stalls_close_together_are_made_up_for_in_full() {
    let mut s = Sleep::default();
    s.wake(1.0, Some(SPAN), REFRESH);
    let late = 3.0 * REFRESH;
    after_late(&mut s, late);
    // Each counts from the one before, for twice as long as it takes to
    // forget one.
    let apart = (LATELY / SPAN) as usize;
    for frame in 1..=2 * apart {
        assert_eq!(after_late(&mut s, late), SPAN - late, "frame {frame}");
    }
    let quiet = |s: &mut Sleep, frames: usize| {
        for _ in 0..frames {
            s.wake(0.0, Some(SPAN), REFRESH);
        }
    };
    quiet(&mut s, apart - 1);
    assert_eq!(after_late(&mut s, late), SPAN - late, "{LATELY} s after");
    quiet(&mut s, apart);
    assert_eq!(after_late(&mut s, late), SPAN, "later than that");
}

#[test]
fn a_stall_as_long_as_a_batch_is_made_up_for_by_a_part_alone_however_soon() {
    let mut s = Sleep::default();
    s.wake(1.0, Some(SPAN), REFRESH);
    after_late(&mut s, REFRESH);
    let part = 0.5 * REFRESH;
    let shorter = SPAN - part;
    assert_eq!(after_late(&mut s, shorter), SPAN - shorter);
    assert_eq!(after_late(&mut s, SPAN), SPAN);
    assert_eq!(after_late(&mut s, SPAN + part), SPAN - part);
}

#[test]
fn a_frame_that_begins_is_not_asked_for() {
    let mut s = Sleep::default();
    s.began(1.0, REFRESH);
    assert!(!s.asked());
}

#[test]
fn before_the_refresh_is_known_a_late_start_is_no_stall() {
    let mut s = Sleep::default();
    s.wake(1.0, None, 0.0);
    s.began(1.0, 0.0);
    s.began(2.0, 0.0);
    assert_eq!(s.wake(1.0, Some(SPAN), REFRESH), 1.0 + SPAN);
}

/// Encoding one generated frame, or handing a real one on, on Streamline's
/// present thread.
const ENCODE: f64 = 0.0005;

/// From the present thread taking a frame to its batch's first present:
/// the evaluation and the interpolator's first encode.
const EVALUATE: f64 = 0.003;

/// A copy-out, from its start to its end.
const COPY: f64 = 0.0005;

/// The most a marker comes after its frame's hand-over in a game that sends
/// it late (one in step sends it just before): spread evenly up to 5 ms, a
/// batch's first present (3.5 ms after the hand-over) comes before its
/// marker for about a quarter of batches.
const MARKER_LAG_MOST: f64 = 0.005;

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
    /// Refreshes whose content went back: a frame shown after a later one.
    back: usize,
    /// Real frames a second.
    real_rate: f64,
    /// Time the game was held in `Sleep`.
    slept: f64,
    /// Presents held for a ring slot, and for how long in all.
    held: (usize, f64),
    /// The median and largest time from a real frame's start to its slot.
    delay_p50: f64,
    delay_worst: f64,
    /// Batches whose first present came before their name.
    unnamed: usize,
    /// Presents passed through unpaced.
    passed: usize,
    /// Batches drained and refreshes the game's clock was moved later, over
    /// the whole run.
    drained: u64,
}

/// What a present of a batch shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shows {
    /// The generated frame of this place, from 1.
    Generated(u32),
    /// A refilled batch's extra frame, after its last generated one.
    Extra,
    Real,
}

/// One present of the batch of real frame `of`.
#[derive(Clone, Copy, Debug)]
struct Place {
    of: u64,
    shows: Shows,
    /// How far from the real frame before to its own its content is.
    part: f64,
}

impl Place {
    /// The presents of `of`'s batch of `generated` frames, asked `ask` of
    /// the generator, last one first.
    fn batch(of: u64, generated: u32, ask: Ask) -> Vec<Self> {
        let ways = match ask {
            Ask::Drain => generated,
            Ask::Nothing => generated + 1,
            Ask::Refill => generated + 2,
        };
        let place = |shows, k| Self {
            of,
            shows,
            part: f64::from(k) / f64::from(ways),
        };
        let mut batch = vec![place(Shows::Real, ways)];
        if ask == Ask::Refill {
            batch.push(place(Shows::Extra, generated + 1));
        }
        batch.extend((1..=generated).rev().map(|k| place(Shows::Generated(k), k)));
        batch
    }
}

/// A game through Streamline at `generated` frames a batch on a display of
/// `hz` (`said` the refresh pacing is told), its frames taking
/// `render(frame)` from start to present; `sleeps(t)` when the game calls
/// Reflex's `Sleep` before its frame `t` seconds in. Streamline takes a
/// frame when its present thread is free and the frame before was taken,
/// holding the game's present until then; a generated frame not yet
/// presented when the game's next frame comes is dropped, as Streamline
/// drops it. Core Animation queues what is copied out, and the drain keeps
/// that queue short. Counted from half of `seconds` on.
fn streamline(
    hz: f64,
    said: f64,
    generated: u32,
    sleeps: impl Fn(f64) -> bool,
    seconds: f64,
    render: impl FnMut(u64) -> f64,
) -> Run {
    let sleeps = |t| sleeps(t).then_some(0.0);
    streamline_named(hz, said, generated, sleeps, seconds, render, |_| Some(0.0))
}

/// As [`streamline`], a frame beginning `sleeps(t)` after the time `Sleep`
/// gave it (None: the game does not call it), and the marker naming frame
/// `f` coming `lag(f)` after its hand-over (None: never).
fn streamline_named(
    hz: f64,
    said: f64,
    generated: u32,
    mut sleeps: impl FnMut(f64) -> Option<f64>,
    seconds: f64,
    mut render: impl FnMut(u64) -> f64,
    mut lag: impl FnMut(u64) -> Option<f64>,
) -> Run {
    let refresh = 1.0 / hz;
    let mut p = Pacer::default();
    p.display(Some(said));
    p.set_ring(generated as usize + 2);
    let first = 1.0;
    p.shown(first - 0.5 * refresh, false, None);
    let counted = first + seconds / 2.0;
    let end = first + seconds;
    let mut run = Run::default();
    // When the last scheduled frame was flipped.
    let mut flipped = f64::MIN;
    // (time on screen, content time), and real frames' (start, slot).
    let mut shown: Vec<(f64, f64)> = Vec::new();
    let mut reals: Vec<(f64, f64)> = Vec::new();
    // When each frame to be shown will be, and the slot it was placed at.
    let mut waiting: Vec<(f64, f64)> = Vec::new();
    let mut contents: Vec<f64> = Vec::new();
    // What the pacer asks of the next batch, and what the latest reported
    // was asked.
    let mut ask = Ask::Nothing;
    let mut taken = Ask::Nothing;
    // The game begins its next frame at `game`, or has one made at `game`
    // to hand over (`made`); the present thread is free at `presenter`.
    let (mut game, mut presenter) = (first, first);
    let mut made: Option<(u64, f64)> = None;
    let mut frame = 0u64;
    let mut real_count = 0usize;
    // Streamline's queue of one: the frame handed over and when.
    let mut pending: Option<(u64, f64)> = None;
    let mut batch: Vec<Place> = Vec::new();
    // The markers that name the frames handed over, and when they come.
    let mut markers: Vec<(u64, f64)> = Vec::new();
    let tell = |p: &mut Pacer, markers: &mut Vec<(u64, f64)>, now: f64| {
        while let Some(&(frame, at)) = markers.first()
            && at <= now
        {
            // Start numbers count from 1, as the shim's do.
            p.start(frame + 1, frame);
            markers.remove(0);
        }
    };
    let deliver = |p: &mut Pacer, waiting: &mut Vec<(f64, f64)>, ask: &mut Ask, now: f64| {
        waiting.sort_by(|a, b| a.0.total_cmp(&b.0));
        while waiting.first().is_some_and(|&(seen, _)| seen <= now) {
            let (seen, slot) = waiting.remove(0);
            p.shown(seen, true, None);
            p.reached(slot, seen);
            *ask = p.drain_signal().unwrap_or(*ask);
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
                    // Handed over: the generator's encode reports the
                    // batch at once, while the batch before may still be
                    // presenting; the game begins its next frame, and the
                    // marker naming this one comes a little after.
                    pending = Some((done.0, game));
                    tell(&mut p, &mut markers, game);
                    let number = done.0 + 1;
                    p.batch(number, number, generated, game);
                    for _ in 1..generated {
                        p.encoded();
                    }
                    // The generator retimes the batches past 2x alone.
                    let asked = match drainable(generated) {
                        true => std::mem::take(&mut ask),
                        false => Ask::Nothing,
                    };
                    taken = match asked != Ask::Nothing && p.asked(asked) {
                        true => asked,
                        false => Ask::Nothing,
                    };
                    if taken == Ask::Refill {
                        p.encoded();
                    }
                    if let Some(lag) = lag(done.0) {
                        markers.push((done.0, game + lag));
                    }
                }
                None => {
                    tell(&mut p, &mut markers, game);
                    let start = match sleeps(game - first) {
                        Some(late) => p.wake_at(game) + late,
                        None => game,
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
            // on.
            let Some((of, handed)) = pending.take() else {
                continue;
            };
            presenter = presenter.max(handed);
            game = game.max(presenter);
            presenter += EVALUATE;
            batch = Place::batch(of, generated, taken);
            continue;
        }
        let Some(place) = batch.pop() else {
            unreachable!("a batch with a place left");
        };
        // A refill's extra frame is Cuvee's own: presented right after the
        // one before it, never held, and not told.
        let own = place.shows != Shows::Extra;
        if place.shows != Shows::Real && pending.is_some() {
            if own && presenter >= counted {
                run.dropped += 1;
            }
            continue;
        }
        let began = presenter;
        if own {
            presenter += ENCODE;
            let asked = presenter;
            tell(&mut p, &mut markers, presenter);
            let mut free = p.free_at(presenter);
            while free > presenter {
                presenter = free;
                tell(&mut p, &mut markers, presenter);
                free = p.free_at(presenter);
            }
            if asked >= counted && presenter > asked + 1e-4 {
                run.held.0 += 1;
                run.held.1 += presenter - asked;
            }
            p.held(asked, presenter);
        }
        deliver(&mut p, &mut waiting, &mut ask, presenter);
        let number = place.of + 1;
        let handed = match place.shows {
            Shows::Generated(index) => Some(Handed::Generated {
                batch: number,
                index,
            }),
            Shows::Real => Some(Handed::Real { batch: number }),
            Shows::Extra => None,
        };
        if own {
            p.handed(handed);
        }
        let (fate, decision) = p.present(presenter);
        ask = p.drain_signal().unwrap_or(ask);
        if began >= counted {
            run.unnamed += usize::from(decision.index == 1 && decision.frame == 0);
            run.passed += usize::from(fate == Fate::CopyNow);
        }
        // Taken by the display on its first vblank after the copy-out, or on
        // the one after the frame before: Core Animation shows one frame a
        // refresh, in the order they came, each a refresh after that.
        let copied = match fate {
            Fate::CopyAt { copy_at, .. } => copy_at.max(presenter) + COPY,
            Fate::CopyNow => presenter,
            Fate::Drop => continue,
        };
        let at = next_refresh(first, refresh, copied).max(flipped + refresh);
        flipped = at;
        match fate {
            Fate::CopyAt { slot, .. } => waiting.push((at + refresh, slot)),
            Fate::CopyNow | Fate::Drop => p.shown(at, false, None),
        }
        let i = place.of as usize;
        let before = contents[i.saturating_sub(1)];
        shown.push((at, before + (contents[i] - before) * place.part));
        if place.shows == Shows::Real {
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
            } else if step <= -0.25 {
                run.back += 1;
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
    run.drained = p.drain().drains() + p.drain().later();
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

/// How long the whole game stalls in the test below, in seconds, as in a
/// traced run.
const STALL: f64 = 0.026;

/// The rate of a game so light, 1.7 ms a frame, that one frame can begin
/// right after another.
const LIGHT: f64 = 600.0;

#[test]
fn a_stall_before_a_frame_shows_as_its_own_gap_alone() {
    for generated in [1, 2, 3] {
        // Once, halfway through the counted part.
        let mut due = true;
        let r = streamline_named(
            144.0,
            1.0 / 144.0,
            generated,
            |t| {
                let stalls = t >= 3.0 && std::mem::take(&mut due);
                Some(if stalls { STALL } else { 0.0 })
            },
            4.0,
            game_at(LIGHT, 1),
            |_| Some(0.0),
        );
        let what = format!("{}x: {r:?}", generated + 1);
        assert!(!due, "{what}");
        assert_eq!(r.dropped, 0, "{what}");
        // The last frame stays through the stall, not for frames left out
        // after it.
        assert!(r.repeats as f64 <= (STALL * 144.0).ceil(), "{what}");
    }
}

/// The most a game brought back in `Sleep` stays later than one that
/// always slept, at 144 Hz: less than a refresh, as only where in a refresh
/// its frames begin is left to chance. A game not brought back keeps a
/// batch: 4 refreshes at 4x.
const LEFT: f64 = 0.75 / 144.0;

#[test]
fn a_game_a_batch_ahead_when_it_first_sleeps_is_brought_back() {
    // Held at its presents for its first second, the game is a batch
    // ahead and every present waits; once it sleeps, the drain takes its
    // lead back. The count begins a second after it first slept: the frames
    // made while it was ahead came late because presents before them were
    // held, which leaves no delay behind for the WINDOW frames after them
    // (1.8 s).
    for (generated, rate) in [(1, 100.0), (2, 70.0), (3, 60.0)] {
        let run = |sleeps: &dyn Fn(f64) -> bool| {
            streamline(144.0, 1.0 / 144.0, generated, sleeps, 4.0, game_at(rate, 1))
        };
        let (late, always) = (run(&|t| t >= 1.0), run(&|_| true));
        let what = format!("{}x: {late:?} {always:?}", generated + 1);
        assert_eq!(
            (late.dropped, late.repeats, late.skips),
            (0, 0, 0),
            "{what}"
        );
        assert!(
            late.delay_worst < most_delay(rate, 144.0, generated),
            "{what}"
        );
        assert!(
            late.held.1 / (late.held.0 as f64) < 1.0 / 144.0,
            "a present that waits waits less than a refresh: {what}"
        );
        assert!(late.delay_p50 < always.delay_p50 + LEFT, "{what}");
        assert!(late.drained > always.drained, "{what}");
    }
}

#[test]
fn bringing_a_game_back_shows_no_step() {
    // Sleep begins at 0.9 s with the game a batch ahead, and the counts at
    // 1.1 s, when Streamline has presented what the game made before it
    // slept, and at 2 s, till 4 s: the drain takes the lead back with no
    // frame lost, repeated or skipped.
    for (generated, rate) in [(1, 100.0), (2, 70.0), (3, 60.0)] {
        for seconds in [2.2, 4.0] {
            let r = streamline(
                144.0,
                1.0 / 144.0,
                generated,
                |t| t >= 0.9,
                seconds,
                game_at(rate, 1),
            );
            let what = format!("{}x: {r:?}", generated + 1);
            assert_eq!((r.dropped, r.repeats, r.skips), (0, 0, 0), "{what}");
        }
    }
}

/// A shift's step on the display of the tests below, 100 Hz.
const MOVED: f64 = 0.01 * STEP;

/// The times between the next frames of a game that asks as soon as it can,
/// each less its 30 ms span.
fn moved(s: &mut Sleep, frames: usize) -> Vec<f64> {
    let mut last = s.wake(1.0, Some(0.03), 0.01);
    (0..frames)
        .map(|_| {
            let next = s.wake(1.0, Some(0.03), 0.01);
            next - std::mem::replace(&mut last, next) - 0.03
        })
        .collect()
}

fn assert_near(moved: &[f64], expected: &[f64]) {
    assert_eq!(moved.len(), expected.len());
    for (a, b) in moved.iter().zip(expected) {
        assert!((a - b).abs() < 1e-12, "{moved:?}, not {expected:?}");
    }
}

#[test]
fn a_shift_moves_each_of_the_next_frames_a_quarter_refresh() {
    let mut s = Sleep::default();
    moved(&mut s, 1);
    assert!(!s.shifting());
    s.shift(2);
    assert!(s.shifting());
    // `moved` asks once before the first time it measures: seven steps, and
    // the eighth after.
    assert_near(&moved(&mut s, 6), &[MOVED; 6]);
    assert!(s.shifting());
    assert_near(&moved(&mut s, 2), &[0.0; 2]);
    assert!(!s.shifting());
    s.shift(-1);
    assert_near(&moved(&mut s, 5), &[-MOVED, -MOVED, -MOVED, 0.0, 0.0]);
}

#[test]
fn a_shift_ends_where_the_game_is_no_longer_held() {
    let mut s = Sleep::default();
    s.wake(1.0, Some(0.03), 0.01);
    s.shift(1);
    assert_eq!(s.wake(1.01, None, 0.01), 1.01);
    assert!(!s.shifting());
    let next = s.wake(1.01, Some(0.03), 0.01);
    assert!((next - 1.04).abs() < 1e-12, "{next}");
}

#[test]
fn a_batch_whose_marker_comes_after_its_first_present_is_paced() {
    let mut random = Random::new(7);
    let r = streamline_named(
        144.0,
        1.0 / 144.0,
        3,
        |_| Some(0.0),
        12.0,
        game_at(60.0, 1),
        |_| Some(random.uniform(0.0, MARKER_LAG_MOST)),
    );
    let batches = r.real_rate * 6.0;
    let share = r.unnamed as f64 / batches;
    assert!((0.15..0.35).contains(&share), "about a quarter: {r:?}");
    assert_eq!(
        (r.passed, r.dropped, r.repeats, r.skips, r.back),
        (0, 0, 0, 0, 0),
        "{r:?}"
    );
}

#[test]
fn a_game_whose_markers_stop_or_come_late_is_still_paced_in_order() {
    // From frame 250, 7 s in and in the counted part, markers stop, or
    // come 15 to 24 ms after the hand-over: after the batch's first
    // presents, before the next batch.
    let mut random = Random::new(11);
    for (what, late) in [("stop", false), ("late", true)] {
        let r = streamline_named(
            144.0,
            1.0 / 144.0,
            3,
            |_| Some(0.0),
            12.0,
            game_at(60.0, 1),
            |frame| match (frame < 250, late) {
                (true, _) => Some(0.0),
                (false, true) => Some(random.uniform(0.015, 0.024)),
                (false, false) => None,
            },
        );
        assert!(r.unnamed > 100, "{what}: {r:?}");
        assert_eq!(
            (r.passed, r.dropped, r.repeats, r.skips, r.back),
            (0, 0, 0, 0, 0),
            "{what}: {r:?}"
        );
    }
}

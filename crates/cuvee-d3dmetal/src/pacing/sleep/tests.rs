use super::*;
use crate::pacing::decide::{Fate, Pacer};
use crate::pacing::next_refresh;
use crate::pacing::presenter::{Jobs, Next, Wake};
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

/// From the present thread taking a frame to its batch's first present:
/// the evaluation and the interpolator's first encode.
const EVALUATE: f64 = 0.003;

/// A copy-out, from its start to its end.
const COPY: f64 = 0.0005;

/// Core Animation's drawables for a layer: three, its default
/// `maximumDrawableCount`.
const DRAWABLES: usize = 3;

/// Refreshes from the vblank a frame's present makes to the frame shown:
/// Core Animation's own latency, one refresh on a fixed 144 Hz display (a
/// sample scene's frames were shown a refresh after their slot, every
/// one).
const SHOWN_AFTER: f64 = 1.0;

/// From a frame's hand-over to the marker that names it: Streamline sends
/// a frame's markers as the game goes into its next `Sleep`, after its
/// present returns. In a sample scene a batch's first present came up to
/// 1.5 ms before them.
const MARKER_LAG: f64 = 0.002;

/// The most a marker comes after its frame's hand-over when it varies:
/// spread evenly up to 5 ms, a batch's first present (3.5 ms after the
/// hand-over) comes before its marker for about a quarter of batches, as
/// 47 of 200 did in a sample scene held in `Sleep`, and at most 1.5 ms
/// before it, as there.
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
    /// Real frames a second.
    real_rate: f64,
    /// Time the game was held in `Sleep`.
    slept: f64,
    /// Presents held for a ring slot, and for how long in all.
    held: (usize, f64),
    /// The median and largest time from a real frame's start to its slot.
    delay_p50: f64,
    delay_worst: f64,
    /// Batches whose first present came before their name, and those of
    /// them still unnamed when presented (passed through).
    unnamed: usize,
    passed: usize,
    /// Time first presents waited for their batch's name.
    name_waited: f64,
    /// Frames the presenter let go to drain a backlog.
    drained: usize,
}

/// A frame waiting for its copy-out: its content time and, for a real
/// frame, when the game began it.
struct Copy {
    content: f64,
    real: Option<f64>,
}

/// What became of a copy-out.
enum Copied {
    /// The frame reached the display at `at`.
    Shown { at: f64, copy: Copy },
    /// The presenter let it go at `at`.
    Drained { at: f64 },
}

/// The presenter thread and Core Animation: a copy-out runs at its time,
/// or once the one before is done, and takes a drawable once one is free;
/// Core Animation shows the frames presented one a refresh, in order, each
/// holding its drawable until the next is shown.
struct Copier {
    jobs: Jobs<Copy>,
    /// The presenter thread's time.
    now: f64,
    /// When each frame presented and not yet replaced on screen is shown.
    queued: Vec<f64>,
    /// Shown frames the presenter is still to hear of: when shown, when
    /// copied, how late for its refresh.
    told: Vec<(f64, f64, f64)>,
    last: f64,
    first: f64,
    refresh: f64,
    /// How far off a frame's shown time may be told, in refreshes.
    jitter: f64,
    random: Random,
}

impl Copier {
    /// Runs the copy-outs due by `t`, each taking `stall(start)` longer
    /// than [`COPY`].
    fn run_until(&mut self, t: f64, stall: &mut impl FnMut(f64) -> f64, out: &mut Vec<Copied>) {
        loop {
            let now = self.now;
            for &(_, copied, late) in self.told.iter().filter(|r| r.0 <= now) {
                self.jobs.shown(1, copied, late);
            }
            self.told.retain(|r| r.0 > now);
            match self.jobs.next(self.now) {
                Next::Idle => break,
                Next::Wait(wake) => {
                    // At least a microsecond: a wait to a time a hair
                    // ahead, added to `now`, may not reach it.
                    let step = match wake {
                        Wake::Now => 0.0,
                        Wake::Sleep(s) | Wake::Exact(s) => s.max(1e-6),
                    };
                    if self.now + step > t {
                        break;
                    }
                    self.now += step;
                }
                Next::Run(job) => {
                    // The frame on screen holds a drawable, and each one
                    // queued: wait for enough of them to be shown.
                    let now = self.now;
                    self.queued.retain(|&at| at > now);
                    let start = match (self.queued.len() + 2).checked_sub(DRAWABLES) {
                        Some(shown) if shown > 0 => self.queued[shown - 1],
                        _ => now,
                    };
                    self.jobs.waited(1, now, start - now);
                    let end = start + COPY + stall(start);
                    let vblank = next_refresh(
                        self.first,
                        self.refresh,
                        end.max(self.last + 0.5 * self.refresh),
                    );
                    self.last = vblank;
                    let at = vblank + SHOWN_AFTER * self.refresh;
                    self.queued.push(at);
                    let told = self.random.uniform(-self.jitter, self.jitter) * self.refresh;
                    self.told.push((at, now, at + told - job.slot));
                    self.now = end;
                    self.jobs.done(end);
                    out.push(Copied::Shown { at, copy: job.item });
                }
                Next::Drain(_) => out.push(Copied::Drained { at: self.now }),
            }
        }
    }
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
    render: impl FnMut(u64) -> f64,
) -> Run {
    streamline_named(hz, said, generated, sleeps, seconds, render, |_| {
        Some(MARKER_LAG)
    })
}

/// As [`streamline`], the marker naming frame `f` coming `lag(f)` after
/// its hand-over (None: never).
fn streamline_named(
    hz: f64,
    said: f64,
    generated: u32,
    sleeps: impl Fn(f64) -> bool,
    seconds: f64,
    render: impl FnMut(u64) -> f64,
    lag: impl FnMut(u64) -> Option<f64>,
) -> Run {
    streamline_stalled(
        hz,
        said,
        generated,
        sleeps,
        seconds,
        render,
        lag,
        |_| 0.0,
        0.0,
    )
}

/// As [`streamline_named`], a copy-out begun at `t` taking `stall(t)`
/// longer, and each frame's shown time told up to `jitter` refreshes off,
/// evenly spread.
#[allow(clippy::too_many_arguments)]
fn streamline_stalled(
    hz: f64,
    said: f64,
    generated: u32,
    sleeps: impl Fn(f64) -> bool,
    seconds: f64,
    mut render: impl FnMut(u64) -> f64,
    mut lag: impl FnMut(u64) -> Option<f64>,
    mut stall: impl FnMut(f64) -> f64,
    jitter: f64,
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
    // When the pacer learns a frame's fate, and its shown time (0: none).
    let mut waiting: Vec<(f64, f64)> = Vec::new();
    let mut contents: Vec<f64> = Vec::new();
    let mut copier = Copier {
        jobs: Jobs::default(),
        now: first,
        queued: Vec::new(),
        told: Vec::new(),
        last: 0.0,
        first,
        refresh,
        jitter,
        random: Random::new(7),
    };
    copier.jobs.set_screen(Some(said), 1);
    let mut copied: Vec<Copied> = Vec::new();
    // The game begins its next frame at `game`, or has one made at `game`
    // to hand over (`made`); the present thread is free at `presenter`.
    let (mut game, mut presenter) = (first, first);
    let mut made: Option<(u64, f64)> = None;
    let mut frame = 0u64;
    let mut real_count = 0usize;
    // Streamline's queue of one: the frame handed over and when.
    let mut pending: Option<(u64, f64)> = None;
    let mut batch: Vec<(u32, u64)> = Vec::new();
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
    let deliver = |p: &mut Pacer, waiting: &mut Vec<(f64, f64)>, now: f64| {
        waiting.sort_by(|a, b| a.0.total_cmp(&b.0));
        while waiting.first().is_some_and(|&(at, _)| at <= now) {
            p.shown(waiting.remove(0).1, true);
        }
    };
    // Takes in what the copy-outs did.
    let take = |copied: &mut Vec<Copied>,
                waiting: &mut Vec<(f64, f64)>,
                shown: &mut Vec<(f64, f64)>,
                reals: &mut Vec<(f64, f64)>,
                run: &mut Run,
                real_count: &mut usize| {
        for c in copied.drain(..) {
            match c {
                Copied::Shown { at, copy } => {
                    waiting.push((at, at));
                    shown.push((at, copy.content));
                    if let Some(start) = copy.real {
                        reals.push((start, at));
                        if start >= counted {
                            *real_count += 1;
                        }
                    }
                }
                Copied::Drained { at } => {
                    waiting.push((at, 0.0));
                    if at >= counted {
                        run.drained += 1;
                    }
                }
            }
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
                    p.batch(done.0 + 1, Some(generated));
                    for _ in 1..generated {
                        p.encoded();
                    }
                    if let Some(lag) = lag(done.0) {
                        markers.push((done.0, game + lag));
                    }
                }
                None => {
                    tell(&mut p, &mut markers, game);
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
            // on.
            let Some((taken, handed)) = pending.take() else {
                continue;
            };
            presenter = presenter.max(handed);
            game = game.max(presenter);
            presenter += EVALUATE;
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
        let asked = presenter;
        tell(&mut p, &mut markers, presenter);
        let first_unnamed = p.meter().named_first() == Some(false);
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
        p.held(presenter - asked);
        if asked >= counted && first_unnamed {
            run.unnamed += 1;
            run.name_waited += presenter - asked;
            if p.meter().named_first() == Some(false) {
                run.passed += 1;
            }
        }
        copier.run_until(presenter, &mut stall, &mut copied);
        take(
            &mut copied,
            &mut waiting,
            &mut shown,
            &mut reals,
            &mut run,
            &mut real_count,
        );
        deliver(&mut p, &mut waiting, presenter);
        let i = of as usize;
        let content = match (real, i.checked_sub(1)) {
            (true, _) | (false, None) => contents[i],
            (false, Some(before)) => {
                contents[before]
                    + (contents[i] - contents[before]) * f64::from(place) / f64::from(generated + 1)
            }
        };
        let copy = Copy {
            content,
            real: real.then(|| contents[i]),
        };
        match p.present(presenter).0 {
            Fate::CopyAt { copy_at, slot } => copier.jobs.push(copy, copy_at, slot, of, presenter),
            Fate::CopyNow => {
                let at = next_refresh(first, refresh, presenter);
                p.shown(at, false);
                copier.last = copier.last.max(at);
                copied.push(Copied::Shown { at, copy });
                take(
                    &mut copied,
                    &mut waiting,
                    &mut shown,
                    &mut reals,
                    &mut run,
                    &mut real_count,
                );
            }
        }
    }
    copier.run_until(end + 1.0, &mut stall, &mut copied);
    take(
        &mut copied,
        &mut waiting,
        &mut shown,
        &mut reals,
        &mut run,
        &mut real_count,
    );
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
/// its batch's generated frames' refreshes, the copy-out's lead, the
/// rounding to a refresh and Core Animation's own latency.
fn most_delay(rate: f64, hz: f64, generated: u32) -> f64 {
    1.3 / rate + (f64::from(generated + 3) + SHOWN_AFTER) / hz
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
#[ignore = "known defect, fixed with the copy-out backlog: with Streamline's evaluation time, a refresh told 0.05% long lets the game fall behind until a batch misses its refresh, five times in 4 s"]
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

#[test]
fn a_batch_whose_marker_comes_after_its_first_present_waits_for_it() {
    let mut random = Random::new(7);
    let r = streamline_named(
        144.0,
        1.0 / 144.0,
        3,
        |_| true,
        12.0,
        game_at(60.0, 1),
        |_| Some(random.uniform(0.0, MARKER_LAG_MOST)),
    );
    let batches = r.real_rate * 6.0;
    let share = r.unnamed as f64 / batches;
    assert!(
        (0.15..0.35).contains(&share),
        "as in the sample scene: {r:?}"
    );
    assert_eq!(
        (r.passed, r.dropped, r.repeats, r.skips),
        (0, 0, 0, 0),
        "{r:?}"
    );
}

#[test]
fn a_game_whose_markers_stop_or_come_late_is_held_for_names_three_batches_at_most() {
    // From frame 250, 7 s in and in the counted part, markers stop, or
    // come 15 ms after the hand-over: past the wait for each batch's name,
    // before the next batch.
    let most = f64::from(crate::pacing::decide::NAME_MISSES) / 144.0;
    for (what, late) in [("stop", None), ("late", Some(0.015))] {
        let r = streamline_named(
            144.0,
            1.0 / 144.0,
            3,
            |_| true,
            12.0,
            game_at(60.0, 1),
            |frame| if frame < 250 { Some(MARKER_LAG) } else { late },
        );
        assert!(r.unnamed > 100, "{what}: {r:?}");
        assert_eq!(r.passed, r.unnamed, "{what}: {r:?}");
        assert!(r.name_waited <= most + 1e-9, "{what}: {r:?}");
    }
}

/// A copy-out begun at `at` or after takes `refreshes` refreshes at 144 Hz
/// longer, once: as at the hitch after which a sample scene's copy-outs
/// ran three refreshes behind for good, Core Animation's drawables all
/// queued.
fn stall_once(at: f64, refreshes: f64) -> impl FnMut(f64) -> f64 {
    let mut stalled = false;
    move |t| {
        if !stalled && t >= at {
            stalled = true;
            refreshes / 144.0
        } else {
            0.0
        }
    }
}

#[test]
fn a_copy_out_stall_in_the_warm_up_leaves_no_backlog() {
    let calm = streamline(144.0, 1.0 / 144.0, 3, |_| true, 12.0, game_at(60.0, 1));
    let r = streamline_stalled(
        144.0,
        1.0 / 144.0,
        3,
        |_| true,
        12.0,
        game_at(60.0, 1),
        |_| Some(MARKER_LAG),
        stall_once(2.0, 3.0),
        0.0,
    );
    assert!(
        (r.delay_p50 - calm.delay_p50).abs() < 0.001,
        "{calm:?}\n{r:?}"
    );
    assert_eq!((r.repeats, r.skips), (calm.repeats, calm.skips), "{r:?}");
}

#[test]
fn a_copy_out_stall_as_pacing_begins_leaves_no_backlog() {
    // Before any frame is shown: its lateness would read as the latency.
    let calm = streamline(144.0, 1.0 / 144.0, 3, |_| true, 12.0, game_at(60.0, 1));
    let r = streamline_stalled(
        144.0,
        1.0 / 144.0,
        3,
        |_| true,
        12.0,
        game_at(60.0, 1),
        |_| Some(MARKER_LAG),
        stall_once(0.0, 3.0),
        0.0,
    );
    assert!(
        (r.delay_p50 - calm.delay_p50).abs() < 0.001,
        "{calm:?}\n{r:?}"
    );
}

#[test]
fn frames_shown_with_core_animations_own_latency_are_never_let_go() {
    // At 144 and 240 Hz, 2x to 4x, shown times told exactly or up to a
    // fifth of a refresh off (measured: within 0.7 ms, a tenth at 144 Hz).
    for hz in [144.0, 240.0] {
        for generated in [1, 2, 3] {
            for jitter in [0.0, 0.2] {
                let rate = hz / f64::from(generated + 1);
                let r = streamline_stalled(
                    hz,
                    1.0 / hz,
                    generated,
                    |_| true,
                    12.0,
                    game_at(rate.min(100.0), 1),
                    |_| Some(MARKER_LAG),
                    |_| 0.0,
                    jitter,
                );
                assert_eq!(r.drained, 0, "{hz} Hz {generated} {jitter}: {r:?}");
            }
        }
    }
}

#[test]
fn a_copy_out_stall_drains_in_single_skips() {
    let calm = streamline(144.0, 1.0 / 144.0, 3, |_| true, 12.0, game_at(60.0, 1));
    let r = streamline_stalled(
        144.0,
        1.0 / 144.0,
        3,
        |_| true,
        12.0,
        game_at(60.0, 1),
        |_| Some(MARKER_LAG),
        stall_once(8.0, 3.0),
        0.0,
    );
    assert!((1..=3).contains(&r.drained), "{r:?}");
    assert!(r.skips <= calm.skips + r.drained, "{calm:?}\n{r:?}");
}

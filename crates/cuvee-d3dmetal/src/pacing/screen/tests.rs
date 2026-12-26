use super::*;
use crate::pacing::late::LATELY;

const HZ120: f64 = 1.0 / 120.0;
const HZ144: f64 = 1.0 / 144.0;
const HZ60: f64 = 1.0 / 60.0;

/// A screen macOS tells `refresh` of, when it last showed a frame, and how
/// many it showed.
struct Shown {
    screen: Screen,
    refresh: f64,
    at: f64,
    count: usize,
}

impl Shown {
    fn told(refresh: f64) -> Self {
        let mut screen = Screen::default();
        screen.tell(Some(refresh));
        assert!(!screen.shown(None, 1.0, true));
        Self {
            screen,
            refresh,
            at: 1.0,
            count: 0,
        }
    }

    /// A frame ready `early` refreshes before the last one was shown is
    /// shown `gap` refreshes after it, of a game that has to wait for the
    /// display. Whether the refresh to pace by changed.
    fn frame(&mut self, early: f64, gap: f64) -> bool {
        self.frame_of(true, early, gap)
    }

    /// [`Shown::frame`] of a game that `waits` for the display or does not.
    fn frame_of(&mut self, waits: bool, early: f64, gap: f64) -> bool {
        let ready = self.at - early * self.refresh;
        self.at += gap * self.refresh;
        self.count += 1;
        self.screen.shown(Some(ready), self.at, waits)
    }

    /// Frames that all stood ready, shown `gaps` refreshes apart, over and
    /// over, until the refresh to pace by changes: how many it took, None
    /// past `most`.
    fn until_changed(&mut self, gaps: &[f64], most: usize) -> Option<usize> {
        (1..=most).find(|_| self.frame(1.5, gaps[self.count % gaps.len()]))
    }

    /// The refresh to pace by, in refreshes told.
    fn paced(&self) -> f64 {
        self.screen.refresh().map_or(0.0, |r| r / self.refresh)
    }

    /// How far the last frame came from the refreshes slots are counted by,
    /// in those refreshes: a half at most.
    fn off(&self) -> f64 {
        let refresh = self.screen.refresh().expect("known");
        let on = self.screen.refreshed().expect("a frame was shown");
        let away = (self.at - on) / refresh;
        away - away.round()
    }
}

/// The gaps, in refreshes told, of a screen of `hz` that takes `takes`
/// frames a second and shows each at its next refresh, over a second.
fn taken(hz: u32, takes: u32) -> Vec<f64> {
    let on = |n: u32| (f64::from(n * hz) / f64::from(takes)).ceil();
    (0..takes).map(|n| on(n + 1) - on(n)).collect()
}

#[test]
fn the_refresh_told_is_the_shortest_interval() {
    let told = |fastest, slowest, most| Told {
        fastest,
        slowest,
        most,
    };
    let fixed = told(0.006_944_458, 0.006_944_458, 144);
    assert_eq!(fixed.refresh(), Some(0.006_944_458));
    assert!(!fixed.varies());
    // A whole number of frames a second is not the rate of every display.
    let film = told(1.001 / 60.0, 1.001 / 60.0, 60);
    assert_eq!(film.refresh(), Some(1.001 / 60.0));
    let macbook = told(0.008_333_291, 0.041_666_667, 120);
    assert_eq!(macbook.refresh(), Some(0.008_333_291));
    assert!(macbook.varies());
    assert!(
        !told(0.0, FIXED_WITHIN, 0).varies(),
        "as far apart as may be"
    );
}

#[test]
fn a_screen_told_without_intervals_goes_by_its_frames_a_second() {
    let told = Told {
        most: 75,
        ..Told::default()
    };
    assert_eq!(told.refresh(), Some(1.0 / 75.0));
    assert!(!told.varies());
    assert_eq!(Told::default().refresh(), None);
}

#[test]
fn what_macos_tells_is_said_with_its_rates() {
    let told = |fastest, slowest, most| {
        let told = Told {
            fastest,
            slowest,
            most,
        };
        told.to_string()
    };
    assert_eq!(
        told(0.006_944_458, 0.006_944_458, 144),
        "refreshes 144.00 times a second"
    );
    assert_eq!(
        told(0.008_333_291, 0.041_666_667, 120),
        "refreshes 24.00 to 120.00 times a second"
    );
    assert_eq!(told(0.0, 0.0, 0), "tells no refresh");
}

#[test]
fn what_pacing_goes_by_is_said_with_its_rate() {
    let none = Screen::default().to_string();
    assert_eq!(none, "pacing goes by no refresh: the screen tells none");
    let mut s = Shown::told(HZ120);
    assert_eq!(
        s.screen.to_string(),
        "pacing goes by the screen's 120.0 refreshes a second"
    );
    s.until_changed(&[2.0], 1000).expect("held");
    assert_eq!(
        s.screen.to_string(),
        "pacing goes by 60.0 frames a second: the screen takes no more of its 120.0 refreshes"
    );
}

#[test]
fn a_screen_that_shows_a_frame_a_refresh_is_paced_as_told() {
    let mut s = Shown::told(HZ144);
    assert_eq!(s.until_changed(&[1.0], 1000), None);
    assert_eq!(s.screen.refresh(), Some(HZ144));
    assert_eq!(s.screen.held(), None);
}

#[test]
fn a_screen_no_one_tells_of_has_no_refresh() {
    let mut screen = Screen::default();
    assert_eq!(screen.refresh(), None);
    for n in 0..100 {
        let at = 1.0 + f64::from(n) * HZ60;
        assert!(!screen.shown(Some(at - 3.0 * HZ60), at, true));
    }
    assert_eq!(screen.refresh(), None);
    screen.tell(Some(0.0));
    assert_eq!(screen.refresh(), None);
}

/// As a MacBook's screen does with a window in Low Power Mode, told as 120
/// Hz: found out in less than half a second, and to be exactly half the rate.
#[test]
fn a_screen_that_takes_every_other_refresh_is_paced_by_two() {
    let mut s = Shown::told(HZ120);
    let frames = s.until_changed(&[2.0], 1000).expect("held");
    assert!(frames <= WATCHED + 1, "{frames} frames");
    assert_eq!(s.screen.held(), Some(2.0 * HZ120));
    assert_eq!(s.screen.refresh(), Some(2.0 * HZ120));
    assert_eq!(s.until_changed(&[2.0], 5000), None, "and stays so");
}

/// Such a screen changes to the refreshes between now and then: a frame
/// comes one late, and later one comes one early.
#[test]
fn a_frame_a_refresh_off_now_and_then_changes_nothing_of_the_rate() {
    let slips: Vec<f64> = [3.0, 2.0, 2.0, 2.0, 1.0]
        .into_iter()
        .chain([2.0; 35])
        .collect();
    for start in 0..slips.len() {
        let mut gaps = slips.clone();
        gaps.rotate_left(start);
        let mut s = Shown::told(HZ120);
        assert!(s.until_changed(&gaps, 100).is_some(), "from {start}");
        assert_eq!(s.screen.held(), Some(2.0 * HZ120), "from {start}");
        assert_eq!(s.until_changed(&gaps, 5000), None, "from {start}");
    }
}

/// A frame two refreshes late, on a screen that takes every third, and the
/// next as much early: not the shortest gap says which are stalls, but the
/// one in the middle.
#[test]
fn a_short_gap_makes_no_stalls_of_the_others() {
    let mut s = Shown::told(HZ120);
    // Neither is measured by: the first left out, and one not ready early.
    assert!(!s.frame(1.5, 3.0));
    assert!(!s.frame(0.5, 3.0));
    let gaps = [5.0, 1.0].into_iter().chain([3.0; WATCHED - 2]);
    assert_eq!(gaps.filter(|&gap| s.frame(1.5, gap)).count(), 1);
    assert_eq!(s.screen.held(), Some(3.0 * HZ120));
}

/// As with a camera in use: 60 frames a second, whatever the screen is
/// told as, shown on its refreshes.
#[test]
fn any_rate_a_screen_is_held_to_is_measured() {
    for (hz, most) in [
        (75, 150),
        (90, 60),
        (100, 40),
        (144, WATCHED + 1),
        (165, WATCHED + 1),
        (175, WATCHED + 1),
        (240, WATCHED + 1),
    ] {
        let mut s = Shown::told(1.0 / f64::from(hz));
        let gaps = taken(hz, 60);
        let frames = s.until_changed(&gaps, 1000).expect("held");
        assert!(frames <= most, "{hz} Hz: {frames} frames");
        let off = |s: &Shown| (s.paced() * 60.0 / f64::from(hz) - 1.0).abs();
        // From one refresh left out to another, exactly its share of them,
        // where more than a few were.
        let first = if hz <= 90 { 1e-9 } else { 0.05 };
        assert!(off(&s) < first, "{hz} Hz at first: {}", s.paced());
        // Closer the longer it is seen: again after as many frames, and so
        // on for a minute.
        let again = s.until_changed(&gaps, 1000);
        assert!(
            again.is_none_or(|again| again + 1 >= frames),
            "{hz} Hz: again after {again:?} frames, {frames} at first"
        );
        while s.count < 3600 {
            s.until_changed(&gaps, 60);
        }
        assert!(off(&s) < 0.0005, "{hz} Hz: {}", s.paced());
    }
}

/// Nothing shown for two seconds, as while a game loads, soon after the
/// screen was found held. How many refreshes that was could only be told by
/// the rate as it is known by then, and would bear it out.
#[test]
fn a_pause_tells_nothing_of_the_rate() {
    let mut s = Shown::told(1.0 / 100.0);
    let gaps = taken(100, 60);
    s.until_changed(&gaps, 1000).expect("held");
    let off = |s: &Shown| (s.paced() * 60.0 / 100.0 - 1.0).abs();
    assert!(off(&s) > 0.005, "known roughly at first: {}", s.paced());
    s.frame(1.5, 2.0 * 100.0);
    while s.count < 1000 {
        s.until_changed(&gaps, 60);
    }
    assert!(off(&s) < 0.001, "{}", s.paced());
}

/// Paced by the rate found, on a screen that shows some frames later than
/// others, not every frame is ready a whole refresh early: those shown late
/// are not, and the others come sooner after the one ahead.
#[test]
fn the_rate_is_that_of_all_frames_however_early_each_is_ready() {
    let mut s = Shown::told(1.0 / 75.0);
    let gaps = taken(75, 60);
    let gap = |n: usize| gaps[n % gaps.len()];
    s.until_changed(&gaps, 1000).expect("held");
    while s.count < 3600 {
        let n = s.count;
        s.frame(if gap(n) > 1.0 { 0.8 } else { 1.2 }, gap(n));
    }
    assert!((s.paced() / 1.25 - 1.0).abs() < 0.0005, "{}", s.paced());
}

/// Core Animation leaves a refresh out now and then on any screen, and a
/// game does: the held screen refreshed all the same.
#[test]
fn a_refresh_without_a_frame_now_and_then_changes_nothing_of_the_rate() {
    for early in [2.1, -0.5] {
        let mut s = Shown::told(HZ120);
        s.until_changed(&[2.0], 1000).expect("held");
        for n in 0..20_000 {
            let out = n % 300 == 299;
            let changed = s.frame(if out { early } else { 2.1 }, if out { 4.0 } else { 2.0 });
            assert!(!changed, "ready {early} early, frame {n}: {}", s.paced());
        }
    }
}

/// A camera's own clock is not the screen's: 59.94 frames a second of 120,
/// or 60.06.
#[test]
fn a_rate_a_little_off_a_whole_number_of_refreshes_is_told_from_it() {
    for (odd, taken) in [(3.0, 2.002), (1.0, 1.998)] {
        let mut s = Shown::told(HZ120);
        let gaps: Vec<f64> = [2.0; 499].into_iter().chain([odd]).collect();
        s.until_changed(&gaps, 1000).expect("held");
        assert_eq!(s.screen.held(), Some(2.0 * HZ120), "at first");
        while s.count < 20_000 {
            s.until_changed(&gaps, 100);
        }
        assert!((s.paced() - taken).abs() < 0.0005, "{}", s.paced());
    }
}

/// The worst seen in 159 runs on a healthy display of 144 Hz: half a second
/// in which the whole Mac was overloaded, frames 1.6 refreshes apart. And a
/// frame left out in every ten, for good, which no run came near.
#[test]
fn a_healthy_screen_that_leaves_refreshes_out_is_paced_as_told() {
    let worst = [
        4.0, 4.0, 5.0, 5.0, 4.0, 3.0, 2.0, 1.0, 3.0, 2.0, 1.0, 1.0, 2.0, 1.0, 2.0, 1.0, 1.0, 2.0,
        2.0, 1.0, 1.0, 1.0, 1.0, 1.0,
    ];
    let mut s = Shown::told(HZ144);
    for (n, gap) in worst.into_iter().enumerate() {
        // The first six came with none ahead of them.
        assert!(!s.frame(if n < 6 { 0.0 } else { 1.5 }, gap), "frame {n}");
    }
    let mut s = Shown::told(HZ144);
    let gaps = [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.0];
    assert_eq!(s.until_changed(&gaps, 10_000), None);
}

#[test]
fn a_stall_of_the_whole_mac_is_one_frame_however_long() {
    let mut s = Shown::told(HZ144);
    for _ in 0..8 {
        assert!(!s.frame(1.5, 65.0));
        for _ in 0..5 {
            assert!(!s.frame(1.5, 1.0));
        }
    }
    // Stalls are no rate, however many.
    let mut s = Shown::told(HZ144);
    assert_eq!(s.until_changed(&[65.0, 1.0, 1.0, 1.0, 1.0], 1000), None);
    // Nor does one bend the rate a held screen is measured at.
    let mut s = Shown::told(HZ120);
    let mut gaps = [2.0; 100];
    gaps[7] = 65.0;
    assert!(s.until_changed(&gaps, 100).is_some());
    assert_eq!(s.screen.held(), Some(2.0 * HZ120));
}

/// A game slower than the screen leaves refreshes without a new frame
/// itself: its frames come to an empty queue.
#[test]
fn a_game_slower_than_the_screen_is_not_taken_for_a_held_screen() {
    for early in [-1.5, 0.0, 0.5, 0.99] {
        let mut s = Shown::told(HZ144);
        assert!((0..2000).all(|_| !s.frame(early, 2.0)), "early {early}");
        assert_eq!(s.screen.refresh(), Some(HZ144));
    }
    // One ready just that early counts.
    let mut s = Shown::told(HZ144);
    assert!((0..100).any(|_| s.frame(1.0 + 1e-6, 2.0)));
}

/// In Low Power Mode a MacBook's screen shows a game in full screen at every
/// refresh still, but frames take one to four to get there, now more and now
/// less: of those ready a refresh before the one ahead was shown one in three
/// came late, in a run of a game slower than the screen. A screen that takes
/// fewer frames than are made holds the game up.
#[test]
fn frames_late_for_a_game_that_does_not_wait_are_no_sign_of_a_held_screen() {
    let gaps = [1.0, 1.0, 2.0, 1.0, 1.0, 1.0, 1.0, 2.0];
    let mut s = Shown::told(HZ120);
    for n in 0..5_000 {
        assert!(!s.frame_of(false, 1.5, gaps[n % gaps.len()]), "frame {n}");
    }
    // Nor where it waits once in a while.
    for n in 0..5_000 {
        let waits = n % 40 < WATCHED - 1;
        assert!(!s.frame_of(waits, 1.5, gaps[n % gaps.len()]), "frame {n}");
    }
    assert_eq!(s.screen.refresh(), Some(HZ120));
}

#[test]
fn a_frame_not_known_to_be_ready_tells_nothing() {
    let mut s = Shown::told(HZ120);
    for _ in 0..1000 {
        s.at += 2.0 * HZ120;
        assert!(!s.screen.shown(None, s.at, true));
    }
}

#[test]
fn a_frame_never_shown_is_no_frame_of_the_screen() {
    let mut s = Shown::told(HZ144);
    for _ in 0..1000 {
        assert!(!s.screen.shown(Some(s.at - 2.0 * HZ144), 0.0, true));
        assert!(!s.frame(1.5, 1.0));
    }
}

/// Paced by the rate it was held to, a frame takes two refreshes of its own;
/// the screen shows the spare one at once, and the rest come to an empty
/// queue. A refill now and then is shown at once too.
#[test]
fn a_screen_that_takes_every_refresh_again_is_paced_as_told_again() {
    let mut s = Shown::told(HZ120);
    s.until_changed(&[2.0], 1000).expect("held");
    for _ in 0..200 {
        assert!(!s.frame(2.1, 2.0));
    }
    assert!(!s.frame(2.1, 1.0));
    let refilled = |n: usize| n.is_multiple_of(10);
    let frames = (1..=1000)
        .find(|&n| {
            let (early, gap) = if refilled(n) { (1.1, 1.0) } else { (0.1, 2.0) };
            s.frame(early, gap)
        })
        .expect("free");
    assert!(frames <= WATCHED + WATCHED / 8, "{frames} frames");
    assert_eq!(s.screen.held(), None);
    assert_eq!(s.screen.refresh(), Some(HZ120));
    // It can be held again.
    assert!(s.until_changed(&[2.0], WATCHED + 1).is_some());
    assert_eq!(s.screen.held(), Some(2.0 * HZ120));
}

/// The frames of a screen that takes every refresh again may still come in
/// a pattern with one of three ready early. It is shown right after the one
/// ahead then, which a held screen never does.
#[test]
fn an_early_frame_shown_right_after_the_one_ahead_is_no_sign_of_a_held_screen() {
    let mut s = Shown::told(1.0 / 240.0);
    s.until_changed(&[4.0], 1000).expect("held");
    let frames = (1..=1000).find(|frame| {
        let (early, gap) = [(0.0, 7.0), (0.0, 4.0), (1.2, 1.0)][frame % 3];
        s.frame(early, gap)
    });
    assert!(
        frames.is_some_and(|frames| frames <= 40),
        "{frames:?} frames"
    );
    assert_eq!(s.screen.held(), None);
}

/// A game a little slower than the screen has frames wait for it too, as one
/// made for a refresh the screen left out is shown at the next, but leaves
/// one of its refreshes empty now and then: nothing holds it up, and paced as
/// told its frames wait no longer than they have to.
#[test]
fn a_game_a_little_slower_than_a_held_screen_is_paced_as_told() {
    let mut s = Shown::told(HZ120);
    for n in 0..5_000 {
        let empty = n % WATCHED == WATCHED - 1;
        assert!(
            !s.frame_of(false, if empty { 0.4 } else { 1.4 }, 2.0),
            "frame {n}"
        );
    }
    // Once it makes more than the screen takes, the screen counts as held.
    let frames = s.until_changed(&[2.0], 1000).expect("held");
    assert!(frames <= WATCHED + 1, "{frames} frames");
}

/// The queue of a held screen runs empty as well where the game makes fewer
/// frames than it takes: that tells nothing of the screen. After a while of
/// that nothing holds the game up, whatever the screen takes.
#[test]
fn a_held_screen_is_paced_as_told_once_the_game_has_not_waited_for_a_while() {
    // Of a length that adds up without rounding.
    let refresh = 1.0 / 128.0;
    let mut s = Shown::told(refresh);
    s.until_changed(&[2.0], 1000).expect("held");
    // It waits once in a while: its frames are nearly as many.
    for n in 0..5_000 {
        assert!(!s.frame_of(n % 200 == 0, 0.1, 2.0), "frame {n}");
    }
    assert!(!s.frame_of(true, 0.1, 2.0));
    let from = s.at;
    while !s.frame_of(false, 0.1, 2.0) {}
    assert_eq!(s.at - from, LATELY + 2.0 * refresh, "the first past it");
    assert_eq!(s.screen.held(), None);
}

/// A hitch of the game empties the queue for some frames until a refill.
#[test]
fn a_hitch_of_the_game_is_no_sign_of_a_faster_screen() {
    let mut s = Shown::told(HZ120);
    s.until_changed(&[2.0], 1000).expect("held");
    for _ in 0..50 {
        for n in 0..60 {
            assert!(!s.frame(if n < 22 { 0.1 } else { 2.1 }, 2.0), "frame {n}");
        }
    }
    assert_eq!(s.screen.held(), Some(2.0 * HZ120));
}

#[test]
fn a_held_screen_that_takes_still_fewer_frames_is_followed() {
    let mut s = Shown::told(HZ120);
    s.until_changed(&[2.0], 1000).expect("held");
    let frames = s.until_changed(&[4.0], 1000).expect("held longer");
    assert!(frames <= WATCHED + 1, "{frames} frames");
    assert_eq!(s.screen.held(), Some(4.0 * HZ120));
}

#[test]
fn slots_are_counted_from_the_last_frame_shown() {
    let mut screen = Screen::default();
    assert_eq!(screen.refreshed(), None);
    let mut at = 1.0;
    for n in 0..20 {
        // Before a refresh is told as well, and wherever the frame came.
        if n == 10 {
            screen.tell(Some(HZ144));
        }
        at += HZ144 * [1.0, 1.4, 2.0, 0.7][n % 4];
        screen.shown(Some(at - 3.0 * HZ144), at, true);
        assert_eq!(screen.refreshed(), Some(at));
        screen.shown(None, 0.0, true);
        assert_eq!(screen.refreshed(), Some(at));
    }
}

/// On a held screen a frame comes at one of the refreshes told, half a
/// refresh of its own off at half the rate. Were slots counted from it, they
/// would go half a refresh on with it, and as far on again with the next,
/// in its own time.
#[test]
fn a_frame_off_the_refreshes_of_a_held_screen_hardly_moves_them() {
    for gaps in [[3.0, 1.0], [1.0, 3.0]] {
        let mut s = Shown::told(HZ120);
        s.until_changed(&[2.0], 1000).expect("held");
        let before = s.screen.refreshed().expect("a frame was shown");
        for gap in gaps {
            assert!(!s.frame(1.5, gap));
            let on = s.screen.refreshed().expect("a frame was shown");
            let moved = (on - before) / (2.0 * HZ120);
            assert!((moved - moved.round()).abs() < 0.1, "{gaps:?}: {moved}");
        }
        assert_eq!(s.until_changed(&[2.0], 30), None);
        assert!(s.off().abs() < 0.01, "{gaps:?}: {}", s.off());
    }
    // Nor do frames that come now sooner and now later all the time.
    let mut s = Shown::told(HZ144);
    let gaps = taken(144, 60);
    s.until_changed(&gaps, 1000).expect("held");
    let mut last = s.screen.refreshed().expect("a frame was shown");
    for n in 0..2000 {
        let refresh = s.screen.refresh().expect("known");
        s.frame(1.5, gaps[s.count % gaps.len()]);
        let on = s.screen.refreshed().expect("a frame was shown");
        let went = (on - last) / refresh;
        assert!((went - went.round()).abs() < 0.1, "frame {n}: {went}");
        last = on;
    }
}

#[test]
fn a_held_screen_whose_refreshes_moved_for_good_is_followed() {
    for gap in [3.0, 1.0, 2.6] {
        let mut s = Shown::told(HZ120);
        s.until_changed(&[2.0], 1000).expect("held");
        s.frame(1.5, gap);
        assert!(s.off().abs() > 0.1, "{gap}: {}", s.off());
        assert_eq!(s.until_changed(&[2.0], 40), None);
        assert!(s.off().abs() < 0.01, "{gap}: {}", s.off());
    }
}

#[test]
fn a_rate_macos_tells_is_taken_at_once() {
    let mut s = Shown::told(HZ144);
    s.until_changed(&[2.4], 1000).expect("held");
    // Told the same again, as at every frame.
    s.screen.tell(Some(HZ144));
    assert!(s.screen.held().is_some());
    s.screen.tell(Some(HZ60));
    assert_eq!(s.screen.refresh(), Some(HZ60));
    assert_eq!(s.screen.held(), None);
    // Frames of before tell nothing of the new rate: the first shown at it
    // was ready long before, and came late.
    assert!(!s.screen.shown(Some(s.at), s.at + 1.0, true));
    s.screen.tell(None);
    assert_eq!(s.screen.refresh(), None);
}

/// Evidence gathered at one rate is none at another.
#[test]
fn a_rate_told_forgets_what_was_lost_before() {
    let mut s = Shown::told(HZ120);
    for _ in 0..20 {
        assert!(!s.frame(1.5, 2.0));
    }
    s.screen.tell(Some(HZ144));
    s.refresh = HZ144;
    for n in 0..10 {
        assert!(!s.frame(1.5, 2.0), "frame {n}");
    }
}

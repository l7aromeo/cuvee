use super::*;

/// As many refreshes as a 4x game's ring and Core Animation hold.
const MOST: u32 = 9;
/// Seconds from one frame to the next here.
const APART: f64 = 0.0625;

/// A game whose last [`RECENT`] frames each came 1 or 2 refreshes early, the
/// last of them at `now`.
fn steady(now: f64) -> Late {
    let mut late = Late::default();
    let count = RECENT as i64;
    for n in 0..count {
        let at = now - APART * (count - 1 - n) as f64;
        late.came(at, 1 + n % 2, MOST);
        assert_eq!(late.most(), 0, "frame {n}");
    }
    late
}

/// What the game was late by lately, after [`steady`] and frames `early` in
/// turn, each with [`RECENT`] like [`steady`]'s after it.
fn after(early: &[i64]) -> u32 {
    let (mut late, mut now) = (steady(1.0), 1.0);
    for &early in early {
        for early in std::iter::once(early).chain([1; RECENT]) {
            now += APART;
            late.came(now, early, MOST);
        }
    }
    late.most()
}

#[test]
fn a_frame_is_late_by_what_it_is_less_early_than_the_frames_before_it() {
    assert_eq!(after(&[1]), 0, "as the least early of them");
    assert_eq!(after(&[0]), 1);
    assert_eq!(after(&[-2]), 3);
}

#[test]
fn a_game_that_is_late_for_good_is_late_once() {
    let mut late = steady(1.0);
    late.came(2.0, -1, MOST);
    assert_eq!(late.most(), 2);
    for n in 1..2 * RECENT as i64 {
        late.came(2.0 + LATELY / 64.0 * n as f64, -1, MOST);
        assert_eq!(late.most(), 2, "frame {n}");
    }
    late.came(2.0 + 2.0 * LATELY, -1, MOST);
    assert_eq!(late.most(), 0);
}

#[test]
fn of_the_late_frames_the_latest_tells() {
    assert_eq!(after(&[-1, 0]), 2, "one less late after it");
    assert_eq!(after(&[0, -1]), 2, "or before it");
}

#[test]
fn a_late_frame_is_forgotten_after_lately_and_not_before() {
    let mut late = steady(1.0);
    late.came(2.0, -1, MOST);
    // A second later, [`RECENT`] frames on, one less late.
    for n in 1..=RECENT {
        late.came(2.0 + n as f64 / RECENT as f64, 1, MOST);
    }
    late.came(3.25, 0, MOST);
    late.came(2.0 + LATELY, 1, MOST);
    assert_eq!(late.most(), 2);
    late.came(2.25 + LATELY, 1, MOST);
    assert_eq!(late.most(), 1, "the one after it still tells");
    late.came(3.5 + LATELY, 1, MOST);
    assert_eq!(late.most(), 0);
}

#[test]
fn a_frame_later_than_the_queue_is_deep_tells_nothing() {
    let most = i64::from(MOST);
    assert_eq!(after(&[1 - most]), MOST);
    assert_eq!(after(&[-most]), 0, "a pause");
}

#[test]
fn a_game_nothing_is_known_of_is_not_late() {
    let mut late = Late::default();
    for n in 0..RECENT as i64 {
        late.came(1.0 + APART * n as f64, -n, MOST);
    }
    assert_eq!(late.most(), 0);
}

#[test]
fn paced_anew_the_game_is_known_anew() {
    let mut late = steady(1.0);
    late.came(1.5, 0, MOST);
    late.clear();
    assert_eq!(late.most(), 0);
    late.came(2.0, -1, MOST);
    assert_eq!(late.most(), 0);
}

/// Late over and over by as much, the game has one late frame remembered.
#[test]
fn as_many_late_frames_are_kept_as_differ() {
    let (mut late, mut now) = (steady(1.0), 1.0);
    for _ in 0..8 {
        for early in std::iter::once(0).chain([1; RECENT]) {
            now += 0.01;
            late.came(now, early, MOST);
        }
        assert_eq!(late.late.len(), 1, "{:?}", late.late);
    }
}

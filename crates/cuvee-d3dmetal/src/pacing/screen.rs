//! The refresh pacing goes by: the fastest macOS tells of the window's
//! screen, or the longer one the screen takes frames at.
//!
//! macOS tells a screen's rates, and each change of them: a mode picked in
//! Settings or on the monitor, a window moved to another display. It does
//! not tell when a screen takes fewer frames than that. A MacBook's 120 Hz
//! screen shows an ordinary window 60 times a second in Low Power Mode and is
//! told as 120 Hz all the same, and a camera in use in a call held a game to
//! 60 on a display of 144 Hz. Sent twice what the screen takes, frames fill
//! every queue before it: at 4x each came on such a screen 380 ms after the
//! game began it in a simulated game, against 115 when paced by the 60.
//!
//! The frames shown tell. Core Animation fills every refresh it can, so one
//! that was ready a whole refresh before the frame ahead of it was shown
//! comes at the refresh after that one, in recorded runs 99.8 % of the time;
//! where it comes later, the screen left refreshes out. Added up, less
//! the [`SPARED`] a frame that a healthy screen may leave out, they reach
//! [`LOST`] only on a screen that takes fewer frames for good. Once
//! [`WATCHED`] in a row stood ready as well, pacing goes by the time between
//! those frames, whatever holds the screen back. It measures that time closer
//! and closer by the refreshes that went by, those without a new frame too,
//! so neither the game nor a hitch bends it.
//!
//! Such a screen holds the game up, so only frames of a game that has to wait
//! for the display tell of it. A slower game's come late where they take
//! longer to the screen, now more and now less: up to four refreshes for a
//! game in full screen on a MacBook in Low Power Mode, which shows a frame at
//! every refresh all the same.
//!
//! Paced so, with one frame queued to spare ([`drain`](super::drain)),
//! frames are ready that early nearly all the time, each a refresh of the
//! held screen after the one ahead. A screen that takes every refresh again
//! shows the spare at once, and the frames after it come to an empty queue
//! though the game waits for the display: once [`WATCHED`] more of them did
//! than were ready that early, pacing goes by the refresh told again. Were
//! the screen held all the same, that would be found out as it was the first
//! time. The frames of a game that does not wait come to an empty queue on
//! any screen and tell nothing of it. Slower than the screen for [`LATELY`],
//! it is paced as told: nothing piles up then, and slots closer together
//! suit its frames better.

use std::collections::VecDeque;
use std::fmt::{self, Display, Formatter};

use super::late::LATELY;

#[cfg(test)]
mod tests;

/// How far apart the two intervals of a screen may be with its refresh
/// still a fixed one, in seconds: far below the gap between any two rates a
/// display offers.
const FIXED_WITHIN: f64 = 1e-6;

/// The refreshes a healthy screen may leave out for each frame it shows. In
/// 159 recorded runs on a display of 144 Hz, 2.3 million frames, those left
/// out past this never came to 4; so a screen held to a rate less than a
/// tenth under the one told goes unnoticed.
pub const SPARED: f64 = 0.1;

/// The refreshes left out past [`SPARED`] at which the screen takes fewer
/// frames for good: five times the most of those runs, and twice that of one
/// on a MacBook in Low Power Mode. At half the rate told that is 22 frames.
pub const LOST: f64 = 20.0;

/// The most refreshes one frame counts for: a stall of the whole Mac is one
/// frame's, however long.
const MOST_LOST: f64 = 2.0;

/// The gaps between frames remembered while refreshes are left out, to
/// measure the screen's rate by: more than it takes to lose [`LOST`] on a
/// 75 Hz display held to 60, 133.
const MEASURED: usize = 256;

/// A gap past this many times the usual one is a stall, and tells nothing of
/// the rate.
const STALL: f64 = 2.5;

/// How many refreshes told may be too many or too few, over all of a held
/// screen's measured, for a whole number each. A frame comes one late now
/// and then, one or two of 100, and a later one as much early: two such with
/// only one half of them among those measured.
const ENDS: f64 = 2.5;

/// How far a held screen's refreshes move to where a frame came: an eighth
/// of the way. A frame half a refresh off, as every now and then on a screen
/// held to half its rate, moves them by a sixteenth, a millisecond at 60 a
/// second; and refreshes that moved for good are followed in half a second.
const FOLLOWED: f64 = 1.0 / 8.0;

/// How far from the refresh after the last a held screen may show a frame of
/// that refresh, in refreshes of its own: half a one, as above, and a tenth
/// for how far off its refreshes are followed at the time. Half a refresh is
/// as near to the one after that, and of the two the next is the likely one:
/// a rate a little off a whole number of refreshes comes to such a frame
/// with none left out.
const NEXT_WITHIN: f64 = 0.6;

/// The frames in a row that show whether the game makes more than the screen
/// takes, and whether a held screen still is held: half a second at 60 a
/// second. A game slower than the screen by a thirtieth leaves one refresh
/// empty among them, and a hitch empties the queue for fewer.
pub const WATCHED: usize = 32;

/// What macOS tells of a screen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Told {
    /// The shortest and the longest time between two frames, in seconds
    /// (NSScreen's `minimumRefreshInterval` and `maximumRefreshInterval`):
    /// the same on a screen of a fixed refresh.
    pub fastest: f64,
    pub slowest: f64,
    /// The most frames a second, a whole number
    /// (`maximumFramesPerSecond`).
    pub most: isize,
}

impl Told {
    /// The fastest refresh in seconds, None where macOS tells none. The
    /// whole number of frames a second stands in for an interval not told
    /// alone: it is 60 for a display of 59.94 Hz too.
    pub fn refresh(self) -> Option<f64> {
        if self.fastest > 0.0 {
            Some(self.fastest)
        } else {
            (self.most > 0).then_some(1.0 / self.most as f64)
        }
    }

    /// Whether the screen can vary its refresh (VRR).
    pub fn varies(self) -> bool {
        self.slowest - self.fastest > FIXED_WITHIN
    }
}

impl Display for Told {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self.refresh() {
            None => f.write_str("tells no refresh"),
            Some(fastest) if self.varies() => write!(
                f,
                "refreshes {:.2} to {:.2} times a second",
                1.0 / self.slowest,
                1.0 / fastest
            ),
            Some(fastest) => write!(f, "refreshes {:.2} times a second", 1.0 / fastest),
        }
    }
}

/// The screen of one swap chain's window.
#[derive(Clone, Debug, Default)]
pub struct Screen {
    told: Option<f64>,
    held: Option<f64>,
    /// When it last showed a frame, None since another refresh was told.
    last: Option<f64>,
    /// The refreshes it left out past what it is spared, and the gaps before
    /// the frames ready early since that was last none, but for the first,
    /// in seconds: from one refresh left out to another they are the
    /// screen's own share of long and short.
    lost: f64,
    gaps: VecDeque<f64>,
    /// The frames in a row that were ready early while the game waited.
    queued: usize,
    /// When a held screen refreshed last ([`Screen::refreshed`]).
    on: f64,
    /// The refreshes a held screen's rate is measured by, how long they
    /// took, in seconds, and how many they are to be when it is measured
    /// again.
    refreshes: f64,
    time: f64,
    next: f64,
    /// How many more of a held screen's frames came to an empty queue than
    /// were ready early, never below 0, since the game last did not wait;
    /// and when it last did.
    lone: f64,
    waited: f64,
}

impl Screen {
    /// macOS tells `refresh`, in seconds, as the screen's fastest; None
    /// while it tells none. Another one than before is gone by at once, and
    /// nothing seen before it counts but when a frame was last shown.
    pub fn tell(&mut self, refresh: Option<f64>) {
        let told = refresh.filter(|refresh| *refresh > 0.0);
        if told != self.told {
            *self = Self {
                told,
                ..Self::default()
            };
        }
    }

    /// The refresh to pace by, None while none is known.
    pub fn refresh(&self) -> Option<f64> {
        self.held.or(self.told)
    }

    /// When the screen refreshed, None before it showed a frame: the time
    /// slots are counted from. That is when it last showed one. A held
    /// screen shows some a part of its refresh off, on the refreshes told in
    /// between; slots counted from such a frame would move as far, and back
    /// with the next, and end up a refresh further on now and then, with the
    /// frame meant to be queued kept waiting before the queue instead. So
    /// there it is the refresh meant, moved a little to where the frame came
    /// (`FOLLOWED`).
    pub fn refreshed(&self) -> Option<f64> {
        self.held.map(|_| self.on).or(self.last)
    }

    /// The time between two frames the screen takes, while that is longer
    /// than the refresh told.
    pub fn held(&self) -> Option<f64> {
        self.held
    }

    /// A frame whose copy-out ended at `ready` (None: not known) was shown
    /// at `at` (0: never), of a game that `waits` for the display. Whether
    /// the refresh to pace by changed.
    pub fn shown(&mut self, ready: Option<f64>, at: f64, waits: bool) -> bool {
        if at <= 0.0 {
            return false;
        }
        let before = self.held;
        if let (Some(told), Some(last)) = (self.told, self.last.replace(at)) {
            let early = ready.is_some_and(|ready| last - ready >= told);
            let gap = early.then_some(at - last);
            self.follow(at, at - last);
            self.add_up(told, at, gap.filter(|_| waits));
            if ready.is_some() {
                self.watch(at, gap, waits);
            }
        }
        self.held != before
    }

    /// A held screen refreshed at `at`, where it showed a frame, `gap`
    /// seconds after the last: moves its refreshes there a little, and
    /// counts those gone by.
    fn follow(&mut self, at: f64, gap: f64) {
        let Some(held) = self.held else { return };
        let since = (at - self.on) / held;
        let gone = if (since - 1.0).abs() <= NEXT_WITHIN {
            1.0
        } else {
            since.round()
        };
        if gap <= STALL * held {
            self.refreshes += gone;
            self.time += gap;
        }
        let meant = self.on + gone * held;
        self.on = meant + FOLLOWED * (at - meant);
    }

    /// Adds up the refreshes left out before a frame shown at `at`: one
    /// ready early of a game that waits, `gap` seconds after the last, or
    /// (None) any other, which tells of none.
    fn add_up(&mut self, told: f64, at: f64, gap: Option<f64>) {
        self.queued = gap.map_or(0, |_| self.queued + 1);
        if let Some(gap) = gap {
            if self.lost > 0.0 {
                if self.gaps.len() == MEASURED {
                    self.gaps.pop_front();
                }
                self.gaps.push_back(gap);
            }
            let refresh = self.held.unwrap_or(told);
            self.lost += (gap / refresh - 1.0).min(MOST_LOST);
        }
        self.lost = (self.lost - SPARED).min(LOST);
        if self.lost <= 0.0 {
            self.forget();
            self.measure(told);
        } else if self.lost >= LOST && self.queued >= WATCHED {
            self.hold(told, at);
        }
    }

    /// Nothing was left out so far.
    fn forget(&mut self) {
        self.lost = 0.0;
        self.gaps.clear();
    }

    /// The screen, last refreshed at `at`, takes frames less often than
    /// pacing goes by: from here on it goes by the time between them. Not
    /// when they came no less often but for stalls.
    fn hold(&mut self, told: f64, at: f64) {
        let mut gaps: Vec<f64> = self.gaps.iter().copied().collect();
        self.forget();
        gaps.sort_by(f64::total_cmp);
        let middle = gaps.get(gaps.len() / 2).copied().unwrap_or_default();
        gaps.retain(|gap| *gap <= STALL * middle);
        let (refreshes, time) = (gaps.len() as f64, gaps.iter().sum());
        let taken = between(time, refreshes, told);
        if taken > self.held.unwrap_or(told) {
            self.held = Some(taken);
            self.on = at;
            (self.refreshes, self.time) = (refreshes, time);
            self.next = 2.0 * refreshes;
            (self.lone, self.waited) = (0.0, at);
        }
    }

    /// Measures the rate of a held screen again, each time there are twice
    /// as many refreshes to do it by, and closer each time. Not while some
    /// are left out: the rate may be about to change, and those of before
    /// are then none of the new one's.
    fn measure(&mut self, told: f64) {
        if self.held.is_some() && self.refreshes >= self.next {
            self.held = Some(between(self.time, self.refreshes, told));
            self.next = 2.0 * self.refreshes;
        }
    }

    /// A held screen showed a frame at `at`, `gap` seconds after the last
    /// where it was ready early, of a game that `waits`: goes by the refresh
    /// told again once most come to an empty queue though it waits, or it
    /// has not for long.
    ///
    /// One ready early speaks for a held screen by how much of its refresh
    /// the gap is: a screen that takes more shows it right after the one
    /// ahead.
    fn watch(&mut self, at: f64, gap: Option<f64>, waits: bool) {
        let Some(held) = self.held else { return };
        if waits {
            let refreshes = gap.unwrap_or_default() / held;
            self.lone = (self.lone + 1.0 - 2.0 * refreshes).max(0.0);
            self.waited = at;
        } else {
            self.lone = 0.0;
        }
        if self.lone >= WATCHED as f64 || at - self.waited > LATELY {
            self.held = None;
            self.forget();
        }
    }
}

/// What the trace says once the refresh to pace by is another.
impl Display for Screen {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let Some(told) = self.told.map(|refresh| 1.0 / refresh) else {
            return f.write_str("pacing goes by no refresh: the screen tells none");
        };
        match self.held.map(|refresh| 1.0 / refresh) {
            Some(held) => write!(
                f,
                "pacing goes by {held:.1} frames a second: the screen takes no more of its {told:.1} refreshes"
            ),
            None => write!(
                f,
                "pacing goes by the screen's {told:.1} refreshes a second"
            ),
        }
    }
}

/// The time from one refresh to the next of a held screen told to refresh
/// every `told` seconds, when `refreshes` of its own took `time`: a whole
/// number of those told where it is one but for [`ENDS`], else what they took
/// each.
fn between(time: f64, refreshes: f64, told: f64) -> f64 {
    let each = time / refreshes;
    let whole = (each / told).round() * told;
    if (each - whole).abs() * refreshes <= ENDS * told {
        whole
    } else {
        each
    }
}

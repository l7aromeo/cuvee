//! Frame pacing: when each frame D3DMetal presents reaches the display.
//!
//! With frame generation a batch is one real frame and the frames
//! generated before it, presented together. Shown as they come, they bunch
//! up and the motion stutters. Games turn their own vsync off while frame
//! generation is on and leave pacing to NVIDIA's driver; under D3DMetal
//! nothing takes that part. So pacing does it, whatever present interval
//! the game passes: every frame gets a refresh of its own at its content
//! time plus one steady delay, none is dropped, and a game faster than
//! refresh / N is held to it ([`meter`]). For a game asking for vsync
//! without frame generation it does what DXGI's flip-model queue does
//! ([`fifo`]). A window that shows nothing is never held ([`decide`]).
//!
//! A refresh is the screen's fastest as macOS tells it, whatever that is
//! and whenever it changes, or the time between two frames the screen takes
//! where it is seen to take fewer ([`screen`]).
//!
//! To present a frame at its refresh, the library owns the drawable it
//! presents. D3DMetal renders into one of the library's own textures
//! ([`ring`]); at D3DMetal's present the frame's fate is decided
//! ([`decide`]), and shortly before its slot ([`lead`]), or sooner behind
//! another frame ([`meter::Meter::copy_at`]), the presenter thread
//! ([`presenter`]) takes a drawable of Core Animation's, copies the frame in
//! and presents it at once.
//!
//! The ring holds at most [`ring::MOST_RING_BYTES`], about 600 MB: 8x at
//! 4K HDR. A layer that would need more gets Core Animation's own
//! drawables, and pacing turns itself off for it, frames shown as they
//! come, until the need fits again; the trace says so once.
//!
//! The NGX layer hands each batch's count over without waiting, at the
//! batch's first interpolator encode on D3DMetal's thread, with the
//! `PRESENT_START` its real frame goes by ([`handoff`], [`reflex`]); only
//! then is frame generation known to be on, and with which N. Which frame
//! of its batch each present shows is told by the copies that hand the
//! frames over to be presented ([`handed`]).
//!
//! Everything here is safe code on values: times in seconds on the host
//! clock, slot numbers, pixel formats by their `MTLPixelFormat` values.
//! `cuvee-d3dmetal-shim` owns the textures, events, drawables and the
//! thread.

pub mod decide;
pub mod drain;
pub mod fifo;
pub mod gpu;
pub mod handed;
pub mod handoff;
pub mod late;
pub mod latency;
pub mod layers;
pub mod lead;
pub mod meter;
pub mod order;
pub mod presenter;
pub mod reflex;
pub mod ring;
pub mod screen;
#[cfg(test)]
mod sim;
pub mod skips;
pub mod sleep;

pub use decide::{Fate, Pacer};

/// When the copy-out of a frame for the refresh at `slot` starts, `ahead`
/// seconds before it ([`lead`]).
///
/// The copy-out is presented at once, never for a time: Core Animation
/// shows a drawable presented for a time one refresh after the refresh
/// asked for, whatever the time, while one presented at once reaches the
/// display at the next refresh.
pub fn copy_start(slot: f64, ahead: f64) -> f64 {
    slot - ahead
}

/// The refresh used while no screen is known yet: 60 Hz, the slowest
/// display a Mac drives.
pub const UNKNOWN_REFRESH: f64 = 1.0 / 60.0;

/// Slack for times built from sums of refreshes: a nanosecond, far below
/// any refresh, so float rounding never decides a comparison.
const TIME_SLACK: f64 = 1e-9;

/// How close past a refresh, in refreshes, a time still counts as on it
/// when rounding up to the grid: float rounding of a time built on the grid
/// must not push it to the next refresh.
const ON_GRID: f64 = 1e-6;

/// The first refresh at or after `t`, on the grid of `refresh` through
/// `anchor` (a time a frame reached the display).
pub(crate) fn next_refresh(anchor: f64, refresh: f64, t: f64) -> f64 {
    anchor + ((t - anchor) / refresh - ON_GRID).ceil() * refresh
}

/// The refresh nearest `t`, on the grid of `refresh` through `anchor`.
pub(crate) fn nearest_refresh(anchor: f64, refresh: f64, t: f64) -> f64 {
    anchor + ((t - anchor) / refresh).round() * refresh
}

/// Whether a time `t` ahead is past `limit`, by more than [`TIME_SLACK`]:
/// a time built from sums of refreshes that is the limit, give or take
/// rounding, is within it.
pub(crate) fn past(t: f64, limit: f64) -> bool {
    t > limit + TIME_SLACK
}

/// The refresh, in seconds, that slots are placed by: the screen's when it
/// is known, else [`UNKNOWN_REFRESH`].
pub fn refresh_or_default(screen: Option<f64>) -> f64 {
    screen.filter(|r| *r > 0.0).unwrap_or(UNKNOWN_REFRESH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_out_starts_its_lead_before_its_slot() {
        assert!((copy_start(1.0, 0.002) - 0.998).abs() < 1e-12);
    }

    #[test]
    fn a_known_screen_gives_its_refresh() {
        assert_eq!(refresh_or_default(Some(1.0 / 144.0)), 1.0 / 144.0);
    }

    #[test]
    fn a_time_on_the_grid_or_a_hair_past_it_stays_on_that_refresh() {
        assert!((next_refresh(1.0, 0.01, 1.03) - 1.03).abs() < 1e-12);
        assert!((next_refresh(1.0, 0.01, 1.03 + 1e-10) - 1.03).abs() < 1e-12);
        assert!((next_refresh(1.0, 0.01, 1.0301) - 1.04).abs() < 1e-12);
        assert!((next_refresh(1.0, 0.01, 0.985) - 0.99).abs() < 1e-12);
    }

    #[test]
    fn the_nearest_refresh_rounds_either_way() {
        assert!((nearest_refresh(1.0, 0.01, 1.0349) - 1.03).abs() < 1e-12);
        assert!((nearest_refresh(1.0, 0.01, 1.0351) - 1.04).abs() < 1e-12);
        assert!((nearest_refresh(1.0, 0.01, 0.9951) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn no_screen_or_a_zero_refresh_gives_60_hz() {
        assert_eq!(refresh_or_default(None), UNKNOWN_REFRESH);
        assert_eq!(refresh_or_default(Some(0.0)), UNKNOWN_REFRESH);
        assert!(
            (UNKNOWN_REFRESH - 0.016_667).abs() < 1e-6,
            "{UNKNOWN_REFRESH}"
        );
    }

    #[test]
    fn a_time_at_the_limit_give_or_take_rounding_is_within_it() {
        assert!(!past(0.03, 0.03));
        assert!(!past(TIME_SLACK, 0.0), "the slack itself is within");
        assert!(!past(0.03 + 1e-12, 0.03), "rounding is not past");
        assert!(past(0.03 + 1e-6, 0.03));
        assert!(!past(0.02, 0.03));
    }
}

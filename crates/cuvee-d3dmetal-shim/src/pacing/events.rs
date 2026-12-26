//! Pacing's events, one line each, in the file `CUVEE_TRACE_EVENTS` names:
//! what became of every frame D3DMetal presented, for measuring pacing
//! and for bug reports. Off, and free, without the variable.
//!
//! - `Z <t> <slept> <late>`: the game asked in Reflex's `Sleep` at `t`, was
//!   to be held `slept` seconds before its next frame and went on `late`
//!   seconds after that;
//! - `H <t> <held>`: a ring drawable handed out at `t`, the game held
//!   `held` seconds for its slot;
//! - `D <t> <ring drawable> r`: D3DMetal presented a ring drawable;
//! - `V <t> G <index> <batch>` or `V <t> R <batch>`: the present at `t`
//!   shows the generated frame `index` of batch `batch`, or that batch's
//!   real frame, as the frame generation handed it over; a present without
//!   one was told nothing;
//! - `G <t> <frame> <generated> <start> <seen> <own> <batch>`: real frame
//!   `frame`'s batch began, with `generated` frames before it (frame 0: not
//!   known yet), named by `PRESENT_START` number `start`; its evaluation
//!   saw number `seen`, and frame generation said it was for number `own`
//!   (0: it did not say). Batches are numbered in the order they begin;
//! - `R <ring drawable> <P|A|X> <at> <index> <generated> <frame>`: copied
//!   at once (P), scheduled to be copied at `at` (A), or not shown, a
//!   drained batch's dropped frame (X), as the frame `index`
//!   of real frame `frame`'s batch of `generated` and its real frame
//!   (index 0: a plain frame, of no batch; frame 0: the batch's start had
//!   not come, and an A is placed by its estimated content time);
//! - `C <t> <ring drawable> <real drawable> <slot>`: copied into a real
//!   drawable of Core Animation's, whose present and shown time follow;
//! - `N <t> <waited>`: Core Animation's `nextDrawable` for a copy-out
//!   returned at `t` after `waited` seconds;
//! - `J <t> <copy at>` and `K <t>`: the presenter began a copy-out due at
//!   `copy at`, and was done with it;
//! - `Q <ring drawable> <t>`: the copy-out's command buffer was scheduled;
//! - `B <ring drawable> <gpu start> <gpu end> <t>`: it completed, its GPU
//!   time and when its completion was told;
//! - `S <ring drawable> <shown> <ready>`: its copy reached the display at
//!   `shown` (0: never shown), the GPU done with it at `ready` (0: not told
//!   by then);
//! - `F <t> <refresh>`: from `t` on frames are paced by a refresh of
//!   `refresh` seconds: the fastest macOS tells of the screen, or the time
//!   between two frames it takes where that is longer (0: none known);
//! - `M <t> <type> <frame> <thread>`: the game's `SetLatencyMarker` of
//!   `type` (`SimulationStart`, `PresentStart`, ...) for frame id `frame`,
//!   on that thread;
//! - `W <t> <waited>`: Core Animation's own drawable handed out instead of
//!   a ring slot, after `waited` seconds: its frame is shown as presented,
//!   outside pacing;
//! - `U <t> <slot> <content slot>`: a frame placed at `slot`, whose content
//!   time and delay, or when it was asked for, gave it `content slot`
//!   (earlier when the schedule runs behind or the game ahead): the drain
//!   counts lateness from the content slot;
//! - `P <t> <floor> <rises> <falls> <probes> <probed> <wait> <ask> <owed>
//!   <pending> <drains> <refills> <later> <earlier>`: the drain's state,
//!   once a second while frames are shown: its floor in refreshes, how
//!   often it rose, fell and was lowered to probe, whether a probe is
//!   unproved (1) and the seconds the next probe waits, the round under way
//!   (what it asks, batches owed and awaited), the batches drained and
//!   refilled so far, and the refreshes the game's clock was moved later
//!   and earlier in their place.
//!
//! Times are seconds on the host clock (`mach_absolute_time`), the clock
//! Core Animation's `presentedTime` and other tracers use, so their files
//! merge into one order by time.

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::OnceLock;

use cuvee_d3dmetal::pacing::Fate;
use cuvee_d3dmetal::pacing::drain::Drain;
use cuvee_d3dmetal::pacing::handed::Handed;
use cuvee_d3dmetal::pacing::meter::Decision;
use cuvee_d3dmetal::pacing::reflex::{Kind, Seen};

use super::lock::Lock;
use crate::log;

/// The variable naming the file.
const EVENTS_ENV: &str = "CUVEE_TRACE_EVENTS";

static FILE: OnceLock<Option<Lock<File>>> = OnceLock::new();

/// Opens the file, once, if the variable names one.
pub(super) fn start() {
    FILE.get_or_init(|| {
        let path = std::env::var_os(EVENTS_ENV)?;
        match OpenOptions::new().create(true).append(true).open(&path) {
            Ok(file) => Some(Lock::new(file)),
            Err(error) => {
                log::say(format_args!("pacing: no events file ({error})"));
                None
            }
        }
    });
}

/// Writes one line, in one write; a line that cannot be written is lost.
fn write(line: std::fmt::Arguments<'_>) {
    if let Some(Some(file)) = FILE.get() {
        let line = format!("{line}\n");
        let _ = file.lock().write_all(line.as_bytes());
    }
}

fn on() -> bool {
    matches!(FILE.get(), Some(Some(_)))
}

/// Whether events are written: handlers that only feed them are added
/// only then.
pub(super) fn tracing() -> bool {
    on()
}

/// `nextDrawable` for a copy-out returned at `t` after `waited`.
pub(super) fn drawable(t: f64, waited: f64) {
    if on() {
        write(format_args!("N {t:.7} {waited:.7}"));
    }
}

/// The presenter began a copy-out due at `copy_at`, at `t`.
pub(super) fn job(t: f64, copy_at: f64) {
    if on() {
        write(format_args!("J {t:.7} {copy_at:.7}"));
    }
}

/// The presenter was done with its copy-out at `t`.
pub(super) fn job_done(t: f64) {
    if on() {
        write(format_args!("K {t:.7}"));
    }
}

/// `ring`'s copy-out command buffer was scheduled at `t`.
pub(super) fn scheduled(ring: *const c_void, t: f64) {
    if on() {
        write(format_args!("Q {ring:p} {t:.7}"));
    }
}

/// `ring`'s copy-out command buffer completed: its GPU start and end, and
/// `t`, when that was told.
pub(super) fn completed(ring: *const c_void, start: f64, end: f64, t: f64) {
    if on() {
        write(format_args!("B {ring:p} {start:.7} {end:.7} {t:.7}"));
    }
}

/// Real frame `frame`'s batch, number `number`, began at `t` (frame 0: not
/// known yet), named by `PRESENT_START` number `start`; its evaluation saw
/// `seen`.
pub(super) fn batch(t: f64, number: u64, frame: u64, generated: u32, start: u64, seen: Seen) {
    if on() {
        let (last, own) = (seen.last.unwrap_or(0), seen.own.unwrap_or(0));
        write(format_args!(
            "G {t:.7} {frame} {generated} {start} {last} {own} {number}"
        ));
    }
}

/// The game asked in `Sleep` at `t`, was to be held `slept` seconds and went
/// on `late` seconds after that.
pub(super) fn slept(t: f64, slept: f64, late: f64) {
    if on() {
        write(format_args!("Z {t:.7} {slept:.7} {late:.7}"));
    }
}

/// A ring drawable was handed out at `t` after `held` seconds of waiting.
pub(super) fn held(t: f64, held: f64) {
    if on() {
        write(format_args!("H {t:.7} {held:.7}"));
    }
}

/// D3DMetal presented `ring` at `t`.
pub(super) fn present(t: f64, ring: *const c_void) {
    if on() {
        write(format_args!("D {t:.7} {ring:p} r"));
    }
}

/// The present at `t` shows `shows`, as the frame generation handed it
/// over.
pub(super) fn told(t: f64, shows: Handed) {
    if on() {
        match shows {
            Handed::Generated { batch, index } => {
                write(format_args!("V {t:.7} G {index} {batch}"));
            }
            Handed::Real { batch } => write(format_args!("V {t:.7} R {batch}")),
        }
    }
}

/// What pacing decided for `ring`'s frame.
pub(super) fn decided(ring: *const c_void, now: f64, fate: Fate, decision: Decision) {
    if !on() {
        return;
    }
    let (what, at) = match fate {
        Fate::CopyNow => ('P', now),
        Fate::CopyAt { copy_at, .. } => ('A', copy_at),
        Fate::Drop => ('X', now),
    };
    write(format_args!(
        "R {ring:p} {what} {at:.7} {} {} {}",
        decision.index, decision.generated, decision.frame
    ));
}

/// `ring`'s copy, which the GPU was done with at `ready` (0: not told yet),
/// reached the display at `shown` (0: never).
pub(super) fn shown(ring: *const c_void, shown: f64, ready: f64) {
    if on() {
        write(format_args!("S {ring:p} {shown:.7} {ready:.7}"));
    }
}

/// Frames are paced by a refresh of `refresh` seconds from `t` on (0: none
/// known).
pub(super) fn paced_by(t: f64, refresh: f64) {
    if on() {
        write(format_args!("F {t:.7} {refresh:.7}"));
    }
}

/// The game's `SetLatencyMarker` of type `kind` for frame `frame` at `t`.
pub(super) fn marker(t: f64, kind: Kind, frame: u64) {
    if on() {
        let thread = std::thread::current().id();
        write(format_args!("M {t:.7} {kind:?} {frame} {thread:?}"));
    }
}

/// A frame was placed at `t` for `slot`, its content slot `content`.
pub(super) fn placed(t: f64, slot: f64, content: f64) {
    if on() {
        write(format_args!("U {t:.7} {slot:.7} {content:.7}"));
    }
}

/// The drain's state at `t`.
pub(super) fn drain(t: f64, drain: &Drain) {
    if !on() {
        return;
    }
    let (ask, owed, pending) = drain.round_state();
    write(format_args!(
        "P {t:.7} {} {} {} {} {} {} {ask:?} {owed} {pending} {} {} {} {}",
        drain.floor(),
        drain.rises(),
        drain.falls(),
        drain.probes(),
        u8::from(drain.probed()),
        drain.probe_wait(),
        drain.drains(),
        drain.refills(),
        drain.later(),
        drain.earlier()
    ));
}

/// Core Animation's own drawable was handed out at `t` after `waited`.
pub(super) fn own_drawable(t: f64, waited: f64) {
    if on() {
        write(format_args!("W {t:.7} {waited:.7}"));
    }
}

/// `ring`'s frame was copied at `t` into `real`, from ring slot `slot`.
pub(super) fn copied(t: f64, ring: *const c_void, real: *const c_void, slot: usize) {
    if on() {
        write(format_args!("C {t:.7} {ring:p} {real:p} {slot}"));
    }
}

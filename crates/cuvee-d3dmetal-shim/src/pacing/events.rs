//! Pacing's events, one line each, in the file `CUVEE_TRACE_EVENTS` names:
//! what became of every frame D3DMetal presented, for measuring pacing
//! and for bug reports. Off, and free, without the variable.
//!
//! - `H <t> <held>`: a ring drawable handed out at `t`, the game held
//!   `held` seconds for its slot;
//! - `D <t> <ring drawable> r`: D3DMetal presented a ring drawable;
//! - `G <t> <frame> <generated> <start> <seen>`: real frame `frame`'s batch
//!   began, with `generated` frames before it (frame 0: not known yet),
//!   named by `PRESENT_START` number `start`; its evaluation saw `seen`;
//! - `N <t> <start> <frame>`: the presenter took the batch named by start
//!   `start`, real frame `frame` (0: none, that start had not come);
//! - `R <ring drawable> <P|A> <at> <index> <generated> <frame>`: copied at
//!   once (P) or scheduled to be copied at `at` (A), as the frame `index`
//!   of real frame `frame`'s batch of `generated` and its real frame;
//! - `C <t> <ring drawable> <real drawable> <slot>`: copied into a real
//!   drawable of Core Animation's, whose present and shown time follow.
//!
//! Times are seconds on the host clock (`mach_absolute_time`), the clock
//! Core Animation's `presentedTime` and other tracers use, so their files
//! merge into one order by time.

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::OnceLock;

use cuvee_d3dmetal::pacing::Fate;
use cuvee_d3dmetal::pacing::meter::Decision;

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

/// Real frame `frame`'s batch began at `t` (frame 0: not known yet),
/// named by `PRESENT_START` number `start`; its evaluation saw number
/// `seen`. A `start` other than `seen` is a batch whose start came after
/// its evaluation.
pub(super) fn batch(t: f64, frame: u64, generated: u32, start: u64, seen: u64) {
    if on() {
        write(format_args!("G {t:.7} {frame} {generated} {start} {seen}"));
    }
}

/// The presenter took the batch named by `PRESENT_START` number `start`
/// at `t`, with its frame, or none (0) when that start had not come.
pub(super) fn named(t: f64, start: u64, frame: Option<u64>) {
    if on() {
        let frame = frame.unwrap_or(0);
        write(format_args!("N {t:.7} {start} {frame}"));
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

/// What pacing decided for `ring`'s frame.
pub(super) fn decided(ring: *const c_void, now: f64, fate: Fate, decision: Decision) {
    if !on() {
        return;
    }
    let (what, at) = match fate {
        Fate::CopyNow => ('P', now),
        Fate::CopyAt { copy_at, .. } => ('A', copy_at),
    };
    write(format_args!(
        "R {ring:p} {what} {at:.7} {} {} {}",
        decision.index, decision.generated, decision.frame
    ));
}

/// `ring`'s frame was copied at `t` into `real`, from ring slot `slot`.
pub(super) fn copied(t: f64, ring: *const c_void, real: *const c_void, slot: usize) {
    if on() {
        write(format_args!("C {t:.7} {ring:p} {real:p} {slot}"));
    }
}

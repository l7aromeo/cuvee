//! What the library says on stderr, when `CUVEE_TRACE` is set.

use std::fmt::Arguments;
use std::io::Write;
use std::sync::OnceLock;

use cuvee_d3dmetal::nvapi::{Call, Refusal, Status};
use cuvee_d3dmetal::tally::{Tallies, Tally};

/// Whether anything is said; read once, as the library loads.
static TRACE: OnceLock<bool> = OnceLock::new();

/// Reads `CUVEE_TRACE`.
pub(crate) fn start() {
    let _ = TRACE.set(std::env::var_os("CUVEE_TRACE").is_some());
}

/// Writes one line, in one write so that lines of several threads stay
/// apart. A line that cannot be written is lost: the game goes on.
pub(crate) fn say(line: Arguments<'_>) {
    if TRACE.get() == Some(&true) {
        let line = format!("cuvee: {line}\n");
        let _ = std::io::stderr().write_all(line.as_bytes());
    }
}

/// Says what happened on the occasions `tally` picks.
pub(crate) fn count(tally: &Tally, line: Arguments<'_>) {
    if let Some(time) = tally.count() {
        say(format_args!("{line} ({time})"));
    }
}

/// Says why `call` is refused, and gives the answer for the game.
pub(crate) fn refuse(call: Call, refusal: Refusal) -> Status {
    static REFUSED: Tallies = Tallies::new();
    let Refusal { status, why } = refusal;
    count(
        REFUSED.of(call),
        format_args!("{} refused: {why}, answered {}", call.name(), status.0),
    );
    status
}

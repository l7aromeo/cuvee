//! What a GPTK job says of itself: its steps, the lines it logs around each
//! CrossOver and bottle, and why it stops short when cancelled or when no
//! CrossOver has GPTK to copy. The engine says them as it runs, and sample
//! mode's made-up GPTK install, which runs no job, says them through
//! cuvee-ffi; one source, so a rewording reaches both. What an install
//! logs of the files it changes is `gptk::install`'s own.

use crate::jobs;

/// The step a job shows while it reads the signing key.
pub use crate::signing::KEYCHAIN_STEP;

/// The step while Apple's disk image comes down.
pub const DOWNLOADING: &str = "Downloading GPTK";
/// The step while the image is opened and its files' signatures checked.
pub const CHECKING: &str = "Checking GPTK";
/// The log line of a target the job changed.
pub const DONE: &str = "done";
/// Why a CrossOver was left alone when the job was cancelled before it.
pub const CANCELLED_BEFORE_INSTALL: &str =
    "Cancelled before GPTK went in, so it was left as it was.";
/// Why a bottle was left alone when the job was cancelled before it.
pub const CANCELLED_BEFORE_BOTTLE: &str =
    "Cancelled before GPTK reached it, so it was left as it was.";
/// Why a bottle named with CrossOvers is left alone when none of them
/// ended the job with Cuvee's GPTK.
pub const NONE_NAMED_HAS_GPTK: &str =
    "No CrossOver named ended with Cuvee's GPTK in place, so it was left as it was.";
/// Why a bottle named alone is left alone when no CrossOver holds Cuvee's
/// GPTK to copy from.
pub const NONE_FOUND_HAS_GPTK: &str = "No CrossOver holds Cuvee's GPTK, so it was left as it was. \
     Install GPTK into a CrossOver first.";

/// The step that installs GPTK into the CrossOver named `crossover`.
pub fn installing_into(crossover: &str) -> String {
    format!("Installing GPTK into {crossover}")
}

/// The step that puts GPTK into the bottle named `bottle`.
pub fn putting_into(bottle: &str) -> String {
    format!("Putting GPTK into {}", jobs::the_bottle(bottle))
}

/// The step that puts CrossOver's own GPTK back into the CrossOver named
/// `crossover`.
pub fn putting_back_in(crossover: &str) -> String {
    format!("Putting back CrossOver's own GPTK in {crossover}")
}

/// The step that puts back what the bottle named `bottle` had before GPTK.
pub fn putting_back_into(bottle: &str) -> String {
    format!(
        "Putting back what {} had before GPTK",
        jobs::the_bottle(bottle)
    )
}

/// The log line when GPTK `version`'s image kept in Downloads is reused.
pub fn reusing_kept(version: &str) -> String {
    format!("Reusing GPTK {version} kept in Downloads")
}

/// The log line `line` about the CrossOver named `crossover`.
pub fn crossover_line(crossover: &str, line: &str) -> String {
    format!("{crossover}: {line}")
}

/// The log line `line` about the bottle named `bottle`.
pub fn bottle_line(bottle: &str, line: &str) -> String {
    format!("{}{line}", jobs::bottle_prefix(bottle))
}

/// The log line's words for a target left alone for `reason`.
pub fn left_alone(reason: &str) -> String {
    format!("left alone: {reason}")
}

/// The log line for `mount`, where an earlier run left an image attached
/// and this one detached it.
pub fn detached_left_over(mount: &str) -> String {
    format!("{mount}: detached, left by an earlier run")
}

/// The log line when GPTK `version`'s image could not be kept in Downloads
/// for reuse, for `error`.
pub fn not_kept(version: &str, error: &str) -> String {
    format!("GPTK {version} could not be kept for reuse: {error}")
}

/// The log line when GPTK `version`'s image kept in Downloads is not
/// reused, for `why`, and is downloaded again.
pub fn not_reused(version: &str, why: &str) -> String {
    format!(
        "GPTK {version} kept in Downloads was not reused: {}. It is downloaded again.",
        why.trim_end_matches('.')
    )
}

/// That the CrossOver named `crossover` holds GPTK `release`.
pub fn holds(crossover: &str, release: &str) -> String {
    format!("{crossover} holds GPTK {release}")
}

/// The note when bottles took GPTK `release` from the CrossOver named
/// `crossover` while `others`, each said by [`holds`], hold another.
pub fn took_from(release: &str, crossover: &str, others: &[String]) -> String {
    format!(
        "Took GPTK {release} from {crossover}; {}.",
        others.join("; ")
    )
}

/// The log line's words for a target the job left as it was for `reason`.
pub fn unchanged(reason: &str) -> String {
    format!("unchanged: {reason}")
}

/// The log line's words for a target the job failed on for `reason`.
pub fn failed(reason: &str) -> String {
    format!("failed: {reason}")
}

#[cfg(test)]
mod tests;

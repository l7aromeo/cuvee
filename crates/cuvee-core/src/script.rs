//! Edits to CrossOver's launcher, `bin/wine`: a Perl script, not signed,
//! that more than one of Cuvee's patches changes.
//!
//! Each patch is an [`Edit`]: lines it writes right before or after an
//! anchor line, found by its exact text exactly once. The file is read as
//! its original plus the edits found at their anchors; anything else of
//! theirs in it makes it a build the engine does not know. One original is
//! kept for every edit, and every write builds the file again from it with
//! each wanted edit at its own anchor, so turning one patch on or off never
//! touches another's lines.
//!
//! The rules, each tested in `script::tests`:
//!
//! 1. The file is UTF-8 with Unix line endings. An edit whose anchor is
//!    not in it exactly once cannot be placed: that edit is unsupported in
//!    this build, and the others are read and written as usual.
//! 2. An edit is there only as its exact lines on its side of its anchor.
//!    Any line of it found elsewhere, even within another line, makes the
//!    file unknown, and an unknown file is never written or kept.
//! 3. The original is the file without the edits found. It is kept only
//!    from a file holding none, and a kept original that differs from the
//!    installed file's original is never replaced: the change is refused.
//! 4. Turning an edit off needs the kept original of this file; without
//!    it, the change is refused.
//! 5. A changed copy is written beside the file, compiled by `perl -c`, and
//!    renamed over it only if it compiles.

use crate::fsx::fs;
use std::path::{Path, PathBuf};

use crate::fsx;
use crate::report::{FileReport, FileState, Outcome};

/// Which side of its anchor an edit's lines go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Before,
    After,
}

/// Lines one patch writes into the script. Each line must be one the
/// vendor's script never holds, even within a line of its own, or the
/// script reads as unknown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Edit {
    /// What the patch is called in reports.
    pub label: &'static str,
    /// The line the edit sits beside, as the vendor wrote it.
    pub anchor: &'static str,
    /// What that line does, in words, for the reason a script without it
    /// is not supported: the line itself is code, often indented.
    pub anchor_name: &'static str,
    pub side: Side,
    pub lines: &'static [&'static str],
}

/// Every edit the engine writes to `bin/wine`, so each is read apart from
/// the others. A new patch of the script adds its edit here.
pub(crate) const EDITS: &[&Edit] = &[
    &crate::wineloader::LAUNCHER_EDIT,
    &crate::launcher_env::LAUNCHER_EDIT,
];
/// Where [`crate::wineloader::LAUNCHER_EDIT`] is in [`EDITS`].
pub(crate) const LAUNCHER_EDIT_INDEX: usize = 0;
/// Where [`crate::launcher_env::LAUNCHER_EDIT`] is in [`EDITS`].
pub(crate) const LAUNCHER_ENV_EDIT_INDEX: usize = 1;

/// The script read: its original and which edits it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reading {
    /// The file without the edits found in it.
    pub original: Vec<u8>,
    /// For each edit, in the order given, whether the file holds it.
    pub present: Vec<bool>,
    /// For each edit, in the order given, why it cannot be placed in this
    /// build: its anchor is missing or found more than once.
    pub unplaced: Vec<Option<String>>,
}

/// Reads `data` against `edits`, or says why it is not a script the
/// engine knows.
pub(crate) fn read(data: &[u8], edits: &[&Edit]) -> Result<Reading, String> {
    let text = std::str::from_utf8(data).map_err(|_| "it is not UTF-8 text".to_owned())?;
    if text.contains('\r') {
        return Err("it has Windows line endings".into());
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let mut removed = vec![false; lines.len()];
    let mut present = Vec::with_capacity(edits.len());
    let mut unplaced = Vec::with_capacity(edits.len());
    for edit in edits {
        let anchor = match only_line(&lines, edit) {
            Ok(anchor) => anchor,
            Err(reason) => {
                present.push(false);
                unplaced.push(Some(reason));
                continue;
            }
        };
        unplaced.push(None);
        let block = block_at(anchor, edit);
        let held = block
            .clone()
            .is_some_and(|block| lines.get(block) == Some(edit.lines));
        if let (true, Some(block)) = (held, block) {
            removed[block].fill(true);
        }
        present.push(held);
    }
    let kept: Vec<&str> = lines
        .iter()
        .zip(&removed)
        .filter(|(_, removed)| !**removed)
        .map(|(line, _)| *line)
        .collect();
    for edit in edits {
        for line in edit.lines {
            if kept.iter().any(|kept| kept.contains(line.trim())) {
                return Err(format!(
                    "it holds `{}` away from where Cuvee writes it",
                    line.trim()
                ));
            }
        }
    }
    Ok(Reading {
        original: kept.join("\n").into_bytes(),
        present,
        unplaced,
    })
}

/// The index of the one line that is `anchor`.
fn only_line(lines: &[&str], edit: &Edit) -> Result<usize, String> {
    let mut found = lines.iter().enumerate().filter(|(_, l)| **l == edit.anchor);
    let name = edit.anchor_name;
    match (found.next(), found.next()) {
        (Some((at, _)), None) => Ok(at),
        (None, _) => Err(format!("{name} was not found")),
        (Some(_), Some(_)) => Err(format!(
            "{name} was found more than once, so where to write is unknown"
        )),
    }
}

/// Where `edit`'s lines sit around the anchor at `anchor`, when the file
/// has room for them there.
fn block_at(anchor: usize, edit: &Edit) -> Option<std::ops::Range<usize>> {
    let len = edit.lines.len();
    match edit.side {
        Side::Before => anchor.checked_sub(len).map(|start| start..anchor),
        Side::After => Some(anchor + 1..anchor + 1 + len),
    }
}

/// `original`, a script holding no edit, with each edit whose entry in
/// `wanted` is true written at its anchor.
pub(crate) fn render(original: &[u8], edits: &[&Edit], wanted: &[bool]) -> Result<Vec<u8>, String> {
    let reading = read(original, edits)?;
    if reading.present.iter().any(|&p| p) {
        return Err("the file to write from holds an edit already".into());
    }
    let text = String::from_utf8(original.to_vec()).map_err(|e| e.to_string())?;
    let mut lines: Vec<&str> = text.split('\n').collect();
    let mut inserts: Vec<(usize, &Edit)> = Vec::new();
    for (edit, _) in edits.iter().zip(wanted).filter(|(_, want)| **want) {
        let anchor = only_line(&lines, edit)?;
        let at = match edit.side {
            Side::Before => anchor,
            Side::After => anchor + 1,
        };
        inserts.push((at, edit));
    }
    // From the end, so each insert leaves the places of those before it.
    inserts.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    for (at, edit) in inserts {
        lines.splice(at..at, edit.lines.iter().copied());
    }
    Ok(lines.join("\n").into_bytes())
}

/// Compiles a script without running it.
pub(crate) trait Checker: Send + Sync {
    fn check(&self, path: &Path) -> Result<(), String>;
}

/// [`Checker`] backed by `perl -c`.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct PerlCheck;

impl Checker for PerlCheck {
    fn check(&self, path: &Path) -> Result<(), String> {
        let output = fsx::perl_check(path)
            .map_err(|e| e.to_string())?
            .output()
            .map_err(|e| format!("perl could not be started: {e}"))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
        }
    }
}

/// The script of one install and where its original is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Script {
    pub installed: PathBuf,
    pub keep: PathBuf,
}

/// What the installed script holds of `edits[index]`.
pub(crate) fn status(script: &Script, edits: &[&Edit], index: usize) -> FileReport {
    let state = state_now(script, edits, index);
    report(
        script,
        edits,
        index,
        state.clone(),
        state,
        Outcome::Unchanged,
    )
}

fn state_now(script: &Script, edits: &[&Edit], index: usize) -> FileState {
    match load(&script.installed, edits) {
        Ok(None) => FileState::Missing,
        Ok(Some((_, Ok(reading)))) => held(&reading, index),
        Ok(Some((_, Err(reason)))) | Err(reason) => FileState::Unrecognised { reason },
    }
}

fn held(reading: &Reading, index: usize) -> FileState {
    if let Some(Some(reason)) = reading.unplaced.get(index) {
        return FileState::Unrecognised {
            reason: reason.clone(),
        };
    }
    if reading.present.get(index).copied().unwrap_or(false) {
        FileState::Patched
    } else {
        FileState::Original
    }
}

/// The file at `path` and how it reads; `None` when it does not exist.
type Loaded = Option<(Vec<u8>, Result<Reading, String>)>;

fn load(path: &Path, edits: &[&Edit]) -> Result<Loaded, String> {
    if !path.exists() {
        return Ok(None);
    }
    let data = fs::read(path).map_err(|e| format!("{} could not be read: {e}", path.display()))?;
    let reading = read(&data, edits);
    Ok(Some((data, reading)))
}

fn report(
    script: &Script,
    edits: &[&Edit],
    index: usize,
    before: FileState,
    after: FileState,
    outcome: Outcome,
) -> FileReport {
    let label = edits.get(index).map_or("", |e| e.label);
    FileReport {
        label: format!("bin/wine ({label})"),
        path: script.installed.clone(),
        before,
        after,
        outcome,
        note: None,
    }
}

/// The kept original, judged against the installed one.
enum Kept {
    None,
    /// The original of this very build.
    Same(Vec<u8>),
    /// An original, but of another build.
    Other,
    /// A script the engine reads, holding an edit: no original.
    Edited,
    /// No script the engine reads, for the reason given: perhaps another
    /// build's original, whose anchors the edits do not fit.
    Unread(String),
}

fn kept(script: &Script, edits: &[&Edit], original: &[u8]) -> Result<Kept, String> {
    Ok(match load(&script.keep, edits)? {
        None => Kept::None,
        Some((data, Ok(reading))) if reading.present.iter().all(|&p| !p) => {
            if data == original {
                Kept::Same(data)
            } else {
                Kept::Other
            }
        }
        Some((_, Ok(_))) => Kept::Edited,
        Some((_, Err(reason))) => Kept::Unread(reason),
    })
}

/// Why a kept file stops Cuvee from keeping this build's original in its
/// place: no kept file is ever overwritten, since one Cuvee cannot read
/// may be another build's original. `None` when nothing or this build's
/// original is kept.
fn kept_refusal(script: &Script, kept: &Kept) -> Option<String> {
    let path = script.keep.display();
    let move_it = "Move it elsewhere, then try again.";
    match kept {
        Kept::None | Kept::Same(_) => None,
        Kept::Other => Some(format!(
            "{path} holds the original of another build, which must not be lost. {move_it}"
        )),
        Kept::Edited => Some(format!(
            "{path} holds a changed copy of the launcher, not its original, which must not be lost. {move_it}"
        )),
        Kept::Unread(reason) => Some(format!(
            "{path} is no launcher Cuvee can read ({reason}) and may be another build's original, which must not be lost. {move_it}"
        )),
    }
}

/// Why turning `edits[index]` on would be refused for the kept file, told
/// before anything is written; `None` when it would not, or when the
/// installed script is missing, unread or holds the edit already.
pub(crate) fn keep_refusal(script: &Script, edits: &[&Edit], index: usize) -> Option<String> {
    let Ok(Some((_, Ok(reading)))) = load(&script.installed, edits) else {
        return None;
    };
    // Held already, or unplaceable, which the file's state tells.
    if reading.present.get(index).copied() == Some(true)
        || reading.unplaced.get(index).is_some_and(Option::is_some)
    {
        return None;
    }
    match kept(script, edits, &reading.original) {
        Ok(kept) => kept_refusal(script, &kept),
        Err(reason) => Some(reason),
    }
}

/// Whether the kept original is this build's, so turning an edit off can
/// put it back.
pub(crate) fn restorable(script: &Script, edits: &[&Edit]) -> Result<(), String> {
    let installed = fs::read(&script.installed).map_err(|e| e.to_string())?;
    let reading = read(&installed, edits)?;
    match fs::read(&script.keep) {
        Ok(kept) if kept == reading.original => Ok(()),
        Ok(_) => Err(format!(
            "the kept file {} is not this build's original, so it can't be put back.",
            script.keep.display()
        )),
        Err(_) => Err("no original of it was kept, so it can't be put back. Reinstalling CrossOver brings it back.".into()),
    }
}

/// Turns `edits[index]` on or off in the installed script, leaving every
/// other edit as it is.
pub(crate) fn set(
    script: &Script,
    edits: &[&Edit],
    index: usize,
    on: bool,
    checker: &dyn Checker,
) -> FileReport {
    let before = state_now(script, edits, index);
    let outcome = match change(script, edits, index, on, checker) {
        Ok(outcome) | Err(outcome) => outcome,
    };
    report(
        script,
        edits,
        index,
        before,
        state_now(script, edits, index),
        outcome,
    )
}

fn change(
    script: &Script,
    edits: &[&Edit],
    index: usize,
    on: bool,
    checker: &dyn Checker,
) -> Result<Outcome, Outcome> {
    let failed = |reason: String| Outcome::Failed { reason };
    let (data, reading) = match load(&script.installed, edits).map_err(failed)? {
        None => return Ok(Outcome::Unchanged),
        Some((data, Ok(reading))) => (data, reading),
        Some((_, Err(reason))) => {
            return Err(Outcome::Refused {
                reason: format!("{reason}. This build is not supported, so it was left untouched."),
            });
        }
    };
    if reading.present.get(index).copied() == Some(on) {
        return Ok(Outcome::Unchanged);
    }
    if let Some(Some(reason)) = reading.unplaced.get(index) {
        return Err(Outcome::Refused {
            reason: format!("{reason}. This build is not supported, so it was left untouched."),
        });
    }
    let kept = kept(script, edits, &reading.original).map_err(failed)?;
    if on && let Some(reason) = kept_refusal(script, &kept) {
        return Err(Outcome::Refused { reason });
    }
    let from = match (on, kept) {
        (_, Kept::Same(original)) => original,
        (true, _) => {
            // Only a file holding no edit is an original worth keeping.
            if data == reading.original {
                keep(script, &data).map_err(failed)?;
            }
            reading.original.clone()
        }
        (false, Kept::None) => {
            return Err(Outcome::Refused {
                reason: "no original of it was kept, so it can't be put back. Reinstalling CrossOver brings it back.".into(),
            });
        }
        (false, Kept::Other | Kept::Edited | Kept::Unread(_)) => {
            return Err(Outcome::Refused {
                reason: format!(
                    "the kept file {} is not this build's original, so it can't be put back. The installed file was left untouched.",
                    script.keep.display()
                ),
            });
        }
    };
    let mut wanted = reading.present.clone();
    if let Some(want) = wanted.get_mut(index) {
        *want = on;
    }
    let bytes = render(&from, edits, &wanted).map_err(failed)?;
    if bytes == data {
        return Ok(Outcome::Unchanged);
    }
    write_checked(&script.installed, &bytes, checker).map_err(|why| {
        failed(format!(
            "the changed script was not written ({why}), so it was left as it was"
        ))
    })?;
    Ok(if on {
        Outcome::Patched
    } else {
        Outcome::Removed
    })
}

fn keep(script: &Script, data: &[u8]) -> Result<(), String> {
    let permissions = fs::metadata(&script.installed)
        .map_err(|e| e.to_string())?
        .permissions();
    if let Some(dir) = script.keep.parent() {
        fs::create_dir_all(dir)
            .map_err(|e| format!("{} could not be created: {e}", dir.display()))?;
    }
    fsx::write_atomically(&script.keep, data, Some(permissions)).map_err(|e| e.to_string())
}

/// Writes `bytes` as a copy beside `path` with its permissions, checks the
/// copy, and renames it over `path`.
fn write_checked(path: &Path, bytes: &[u8], checker: &dyn Checker) -> Result<(), String> {
    let copy = fsx::temp_path(path);
    let written = (|| -> Result<(), String> {
        let permissions = fs::metadata(path).map_err(|e| e.to_string())?.permissions();
        fsx::write_new(&copy, bytes, Some(permissions)).map_err(|e| e.to_string())?;
        checker
            .check(&copy)
            .map_err(|why| format!("perl -c refused it: {why}"))?;
        fsx::rename(&copy, path).map_err(|e| e.to_string())
    })();
    if written.is_err() {
        let _ = fs::remove_file(&copy);
    }
    written
}

#[cfg(test)]
mod tests;

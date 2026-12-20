//! Edits to CrossOver's launcher, `bin/wine`: a Perl script, not signed,
//! that more than one of Cuvee's patches changes.
//!
//! Each patch is an [`Edit`]: lines it writes right before or after an
//! anchor line, found by its exact text exactly once, and the lines earlier
//! versions of Cuvee wrote there instead. The file is read as its original
//! plus the edits found at their anchors, each in its current or an earlier
//! form; anything else of theirs in it makes it a build the engine does not
//! know. One original is
//! kept for every edit, and every write builds the file again from it with
//! each wanted edit at its own anchor, so turning one patch on or off never
//! touches another's lines.
//!
//! The rules, each tested in `script::tests`:
//!
//! 1. The file is UTF-8 with Unix line endings. An edit whose anchor is
//!    not in it exactly once cannot be placed: that edit is unsupported in
//!    this build, and the others are read and written as usual.
//! 2. An edit is there only as the exact lines of one of its forms on its
//!    side of its anchor. Any line of any form found elsewhere, even within
//!    another line, makes the file unknown, and an unknown file is never
//!    written or kept. Where the line next to an edit's anchor is one of
//!    its own but no form of it fits, the edit is another version's: the
//!    file is not read all the same, and its state says whose lines it
//!    holds.
//! 3. An edit in an earlier form reads as patched by an earlier version.
//!    Turning it on writes the current form; turning it off puts the
//!    original back.
//! 4. The original is the file without the edits found, in whatever form.
//!    It is kept only from a file holding none, and a kept original that
//!    differs from the installed file's original is never replaced: the
//!    change is refused.
//! 5. Turning an edit off needs the kept original of this file; without
//!    it, the change is refused.
//! 6. A changed copy is written beside the file, compiled by `perl -c`, and
//!    renamed over it only if it compiles. Every edit not turned keeps the
//!    form it was found in.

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
    /// The lines earlier versions of Cuvee wrote at the same anchor and
    /// side in place of [`Edit::lines`], so a file holding one reads as
    /// patched by an earlier version rather than as unknown.
    pub earlier: &'static [&'static [&'static str]],
}

impl Edit {
    /// The lines of `form`; none for an earlier form the edit lacks.
    fn lines_of(&self, form: Form) -> Option<&'static [&'static str]> {
        match form {
            Form::Current => Some(self.lines),
            Form::Earlier(at) => self.earlier.get(at).copied(),
        }
    }

    /// Every form's lines, the current first.
    fn forms(&self) -> impl Iterator<Item = (Form, &'static [&'static str])> {
        std::iter::once((Form::Current, self.lines)).chain(
            self.earlier
                .iter()
                .enumerate()
                .map(|(at, lines)| (Form::Earlier(at), *lines)),
        )
    }
}

/// Which of an edit's forms a script holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Form {
    /// [`Edit::lines`], as this version writes it.
    Current,
    /// The entry of [`Edit::earlier`] at this index.
    Earlier(usize),
}

/// Every edit the engine writes to `bin/wine`, so each is read apart from
/// the others. A new patch of the script adds its edit here.
pub(crate) const EDITS: &[&Edit] = &[
    &crate::wineloader::LAUNCHER_EDIT,
    &crate::launcher_env::LAUNCHER_EDIT,
    &crate::gst_plugin::LAUNCHER_EDIT,
    &crate::frame_generation::LAUNCHER_EDIT,
    &crate::frame_generation::PACING_EDIT,
];
/// Where [`crate::wineloader::LAUNCHER_EDIT`] is in [`EDITS`].
pub(crate) const LAUNCHER_EDIT_INDEX: usize = 0;
/// Where [`crate::launcher_env::LAUNCHER_EDIT`] is in [`EDITS`].
pub(crate) const LAUNCHER_ENV_EDIT_INDEX: usize = 1;
/// Where [`crate::gst_plugin::LAUNCHER_EDIT`] is in [`EDITS`].
pub(crate) const GST_PLUGIN_EDIT_INDEX: usize = 2;
/// Where [`crate::frame_generation::LAUNCHER_EDIT`] is in [`EDITS`].
pub(crate) const FRAME_GENERATION_EDIT_INDEX: usize = 3;
/// Where [`crate::frame_generation::PACING_EDIT`] is in [`EDITS`].
pub(crate) const FRAME_PACING_EDIT_INDEX: usize = 4;

/// The script read: its original and which edits it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reading {
    /// The file without the edits found in it.
    pub original: Vec<u8>,
    /// For each edit, in the order given, the form the file holds it in;
    /// `None` when it holds none.
    pub held: Vec<Option<Form>>,
    /// For each edit, in the order given, why it cannot be placed in this
    /// build: its anchor is missing or found more than once.
    pub unplaced: Vec<Option<String>>,
}

/// Why a script is not one the engine reads, in words for a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unread {
    /// Not a build the engine knows.
    Unknown(String),
    /// It holds one of Cuvee's edits at its anchor in a form this version
    /// doesn't know, as another version of Cuvee wrote it.
    AnotherVersion(String),
}

impl Unread {
    fn reason(&self) -> &str {
        match self {
            Unread::Unknown(reason) | Unread::AnotherVersion(reason) => reason,
        }
    }

    /// Why a change to such a script is refused: another version's edit is
    /// no fault of the build.
    fn refusal(&self) -> String {
        match self {
            Unread::Unknown(reason) => {
                format!("{reason}. This build is not supported, so nothing was changed.")
            }
            Unread::AnotherVersion(reason) => format!("{reason}. Nothing was changed."),
        }
    }
}

impl std::fmt::Display for Unread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.reason())
    }
}

impl From<Unread> for FileState {
    fn from(unread: Unread) -> FileState {
        match unread {
            Unread::Unknown(reason) => FileState::unrecognised(reason),
            Unread::AnotherVersion(reason) => FileState::AnotherVersion { reason },
        }
    }
}

/// Why a change is refused for a file in `state` the engine does not read;
/// `None` for one it reads.
pub(crate) fn unread_refusal(state: &FileState) -> Option<String> {
    match state {
        FileState::Unrecognised { reason, .. } => Some(Unread::Unknown(reason.clone()).refusal()),
        FileState::AnotherVersion { reason } => {
            Some(Unread::AnotherVersion(reason.clone()).refusal())
        }
        _ => None,
    }
}

/// Reads `data` against `edits`, or says why it is not a script the
/// engine knows.
pub(crate) fn read(data: &[u8], edits: &[&Edit]) -> Result<Reading, Unread> {
    let unknown = |reason: &str| Unread::Unknown(reason.to_owned());
    let text = std::str::from_utf8(data).map_err(|_| unknown("it is not UTF-8 text"))?;
    if text.contains('\r') {
        return Err(unknown("it has Windows line endings"));
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let mut removed = vec![false; lines.len()];
    let mut held = Vec::with_capacity(edits.len());
    let mut unplaced = Vec::with_capacity(edits.len());
    // Each edit held in none of its forms, with the line next to its
    // anchor, where its first line would be.
    let mut beside = Vec::new();
    let mut stacked = Stacked::default();
    for edit in edits {
        let anchor = match only_line(&lines, edit) {
            Ok(anchor) => anchor,
            Err(reason) => {
                held.push(None);
                unplaced.push(Some(reason));
                continue;
            }
        };
        unplaced.push(None);
        let past = stacked.past(edit);
        let found = edit.forms().find_map(|(form, form_lines)| {
            let block = block_at(anchor, edit.side, past, form_lines.len())?;
            (lines.get(block.clone()) == Some(form_lines)).then_some((form, block))
        });
        match &found {
            Some((_, block)) => {
                removed[block.clone()].fill(true);
                stacked.add(edit, block.len());
            }
            None => {
                beside.extend(block_at(anchor, edit.side, past, 1).map(|next| (*edit, next.start)))
            }
        }
        held.push(found.map(|(form, _)| form));
    }
    let kept: Vec<&str> = lines
        .iter()
        .zip(&removed)
        .filter(|(_, removed)| !**removed)
        .map(|(line, _)| *line)
        .collect();
    for edit in edits {
        for line in edit.forms().flat_map(|(_, lines)| lines) {
            if kept.iter().any(|kept| kept.contains(line.trim())) {
                return Err(
                    match beside.iter().find(|(edit, at)| {
                        !removed.get(*at).copied().unwrap_or(true)
                            && holds_a_line_of(edit, lines.get(*at))
                    }) {
                        Some((edit, _)) => Unread::AnotherVersion(another_version(edit)),
                        None => Unread::Unknown(format!(
                            "it holds `{}` away from where Cuvee writes it",
                            line.trim()
                        )),
                    },
                );
            }
        }
    }
    Ok(Reading {
        original: kept.join("\n").into_bytes(),
        held,
        unplaced,
    })
}

/// Whether `line` holds a line of one of `edit`'s forms.
fn holds_a_line_of(edit: &Edit, line: Option<&&str>) -> bool {
    line.is_some_and(|line| {
        edit.forms()
            .flat_map(|(_, lines)| lines)
            .any(|own| line.contains(own.trim()))
    })
}

/// Why a script holding `edit` at its anchor in a form this version
/// doesn't know is refused: the form is another version's, which this one
/// can't take out, and the way back is either of two that can.
fn another_version(edit: &Edit) -> String {
    format!(
        "it holds lines another version of Cuvee wrote for the {}, which this version can't change. To take them out, turn that switch off in the version of Cuvee that wrote them, or reinstall CrossOver",
        edit.label
    )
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

/// Where `len` lines on `side` of the anchor at `anchor` sit, past `past`
/// lines of edits earlier in [`EDITS`] at the same anchor and side, when
/// the file has room for them there.
fn block_at(anchor: usize, side: Side, past: usize, len: usize) -> Option<std::ops::Range<usize>> {
    match side {
        Side::Before => {
            let end = anchor.checked_sub(past)?;
            end.checked_sub(len).map(|start| start..end)
        }
        Side::After => Some(anchor + 1 + past..anchor + 1 + past + len),
    }
}

/// Lines of edits already placed on each side of each anchor: edits that
/// share an anchor and side stack outward from it in [`EDITS`] order, the
/// first next to the anchor, so each is read and written in one place.
#[derive(Default)]
struct Stacked(Vec<(&'static str, Side, usize)>);

impl Stacked {
    /// The lines placed so far on `edit`'s side of its anchor.
    fn past(&self, edit: &Edit) -> usize {
        self.0
            .iter()
            .filter(|(anchor, side, _)| *anchor == edit.anchor && *side == edit.side)
            .map(|(_, _, len)| len)
            .sum()
    }

    /// `len` lines of `edit` placed beside its anchor.
    fn add(&mut self, edit: &Edit, len: usize) {
        self.0.push((edit.anchor, edit.side, len));
    }
}

/// `original`, a script holding no edit, with each edit written at its
/// anchor in the form its entry in `wanted` names, and left out where that
/// is `None`.
pub(crate) fn render(
    original: &[u8],
    edits: &[&Edit],
    wanted: &[Option<Form>],
) -> Result<Vec<u8>, String> {
    let reading = read(original, edits).map_err(|unread| unread.to_string())?;
    if reading.held.iter().any(Option::is_some) {
        return Err("the file to write from holds an edit already".into());
    }
    let text = String::from_utf8(original.to_vec()).map_err(|e| e.to_string())?;
    let mut lines: Vec<&str> = text.split('\n').collect();
    // In order, each next to the anchor's line as the lines stand, past
    // those of earlier edits at the same anchor and side, as read finds
    // them. An anchor is a line of the vendor's that no edit holds, so it
    // is found again after each insert.
    let mut stacked = Stacked::default();
    for (edit, form) in edits.iter().zip(wanted) {
        let Some(form) = *form else { continue };
        let form_lines = edit
            .lines_of(form)
            .ok_or_else(|| format!("{} has no form {form:?}", edit.label))?;
        let anchor = only_line(&lines, edit)?;
        let past = stacked.past(edit);
        let at = match edit.side {
            Side::Before => anchor - past,
            Side::After => anchor + 1 + past,
        };
        lines.splice(at..at, form_lines.iter().copied());
        stacked.add(edit, form_lines.len());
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
        Ok(Some((_, Err(unread)))) => unread.into(),
        Err(reason) => FileState::unrecognised(reason),
    }
}

fn held(reading: &Reading, index: usize) -> FileState {
    if let Some(Some(reason)) = reading.unplaced.get(index) {
        return FileState::unrecognised(reason.clone());
    }
    match reading.held.get(index).copied().flatten() {
        Some(Form::Current) => FileState::Patched,
        Some(Form::Earlier(_)) => FileState::PatchedEarlierIdentity,
        None => FileState::Original,
    }
}

/// The file at `path` and how it reads; `None` when it does not exist.
type Loaded = Option<(Vec<u8>, Result<Reading, Unread>)>;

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
    /// A script the engine reads, holding an edit in any form: no original.
    Edited,
    /// No script the engine reads, for the reason given: perhaps another
    /// build's original, whose anchors the edits do not fit.
    Unread(String),
}

fn kept(script: &Script, edits: &[&Edit], original: &[u8]) -> Result<Kept, String> {
    Ok(match load(&script.keep, edits)? {
        None => Kept::None,
        Some((data, Ok(reading))) if reading.held.iter().all(Option::is_none) => {
            if data == original {
                Kept::Same(data)
            } else {
                Kept::Other
            }
        }
        Some((_, Ok(_))) => Kept::Edited,
        Some((_, Err(unread))) => Kept::Unread(unread.to_string()),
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
/// installed script is missing, unread or holds the edit already in its
/// current form. An earlier form is written over, so the kept file is
/// judged as for a script without the edit.
pub(crate) fn keep_refusal(script: &Script, edits: &[&Edit], index: usize) -> Option<String> {
    let Ok(Some((_, Ok(reading)))) = load(&script.installed, edits) else {
        return None;
    };
    // Held already, or unplaceable, which the file's state tells.
    if reading.held.get(index).copied().flatten() == Some(Form::Current)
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
    let reading = read(&installed, edits).map_err(|unread| unread.to_string())?;
    match fs::read(&script.keep) {
        Ok(kept) if kept == reading.original => Ok(()),
        Ok(_) => Err(format!(
            "the kept file {} is not this build's original, so it can't be put back.",
            script.keep.display()
        )),
        Err(_) => Err("no original of it was kept, so it can't be put back. Reinstalling CrossOver brings it back.".into()),
    }
}

/// Turns [`EDITS`]`[index]` on or off, as a switch of its own: nothing is
/// written when the script is no build the engine knows or is missing,
/// when turning on would lose the kept original, or when turning off has
/// no original to write from. Every other edit keeps the form it is in.
pub(crate) fn turn(script: &Script, index: usize, on: bool, checker: &dyn Checker) -> FileReport {
    let now = status(script, EDITS, index);
    let refusal = match (&now.before, on) {
        (state @ (FileState::Unrecognised { .. } | FileState::AnotherVersion { .. }), _) => {
            unread_refusal(state)
        }
        (FileState::Missing, _) => Some(format!(
            "it was not found at {}, so nothing was changed.",
            now.path.display()
        )),
        (_, true) => keep_refusal(script, EDITS, index)
            .map(|reason| format!("{reason} Nothing was changed.")),
        (FileState::Patched | FileState::PatchedEarlierIdentity, false) => {
            restorable(script, EDITS)
                .err()
                .map(|reason| format!("{reason} Nothing was changed."))
        }
        (_, false) => None,
    };
    match refusal {
        Some(reason) => FileReport {
            outcome: Outcome::Refused { reason },
            ..now
        },
        None => set(script, EDITS, index, on, checker),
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
        Some((_, Err(unread))) => {
            return Err(Outcome::Refused {
                reason: unread.refusal(),
            });
        }
    };
    // Only the current form is as wanted when turning on; any form is
    // taken out when turning off.
    let held = reading.held.get(index).copied().flatten();
    if held == on.then_some(Form::Current) {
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
    let mut wanted = reading.held.clone();
    if let Some(want) = wanted.get_mut(index) {
        *want = on.then_some(Form::Current);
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

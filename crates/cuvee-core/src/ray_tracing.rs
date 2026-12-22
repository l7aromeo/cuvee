//! Keeping games with ray tracing running that Apple's D3DMetal stops, for a
//! CrossOver runner's bottles.
//!
//! D3DMetal ends a game that describes its geometry with NVIDIA's opacity
//! micromaps. Cuvee has D3DMetal opened through a library of its own, which
//! leaves them out. Apple's `libd3dshared.dylib` opens the file a variable
//! names, which Cuvee's library in Wine (see `library`) answers in the game
//! alone. Intel and Arm bottles share one D3DMetal, but each run a Wine of
//! their own, so each gets the files beside its own `ntdll.so`.
//!
//! The rules, each tested in `ray_tracing::tests`:
//!
//! 1. A kind of bottle is covered when its `ntdll.so` can load the library
//!    and its part of this CrossOver's D3DMetal can be opened through
//!    Cuvee's file, as read from Apple's files (see [`d3dmetal`]). One that
//!    is not is left out, with why, and the other is still changed.
//! 2. What is on disk decides the state: where Cuvee's files are, they can
//!    be changed and taken out, though D3DMetal no longer allows them.
//! 3. The settings name the file D3DMetal is opened through by the SHA-256
//!    it has once signed and in place. The library does nothing with any
//!    other file, so one that does not match reads as partly on, and turning
//!    the switch on again puts it right.
//! 4. The switch reads only its own share, as the others do: its line, that
//!    file, and the library while either of those is there.

pub(crate) mod d3dmetal;

use std::path::PathBuf;

use crate::digest;
use crate::library::settings::{Settings, Written};
use crate::library::{
    self, Done, Folder, Listed, NOT_BUNDLED, NOT_IN_APP, Refusal, Seen, Unfit, put_back, stopped,
};
use crate::ntdll::{Change, NO_ROOM, Part};
use crate::patch::Signer;
use crate::reach::{GraphicsLayer, Reach};
use crate::report::{FileReport, FileState, Outcome, Report};
use crate::runner::Arch;
use d3dmetal::D3dMetal;

/// What a refusal for want of a D3DMetal that takes the fix says to do.
/// The switch can wait on a GPTK install queued in the same run, so the
/// D3DMetal judged here may be one just installed.
pub(crate) const INSTALL_GPTK: &str = "Install the newest Game Porting Toolkit 4 to use this fix.";

/// Why one kind of bottle cannot get the fix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeftOut {
    /// Its `ntdll.so` has no room to load the library.
    NoRoom,
    /// A file the switch would write is not one Cuvee knows; the reason is
    /// a clause.
    UnknownFile { file: String, reason: String },
    /// This CrossOver has no D3DMetal.
    NoD3dMetal,
    /// Its D3DMetal is too old for the fix, as those before GPTK 4.0 beta 4
    /// are.
    TooOld,
    /// `file` of its D3DMetal is not built as Cuvee knows it; the reason is
    /// a clause.
    UnknownD3dMetal { file: String, reason: String },
}

impl LeftOut {
    /// Why, as a clause.
    pub(crate) fn reason(&self) -> String {
        match self {
            LeftOut::NoRoom => NO_ROOM.into(),
            LeftOut::UnknownFile { file, reason } | LeftOut::UnknownD3dMetal { file, reason } => {
                format!("{file}: {reason}")
            }
            LeftOut::NoD3dMetal => "this CrossOver has no D3DMetal".into(),
            LeftOut::TooOld => "this CrossOver's D3DMetal is too old for this fix".into(),
        }
    }
}

impl From<Unfit> for LeftOut {
    fn from(why: Unfit) -> LeftOut {
        match why {
            Unfit::NoRoom => LeftOut::NoRoom,
            Unfit::File { file, reason } => LeftOut::UnknownFile { file, reason },
        }
    }
}

/// Whether one kind of bottle can get the fix, on or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cover {
    Covered,
    /// The runner has no Wine for such bottles, or one that loads no
    /// D3DMetal.
    Absent,
    LeftOut(LeftOut),
}

/// The switch as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RayTracingView {
    /// `ntdll.so`, the library, the file D3DMetal is opened through and the
    /// settings for Intel bottles, then for Arm ones where the runner has
    /// any that load D3DMetal. A kind left out reads as unrecognised, with
    /// why, and the summary leaves it out unless no kind is covered.
    pub report: Report,
    pub intel: Cover,
    pub arm: Cover,
    /// Every file of the switch for Intel bottles is there, written by this
    /// Cuvee or an earlier one, so their games open D3DMetal through
    /// Cuvee's file.
    pub intel_on: bool,
    /// The same for Arm bottles.
    pub arm_on: bool,
    /// The files covered bottles open D3DMetal through that an earlier
    /// Cuvee wrote. Turning multi frame generation on replaces them.
    pub earlier: Vec<FileReport>,
}

impl RayTracingView {
    /// Whether `arch`'s bottles are covered and their games open D3DMetal
    /// through Cuvee's file, which the frame generator lives in.
    pub(crate) fn loads_d3dmetal_library(&self, arch: Arch) -> bool {
        match arch {
            Arch::Intel => self.intel == Cover::Covered && self.intel_on,
            Arch::Arm => self.arm == Cover::Covered && self.arm_on,
        }
    }

    pub(crate) fn cover(&self, arch: Arch) -> &Cover {
        match arch {
            Arch::Intel => &self.intel,
            Arch::Arm => &self.arm,
        }
    }
}

/// What of one CrossOver install the switch reads and writes.
#[derive(Debug, Clone)]
pub(crate) struct Files {
    pub wine: library::Files,
    /// The GPTK folder games get D3DMetal from, whether or not it exists;
    /// `None` where there is no place for one.
    pub gptk: Option<PathBuf>,
    /// Whether its Wine loads D3DMetal in Arm bottles.
    pub d3dmetal_in_arm: bool,
}

/// How many files of a folder the switch writes.
const FILES: usize = 4;
/// Where the file D3DMetal is opened through is among them.
const D3DMETAL: usize = 2;

/// One folder, judged.
struct Judged {
    seen: Seen,
    cover: Cover,
    /// Cuvee's files for this switch are there.
    on: bool,
    /// Those of `ntdll.so`, the library, the file D3DMetal is opened
    /// through, then the settings.
    states: [FileState; FILES],
}

impl Judged {
    fn of(files: &Files, folder: &Folder, signer: &dyn Signer) -> Judged {
        let seen = folder.seen(Part::Library, signer);
        let on = seen.wine && seen.ray_tracing_claims();
        let cover = cover(files, folder, &seen);
        let states = match &cover {
            _ if on => states_on(folder, &seen, signer),
            Cover::Absent => [const { FileState::Missing }; FILES],
            Cover::Covered => [const { FileState::Original }; FILES],
            Cover::LeftOut(why) => {
                let reason = match why {
                    LeftOut::UnknownFile { reason, .. } => reason.clone(),
                    why => why.reason(),
                };
                std::array::from_fn(|_| FileState::unrecognised(reason.clone()))
            }
        };
        Judged {
            seen,
            cover,
            on,
            states,
        }
    }

    /// Whether games open D3DMetal through Cuvee's file: every file of the
    /// switch is there, whichever Cuvee wrote it.
    fn opens_ours(&self) -> bool {
        self.on
            && self
                .states
                .iter()
                .all(|s| matches!(s, FileState::Patched | FileState::PatchedEarlierIdentity))
    }

    /// Whether the file covered bottles open D3DMetal through is one an
    /// earlier Cuvee wrote.
    fn opens_earlier(&self) -> bool {
        self.cover == Cover::Covered
            && self.opens_ours()
            && self.states[D3DMETAL] == FileState::PatchedEarlierIdentity
    }

    /// Whether the folder counts in the summary and takes a change.
    fn counts(&self) -> bool {
        self.on || self.cover == Cover::Covered
    }
}

/// Whether `folder`'s bottles can get the fix.
fn cover(files: &Files, folder: &Folder, seen: &Seen) -> Cover {
    if !seen.wine || (folder.arch() == Arch::Arm && !files.d3dmetal_in_arm) {
        return Cover::Absent;
    }
    if let Some(why) = folder.unfit(seen).or_else(|| folder.d3dmetal_unfit(seen)) {
        return Cover::LeftOut(why.into());
    }
    let d3dmetal = files
        .gptk
        .as_deref()
        .map_or(D3dMetal::Missing, |dir| d3dmetal::look(dir, folder.arch()));
    Cover::LeftOut(match d3dmetal {
        D3dMetal::Opens => return Cover::Covered,
        D3dMetal::Missing => LeftOut::NoD3dMetal,
        D3dMetal::TooOld => LeftOut::TooOld,
        D3dMetal::Unknown { file, reason } => LeftOut::UnknownD3dMetal { file, reason },
    })
}

/// What each file of a folder the switch is on in holds of it.
fn states_on(folder: &Folder, seen: &Seen, signer: &dyn Signer) -> [FileState; FILES] {
    let settings = match &seen.settings {
        Written::AsCuvee(Settings {
            ray_tracing: Some(sha256),
            ..
        }) if digest::sha256_file_hex(&folder.d3dmetal).is_ok_and(|now| now == *sha256) => {
            FileState::Patched
        }
        Written::Absent => FileState::Original,
        Written::Unreadable(reason) => FileState::unrecognised(reason.clone()),
        Written::AsCuvee(_) | Written::Otherwise(_) => FileState::PartlyPatched,
    };
    [
        folder.loading_state(seen, signer),
        seen.library.clone(),
        seen.d3dmetal.clone(),
        settings,
    ]
}

fn judge(files: &Files, signer: &dyn Signer) -> [Judged; 2] {
    files.wine.each().map(|f| Judged::of(files, f, signer))
}

/// What a change did to a folder's files.
struct Did {
    shared: Done,
    /// The file D3DMetal is opened through.
    d3dmetal: Outcome,
}

impl Did {
    const NOTHING: Did = Did {
        shared: Done::NOTHING,
        d3dmetal: Outcome::Unchanged,
    };

    fn refused(why: Refusal) -> Did {
        Did {
            shared: why.done(),
            ..Did::NOTHING
        }
    }
}

/// What the switch holds and whom it covers.
pub(crate) fn view(files: &Files, signer: &dyn Signer) -> RayTracingView {
    let now = judge(files, signer);
    let before = now.each_ref().map(|j| j.states.clone());
    let report = report(files, &now, before, [Did::NOTHING, Did::NOTHING]);
    let [intel_on, arm_on] = now.each_ref().map(Judged::opens_ours);
    let earlier = files
        .wine
        .each()
        .into_iter()
        .zip(&now)
        .filter(|(_, judged)| judged.opens_earlier())
        .map(|(folder, judged)| {
            let state = judged.states[D3DMETAL].clone();
            d3dmetal_report(folder, state.clone(), state, Outcome::Unchanged)
        })
        .collect();
    let [intel, arm] = now.map(|j| j.cover);
    RayTracingView {
        report,
        intel,
        arm,
        intel_on,
        arm_on,
        earlier,
    }
}

/// The report of both folders as `now` judges them, `before` each held
/// and `did` to each.
fn report(
    files: &Files,
    now: &[Judged; 2],
    before: [[FileState; FILES]; 2],
    did: [Did; 2],
) -> Report {
    let kinds = files
        .wine
        .each()
        .into_iter()
        .zip(now)
        .zip(before)
        .zip(did)
        // Arm bottles that load no D3DMetal have no files to list, unless
        // Cuvee's are there to take out.
        .filter(|(((folder, judged), _), _)| {
            folder.arch() == Arch::Intel || judged.on || judged.cover != Cover::Absent
        })
        .map(|(((folder, judged), before), did)| Listed {
            files: reports(folder, judged, before, did),
            counts: judged.counts() || judged.cover == Cover::Absent,
        })
        .collect();
    let left_out = now.iter().find_map(|j| match &j.cover {
        Cover::LeftOut(why) => Some(why.reason()),
        _ => None,
    });
    library::report(kinds, left_out)
}

/// The reports of one folder's files, in the order of [`Judged::states`].
fn reports(folder: &Folder, now: &Judged, before: [FileState; FILES], did: Did) -> Vec<FileReport> {
    let [ntdll, library, d3dmetal, settings] = before;
    let [ntdll_now, library_now, d3dmetal_now, settings_now] = now.states.clone();
    let mut reports = folder.reports(
        now.seen.ntdll.note.clone(),
        [ntdll, library, settings],
        [ntdll_now, library_now, settings_now],
        did.shared,
    );
    let before_the_settings = reports.len() - 1;
    reports.insert(
        before_the_settings,
        d3dmetal_report(folder, d3dmetal, d3dmetal_now, did.d3dmetal),
    );
    reports
}

/// The report of the file D3DMetal is opened through in `folder`.
fn d3dmetal_report(
    folder: &Folder,
    before: FileState,
    after: FileState,
    outcome: Outcome,
) -> FileReport {
    FileReport {
        label: folder.d3dmetal_label(),
        path: folder.d3dmetal.clone(),
        before,
        after,
        outcome,
        note: None,
    }
}

/// What the switch reaches: each kind of bottle it covers, for games on
/// D3DMetal alone, the only layer whose library it is opened in place of.
pub(crate) fn reach(view: &RayTracingView) -> Reach {
    let covered = [(Arch::Intel, &view.intel), (Arch::Arm, &view.arm)]
        .into_iter()
        .filter(|(_, cover)| **cover == Cover::Covered)
        .map(|(kind, _)| kind);
    Reach::of(&view.report.summary, covered, Some(GraphicsLayer::D3dMetal))
}

/// Turns the switch on for each kind of bottle it covers, or off for both.
pub(crate) fn set(files: &Files, on: bool, signer: &dyn Signer) -> Report {
    let judged = judge(files, signer);
    let taken = judged.iter().any(Judged::counts);
    let mut did = [Did::NOTHING, Did::NOTHING];
    for ((folder, judged), did) in files.wine.each().into_iter().zip(&judged).zip(&mut did) {
        *did = match on {
            true if judged.counts() => turn_on(folder, &judged.seen, signer),
            true if !taken && folder.arch() == Arch::Intel => {
                Did::refused(refusal(folder, &judged.cover))
            }
            false if judged.on => turn_off(folder, &judged.seen, signer),
            _ => Did::NOTHING,
        };
    }
    let before = judged.map(|j| j.states);
    report(files, &judge(files, signer), before, did)
}

/// Puts this Cuvee's files in place of an earlier one's for each kind of
/// bottle that opens D3DMetal through an earlier file, and leaves the other
/// kind as it is, on or off.
pub(crate) fn update(files: &Files, signer: &dyn Signer) -> Report {
    let judged = judge(files, signer);
    let mut did = [Did::NOTHING, Did::NOTHING];
    for ((folder, judged), did) in files.wine.each().into_iter().zip(&judged).zip(&mut did) {
        if judged.opens_earlier() {
            *did = turn_on(folder, &judged.seen, signer);
        }
    }
    let before = judged.map(|j| j.states);
    report(files, &judge(files, signer), before, did)
}

/// The refusal to turn on where no kind of bottle is covered, on
/// `folder`, the Intel one.
fn refusal(folder: &Folder, cover: &Cover) -> Refusal {
    match cover {
        Cover::LeftOut(LeftOut::UnknownFile { reason, .. }) if reason == NOT_BUNDLED => {
            Refusal::Library(NOT_IN_APP.into())
        }
        Cover::LeftOut(why @ (LeftOut::NoD3dMetal | LeftOut::TooOld)) => Refusal::Ntdll(format!(
            "{}, so nothing was changed. {INSTALL_GPTK}",
            why.reason()
        )),
        Cover::LeftOut(why) => Refusal::Ntdll(format!("{}, so nothing was changed.", why.reason())),
        Cover::Absent | Cover::Covered => folder.without_wine(),
    }
}

/// Why the file D3DMetal is opened through stays as it is, when what is in
/// its place is not Cuvee's.
fn foreign(seen: &Seen) -> Option<Did> {
    let FileState::Unrecognised { reason, .. } = &seen.d3dmetal else {
        return None;
    };
    Some(Did {
        d3dmetal: Outcome::Refused {
            reason: format!("{reason}, so nothing was changed."),
        },
        ..Did::NOTHING
    })
}

/// The file D3DMetal is opened through goes in first, as the settings name
/// it by what it holds once signed, and until they do nothing uses it. A
/// step that fails puts the ones before it back.
fn turn_on(folder: &Folder, seen: &Seen, signer: &dyn Signer) -> Did {
    const CHANGES: &[Change] = &[(Part::Library, true)];
    if let Some(refusal) = folder.refusal(CHANGES, true, signer) {
        return Did::refused(refusal);
    }
    if let Some(refused) = foreign(seen) {
        return refused;
    }
    let before = [(
        &folder.d3dmetal,
        crate::fsx::fs::read(&folder.d3dmetal).ok(),
    )];
    let d3dmetal = folder.install_d3dmetal(signer);
    if stopped(&d3dmetal) {
        return Did {
            d3dmetal,
            ..Did::NOTHING
        };
    }
    let sha256 = match digest::sha256_file_hex(&folder.d3dmetal) {
        Ok(sha256) => sha256,
        Err(e) => {
            put_back(&before);
            return Did {
                d3dmetal: Outcome::Failed {
                    reason: format!("it could not be read: {e}; nothing was changed"),
                },
                ..Did::NOTHING
            };
        }
    };
    let settings = Settings {
        cpu_features: seen.cpu_claims(),
        ray_tracing: Some(sha256),
        ..seen.settings.settings()
    };
    let shared = folder.turn_on(Part::Library, CHANGES, &settings, signer);
    let d3dmetal = if shared.stopped() {
        put_back(&before)
    } else {
        d3dmetal
    };
    Did { shared, d3dmetal }
}

/// The file D3DMetal is opened through goes last, once no settings name it.
fn turn_off(folder: &Folder, seen: &Seen, signer: &dyn Signer) -> Did {
    if let Some(refused) = foreign(seen) {
        return refused;
    }
    let others = Settings {
        cpu_features: seen.cpu_claims(),
        ray_tracing: None,
        ..seen.settings.settings()
    };
    let shared = folder.leave(&others, signer);
    let d3dmetal = if shared.stopped() {
        Outcome::Unchanged
    } else {
        folder.remove_d3dmetal()
    };
    Did { shared, d3dmetal }
}

#[cfg(test)]
mod tests;

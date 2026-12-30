//! The library in front of Apple's D3DMetal, `cuvee-d3dmetal.dylib`, for a
//! CrossOver runner's bottles, and the switches that have a part in it.
//!
//! Apple's `libd3dshared.dylib` opens the file a variable names in
//! D3DMetal's place, which Cuvee's library in Wine (see `library`) answers
//! in the game alone. Intel and Arm bottles share one D3DMetal, but each run
//! a Wine of their own, so each gets the files beside its own `ntdll.so`.
//!
//! The switches (see [`Feature`]) share that file and nothing else. Each is
//! on by a line of its own in the settings, which the library reads, so each
//! turns on and off with the others as they are.
//!
//! The rules, each tested in `front::tests`:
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
//!    a switch on again puts it right.
//! 4. A switch reads only its own share, as the others do: its line, and
//!    while that is there, that file and the library.
//! 5. That file goes in with the first switch that has a part in it and out
//!    with the last. Where it is there with the line of none of them, the
//!    ray tracing switch shows it, so that one can take it out.

pub(crate) mod d3dmetal;
pub(crate) mod release;

use std::path::PathBuf;

use crate::digest;
use crate::library::settings::{Frames, Settings, Written};
use crate::library::{
    self, Done, Folder, Listed, NOT_BUNDLED, NOT_IN_APP, Refusal, Seen, Unfit, put_back, stopped,
};
use crate::ntdll::{Change, NO_ROOM, Part};
use crate::patch::Signer;
use crate::reach::{GraphicsLayer, Reach};
use crate::report::{FileReport, FileState, Outcome, Report};
use crate::runner::Arch;
use d3dmetal::D3dMetal;

/// What a refusal for want of a D3DMetal that can be opened through the
/// library says to do. A switch can wait on a GPTK install queued in the same
/// run, so the D3DMetal judged here may be one just installed.
pub(crate) const INSTALL_GPTK: &str = "Install the newest Game Porting Toolkit 4 to use this.";

/// The library's own terms, as they came with the build this one carries.
/// The rest of Cuvee is open source.
pub const LIBRARY_TERMS: &str = include_str!("../../../sidecar/cuvee-d3dmetal/LICENSE");

/// A switch with a part in the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Feature {
    /// Keeps games with ray tracing running that D3DMetal stops: it ends one
    /// that describes its geometry with NVIDIA's opacity micromaps, and the
    /// library leaves them out.
    RayTracing,
    /// Makes the frames of DLSS Frame Generation and lets games offer 3x and
    /// 4x (see `frame_generation`).
    FrameGeneration,
}

impl Feature {
    const ALL: [Feature; 2] = [Feature::RayTracing, Feature::FrameGeneration];

    /// Whether its line is among `settings`.
    fn is_on(self, settings: &Settings) -> bool {
        match self {
            Feature::RayTracing => settings.ray_tracing,
            Feature::FrameGeneration => settings.frame_generation.is_some(),
        }
    }

    /// Writes its line into `settings` or takes it out. One that is there
    /// already stays as it is.
    fn turn(self, on: bool, settings: &mut Settings) {
        match self {
            Feature::RayTracing => settings.ray_tracing = on,
            Feature::FrameGeneration => {
                settings.frame_generation =
                    on.then(|| settings.frame_generation.unwrap_or_default());
            }
        }
    }

    /// Whether its switch has anything in the folder `seen` was read from.
    fn claims(self, seen: &Seen) -> bool {
        let settings = seen.settings.settings();
        self.is_on(&settings)
            || (self == Feature::RayTracing
                && seen.front_claims()
                && !Feature::ALL.iter().any(|f| f.is_on(&settings)))
    }
}

/// Why one kind of bottle cannot get what a switch turns on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeftOut {
    /// Its `ntdll.so` has no room to load the library.
    NoRoom,
    /// A file the switch would write is not one Cuvee knows; the reason is
    /// a clause.
    UnknownFile { file: String, reason: String },
    /// This CrossOver has no D3DMetal.
    NoD3dMetal,
    /// Its D3DMetal is too old for the library, as those before GPTK 4.0
    /// beta 4 are.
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
            LeftOut::TooOld => "this CrossOver's D3DMetal is too old".into(),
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

/// Whether one kind of bottle can get what a switch turns on, on or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cover {
    Covered,
    /// The runner has no Wine for such bottles, or one that loads no
    /// D3DMetal.
    Absent,
    LeftOut(LeftOut),
}

/// A switch as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    /// `ntdll.so`, the library, the file D3DMetal is opened through and the
    /// settings for Intel bottles, then for Arm ones where the runner has
    /// any that load D3DMetal. A kind left out reads as unrecognised, with
    /// why, and the summary leaves it out unless no kind is covered.
    pub report: Report,
    pub intel: Cover,
    pub arm: Cover,
}

/// What of one CrossOver install the switches read and write.
#[derive(Debug, Clone)]
pub(crate) struct Files {
    pub wine: library::Files,
    /// The GPTK folder games get D3DMetal from, whether or not it exists;
    /// `None` where there is no place for one.
    pub gptk: Option<PathBuf>,
    /// Whether its Wine loads D3DMetal in Arm bottles.
    pub d3dmetal_in_arm: bool,
}

/// How many files of a folder a switch writes.
const FILES: usize = 4;

/// One folder, judged for one switch.
pub(crate) struct Judged {
    seen: Seen,
    cover: Cover,
    /// Cuvee's files for this switch are there.
    on: bool,
    /// Those of `ntdll.so`, the library, the file D3DMetal is opened
    /// through, then the settings.
    states: [FileState; FILES],
}

impl Judged {
    fn of(files: &Files, folder: &Folder, feature: Feature, signer: &dyn Signer) -> Judged {
        let seen = folder.seen(Part::Library, signer);
        let on = seen.wine && feature.claims(&seen);
        let cover = cover(files, folder, &seen);
        let states = match &cover {
            _ if on => states_on(folder, &seen, feature, signer),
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

    /// How the frames of multi frame generation go out here; `None` while it
    /// is off.
    pub(crate) fn frames(&self) -> Option<Frames> {
        self.seen
            .settings
            .settings()
            .frame_generation
            .filter(|_| self.seen.wine)
    }

    /// Has them go out as `frames` says, where multi frame generation is on
    /// in `folder`, which this was judged from.
    pub(crate) fn pace(&self, folder: &Folder, frames: Frames) -> Outcome {
        if self.frames().is_none_or(|now| now == frames) {
            return Outcome::Unchanged;
        }
        folder.write_settings(&Settings {
            frame_generation: Some(frames),
            ..seen_settings(&self.seen)
        })
    }

    /// Whether the folder counts in the summary and takes a change.
    fn counts(&self) -> bool {
        self.on || self.cover == Cover::Covered
    }
}

/// Whether `folder`'s bottles can have D3DMetal opened through the library.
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

/// What each file of a folder `feature`'s switch is on in holds of it.
fn states_on(
    folder: &Folder,
    seen: &Seen,
    feature: Feature,
    signer: &dyn Signer,
) -> [FileState; FILES] {
    let is_named =
        |sha256: &String| digest::sha256_file_hex(&folder.d3dmetal).is_ok_and(|now| now == *sha256);
    let settings = match &seen.settings {
        Written::AsCuvee(settings)
            if feature.is_on(settings) && settings.d3dmetal.as_ref().is_some_and(is_named) =>
        {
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

/// Both folders, Intel's first, judged for `feature`'s switch.
pub(crate) fn judge(files: &Files, feature: Feature, signer: &dyn Signer) -> [Judged; 2] {
    files
        .wine
        .each()
        .map(|folder| Judged::of(files, folder, feature, signer))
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

/// What `feature`'s switch holds and whom it covers.
pub(crate) fn view(files: &Files, feature: Feature, signer: &dyn Signer) -> View {
    let now = judge(files, feature, signer);
    let before = now.each_ref().map(|j| j.states.clone());
    let report = report(files, &now, before, [Did::NOTHING, Did::NOTHING]);
    let [intel, arm] = now.map(|j| j.cover);
    View { report, intel, arm }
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

/// What a switch reaches: each kind of bottle it covers, for games on
/// D3DMetal alone, the only layer whose library it is opened in place of.
pub(crate) fn reach(view: &View) -> Reach {
    let covered = [(Arch::Intel, &view.intel), (Arch::Arm, &view.arm)]
        .into_iter()
        .filter(|(_, cover)| **cover == Cover::Covered)
        .map(|(kind, _)| kind);
    Reach::of(&view.report.summary, covered, Some(GraphicsLayer::D3dMetal))
}

/// Turns `feature`'s switch on for each kind of bottle it covers, or off for
/// both.
pub(crate) fn set(files: &Files, feature: Feature, on: bool, signer: &dyn Signer) -> Report {
    let judged = judge(files, feature, signer);
    let taken = judged.iter().any(Judged::counts);
    let mut did = [Did::NOTHING, Did::NOTHING];
    for ((folder, judged), did) in files.wine.each().into_iter().zip(&judged).zip(&mut did) {
        *did = match on {
            true if judged.counts() => turn_on(folder, &judged.seen, feature, signer),
            true if !taken && folder.arch() == Arch::Intel => {
                Did::refused(refusal(folder, &judged.cover))
            }
            false if judged.on => turn_off(folder, &judged.seen, feature, signer),
            _ => Did::NOTHING,
        };
    }
    let before = judged.map(|j| j.states);
    report(files, &judge(files, feature, signer), before, did)
}

/// The report where `feature`'s switch cannot turn on for a reason of its
/// own, `why`, and nothing is changed.
pub(crate) fn refused(files: &Files, feature: Feature, why: &str, signer: &dyn Signer) -> Report {
    let now = judge(files, feature, signer);
    let before = now.each_ref().map(|j| j.states.clone());
    let refused = Did {
        d3dmetal: Outcome::Refused {
            reason: format!("{why} Nothing was changed."),
        },
        ..Did::NOTHING
    };
    report(files, &now, before, [refused, Did::NOTHING])
}

/// The lines in `seen`, with those of the switches that have anything there
/// but lost their own.
fn seen_settings(seen: &Seen) -> Settings {
    Settings {
        cpu_features: seen.cpu_claims(),
        ray_tracing: Feature::RayTracing.claims(seen),
        ..seen.settings.settings()
    }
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
fn turn_on(folder: &Folder, seen: &Seen, feature: Feature, signer: &dyn Signer) -> Did {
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
    let mut settings = Settings {
        d3dmetal: Some(sha256),
        ..seen_settings(seen)
    };
    feature.turn(true, &mut settings);
    let shared = folder.turn_on(Part::Library, CHANGES, &settings, signer);
    let d3dmetal = if shared.stopped() {
        put_back(&before)
    } else {
        d3dmetal
    };
    Did { shared, d3dmetal }
}

/// The file D3DMetal is opened through stays for the other switches with a
/// part in it, and with none goes last, once no settings name it.
fn turn_off(folder: &Folder, seen: &Seen, feature: Feature, signer: &dyn Signer) -> Did {
    if let Some(refused) = foreign(seen) {
        return refused;
    }
    let mut others = seen_settings(seen);
    feature.turn(false, &mut others);
    let stays = Feature::ALL.iter().any(|f| f.is_on(&others));
    if !stays {
        others.d3dmetal = None;
    }
    let shared = folder.leave(&others, signer);
    let d3dmetal = if stays || shared.stopped() {
        Outcome::Unchanged
    } else {
        folder.remove_d3dmetal()
    };
    Did { shared, d3dmetal }
}

#[cfg(test)]
mod tests;

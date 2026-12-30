//! The switch for multi frame generation: 3x and 4x DLSS Frame Generation
//! in a CrossOver's D3DMetal bottles, where D3DMetal alone offers 2x.
//!
//! Cuvee's library in front of D3DMetal (see `front`) makes every frame
//! between two real ones, 2x's too, where its settings hold this switch's
//! line. A bottle that sets `CUVEE_MFG` itself keeps its own choice, as the
//! library goes by a game's environment first.
//!
//! Cuvee writes nothing per bottle: D3DMetal makes frames between real ones
//! only where DLSS is on, which CrossOver's own setting for each bottle
//! decides.
//!
//! The rules, each tested in `frame_generation::tests`:
//!
//! 1. It is one of the switches with a part in that library and follows
//!    their rules: it brings the library itself, and turned off leaves it to
//!    the others that still have a part in it.
//! 2. Turning it on is refused where this Mac keeps DLSS off. Turning it off
//!    is always possible.
//! 3. Under it, a second switch paces the frames to the display, on by
//!    default: turned off, the line says so, and frames are shown as made,
//!    as with V-Sync off. It can only be turned off while multi frame
//!    generation is on, and turning that off takes the choice out with the
//!    line. A bottle's own `CUVEE_MFG_PACING` still wins.

use crate::front::{self, Feature, Files, Judged, View};
use crate::library::Folder;
use crate::library::settings::Frames;
use crate::patch::Signer;
use crate::reach::Reach;
use crate::report::{FileReport, FileState, Outcome, Report};

/// Why frames cannot be left unpaced: that is a choice under multi frame
/// generation, which is off.
pub(crate) const PACING_NEEDS_FRAME_GENERATION: &str =
    "Turn on Multi frame generation first: pacing is a choice under it.";

/// The switch on one CrossOver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameGenerationView {
    /// Its files and the kinds of bottle it covers.
    pub front: View,
    /// The settings of each kind of bottle it is on for, patched where they
    /// leave its frames unpaced: original while they are paced or it is off.
    pub unpaced: Report,
    /// Why this Mac keeps it from working, as a sentence: DLSS is off.
    /// `None` where it can work.
    pub dlss_off: Option<String>,
}

/// The switch as `files` hold it, where `dlss_off` says why this Mac keeps
/// DLSS off, if it does.
pub(crate) fn view(
    files: &Files,
    dlss_off: Option<&str>,
    signer: &dyn Signer,
) -> FrameGenerationView {
    let judged = judge(files, signer);
    FrameGenerationView {
        front: front::view(files, Feature::FrameGeneration, signer),
        unpaced: pacing_report(files, &judged, &judged, UNCHANGED),
        dlss_off: dlss_off.map(str::to_owned),
    }
}

/// What the switch reaches: each kind of bottle it covers, unless this Mac
/// keeps DLSS off.
pub(crate) fn reach(view: &FrameGenerationView) -> Reach {
    if view.dlss_off.is_some() {
        return Reach::NOTHING;
    }
    front::reach(&view.front)
}

/// Turns it on for each kind of bottle it covers, or off for both. Turning
/// it on is refused where `dlss_off` says why this Mac keeps DLSS off.
pub(crate) fn set(files: &Files, on: bool, dlss_off: Option<&str>, signer: &dyn Signer) -> Report {
    match dlss_off {
        Some(why) if on => front::refused(files, Feature::FrameGeneration, why, signer),
        _ => front::set(files, Feature::FrameGeneration, on, signer),
    }
}

/// Paces its frames to the display (`paced`), or shows them as made, for
/// each kind of bottle it is on for. Not pacing them is refused where it is
/// on for none.
pub(crate) fn set_pacing(files: &Files, paced: bool, signer: &dyn Signer) -> Report {
    let judged = judge(files, signer);
    if !paced && judged.iter().all(|j| j.frames().is_none()) {
        let refused = Outcome::Refused {
            reason: format!("{PACING_NEEDS_FRAME_GENERATION} Nothing was changed."),
        };
        return pacing_report(files, &judged, &judged, [refused, Outcome::Unchanged]);
    }
    let frames = if paced {
        Frames::Paced
    } else {
        Frames::Uncapped
    };
    let mut outcomes = UNCHANGED;
    for ((folder, judged), outcome) in files
        .wine
        .each()
        .into_iter()
        .zip(&judged)
        .zip(&mut outcomes)
    {
        *outcome = match judged.pace(folder, frames) {
            Outcome::Patched if paced => Outcome::Removed,
            other => other,
        };
    }
    pacing_report(files, &judged, &judge(files, signer), outcomes)
}

/// Nothing was done to either folder's settings.
const UNCHANGED: [Outcome; 2] = [Outcome::Unchanged, Outcome::Unchanged];

fn judge(files: &Files, signer: &dyn Signer) -> [Judged; 2] {
    front::judge(files, Feature::FrameGeneration, signer)
}

/// How the frames go out in the settings of each folder the switch is on in,
/// or in Intel's where it is on in none.
fn pacing_report(
    files: &Files,
    before: &[Judged; 2],
    after: &[Judged; 2],
    outcomes: [Outcome; 2],
) -> Report {
    let [intel, arm] = after.each_ref().map(|j| j.frames().is_some());
    let listed = [intel || !arm, arm];
    let reports = files
        .wine
        .each()
        .into_iter()
        .zip(before)
        .zip(after)
        .zip(outcomes)
        .zip(listed)
        .filter(|(_, listed)| *listed)
        .map(|((((folder, before), after), outcome), _)| {
            settings_report(folder, state(before), state(after), outcome)
        })
        .collect();
    Report::new(reports)
}

fn settings_report(
    folder: &Folder,
    before: FileState,
    after: FileState,
    outcome: Outcome,
) -> FileReport {
    FileReport {
        label: folder.settings_label(),
        path: folder.settings.clone(),
        before,
        after,
        outcome,
        note: None,
    }
}

/// What a folder's settings hold of the pacing switch.
fn state(judged: &Judged) -> FileState {
    match judged.frames() {
        Some(Frames::Uncapped) => FileState::Patched,
        Some(Frames::Paced) | None => FileState::Original,
    }
}

#[cfg(test)]
mod tests;

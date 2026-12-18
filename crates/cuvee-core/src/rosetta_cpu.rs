//! Filling in the CPU features Rosetta lacks, for a CrossOver runner's
//! Intel bottles.
//!
//! Under Rosetta CPUID announces no CLFLUSHOPT, PREFETCHW, CLWB or RDPID;
//! CLWB, RDPID, RDSEED, SERIALIZE and CLDEMOTE stop the program; a
//! non-canonical address is reported as itself rather than as a #GP; and
//! hardware breakpoints never fire. Cuvee's library corrects these from
//! inside every Wine process when its settings ask for it (see `library`),
//! with the help of two places the switch rewrites in Wine's x86_64
//! `ntdll.so` (see `ntdll`). RDSEED and SERIALIZE it runs but does not
//! announce, so a program keeps to RDRAND and CPUID, which never stop.
//!
//! The rules, each tested in `rosetta_cpu::tests`:
//!
//! 1. The switch reads only its own share: the two places, its line in the
//!    settings, and the library and its load command while either of those
//!    is there. With none of them it reads as off, whatever the other
//!    switches have installed.
//! 2. Turning it off takes out its own share, and the library with it only
//!    when no other switch uses it.
//! 3. An install from before the settings file existed has the two places
//!    and an earlier library, and reads as written by an earlier version.

pub(crate) mod sites;

use crate::library::settings::{Settings, Written};
use crate::library::{Done, Folder, Seen};
use crate::ntdll::Part;
use crate::patch::Signer;
use crate::reach::Reach;
use crate::report::{FileState, Report};

/// What the switch's files hold: `ntdll.so`'s edits, the library, then its
/// settings.
pub(crate) fn status(folder: &Folder, signer: &dyn Signer) -> Report {
    let seen = folder.seen(Part::CpuFeatures, signer);
    let now = states(&seen);
    Report::new(folder.reports(seen.ntdll.note, now.clone(), now, Done::NOTHING))
}

/// What the switch reaches: the kind of bottle whose `ntdll.so` it edits,
/// which is the Intel one, the only kind that runs under Rosetta.
pub(crate) fn reach(folder: &Folder, report: &Report) -> Reach {
    Reach::of(&report.summary, [folder.ntdll.arch], None)
}

/// What each file holds of the switch. With no `ntdll.so` there is no Wine
/// to put the others beside, so absent ones are missing too, and the
/// switch reads as missing as the others do.
fn states(seen: &Seen) -> [FileState; 3] {
    let absent = if seen.wine {
        FileState::Original
    } else {
        FileState::Missing
    };
    let library = match seen.library.clone() {
        FileState::Original => absent.clone(),
        unknown @ FileState::Unrecognised { .. } => unknown,
        state if seen.cpu_claims() => state,
        _ => absent.clone(),
    };
    let settings = match settings_state(seen) {
        FileState::Original => absent,
        state => state,
    };
    [seen.ntdll.state.clone(), library, settings]
}

/// What the settings file holds of the switch.
fn settings_state(seen: &Seen) -> FileState {
    match &seen.settings {
        Written::AsCuvee(settings) if settings.cpu_features => FileState::Patched,
        Written::Otherwise(settings) if settings.cpu_features => FileState::PartlyPatched,
        Written::Unreadable(reason) => FileState::unrecognised(reason.clone()),
        Written::Absent
            if seen.ntdll.cpu_sites && seen.library == FileState::PatchedEarlierIdentity =>
        {
            FileState::PatchedEarlierIdentity
        }
        _ => FileState::Original,
    }
}

/// Turns the switch on or off. Nothing is written unless every file can
/// take the change.
pub(crate) fn set(folder: &Folder, on: bool, signer: &dyn Signer) -> Report {
    let before = folder.seen(Part::CpuFeatures, signer);
    let done = change(folder, &before, on, signer);
    let after = folder.seen(Part::CpuFeatures, signer);
    Report::new(folder.reports(
        after.ntdll.note.clone(),
        states(&before),
        states(&after),
        done,
    ))
}

fn change(folder: &Folder, seen: &Seen, on: bool, signer: &dyn Signer) -> Done {
    if !seen.wine {
        return folder.without_wine().done();
    }
    if !on && !seen.cpu_claims() {
        return Done::NOTHING;
    }
    let settings = Settings {
        cpu_features: on,
        ..seen.settings.settings()
    };
    // Nothing else uses the library once no line is left.
    let library = settings != Settings::default();
    let changes: &[_] = match (on, library) {
        (true, _) => &[(Part::Library, true), (Part::CpuFeatures, true)],
        (false, true) => &[(Part::CpuFeatures, false)],
        (false, false) => &[(Part::Library, false), (Part::CpuFeatures, false)],
    };
    if let Some(refusal) = folder.refusal(changes, on, signer) {
        return refusal.done();
    }
    if on {
        folder.turn_on(Part::CpuFeatures, changes, &settings, signer)
    } else {
        folder.turn_off(
            Part::CpuFeatures,
            changes,
            library.then_some(&settings),
            signer,
        )
    }
}

#[cfg(test)]
mod tests;

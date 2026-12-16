//! Filling in the CPU features Rosetta lacks, for a CrossOver runner's
//! Intel bottles.
//!
//! Under Rosetta CPUID announces no CLFLUSHOPT, PREFETCHW, CLWB or RDPID;
//! CLWB, RDPID and CLDEMOTE stop the program; a non-canonical address is
//! reported as itself rather than as a #GP; and hardware breakpoints never
//! fire. Cuvee's library corrects these from inside every Wine process
//! when its settings ask for it (see `library`), with the help of two
//! places the switch rewrites in Wine's x86_64 `ntdll.so` (see `ntdll`).
//!
//! The rules, each tested in `rosetta_cpu::tests`:
//!
//! 1. The switch reads only its own share: the two places, its line in the
//!    settings, and the library and its load command while either of those
//!    is there. With none of them it reads as off, whatever the shader
//!    switch has installed.
//! 2. Turning it off takes out its own share, and the library with it only
//!    when the shader switch does not use it.
//! 3. An install from before the settings file existed has the two places
//!    and an earlier library, and reads as written by an earlier version.

pub(crate) mod sites;

use crate::library::settings::{Settings, Written};
use crate::library::{Done, Folder, Refusal, Seen};
use crate::ntdll::Part;
use crate::patch::Signer;
use crate::report::{FileState, Report};

/// What the switch's files hold: `ntdll.so`'s edits, the library, then its
/// settings.
pub(crate) fn status(folder: &Folder, signer: &dyn Signer) -> Report {
    let now = states(folder, signer);
    Report::new(folder.reports(Part::CpuFeatures, signer, now.clone(), now, Done::NOTHING))
}

/// What each file holds of the switch. With no `ntdll.so` there is no Wine
/// to put the others beside, so absent ones are missing too, and the
/// switch reads as missing as the others do.
fn states(folder: &Folder, signer: &dyn Signer) -> [FileState; 3] {
    let seen = folder.seen(signer);
    let absent = if seen.wine {
        FileState::Original
    } else {
        FileState::Missing
    };
    let ntdll = folder.ntdll.status(Part::CpuFeatures, signer).after;
    let library = match seen.library.clone() {
        FileState::Original => absent.clone(),
        unknown @ FileState::Unrecognised { .. } => unknown,
        state if seen.cpu_claims() => state,
        _ => absent.clone(),
    };
    let settings = match settings_state(&seen) {
        FileState::Original => absent,
        state => state,
    };
    [ntdll, library, settings]
}

/// What the settings file holds of the switch.
fn settings_state(seen: &Seen) -> FileState {
    match &seen.settings {
        Written::AsCuvee(settings) if settings.cpu_features => FileState::Patched,
        Written::Otherwise(settings) if settings.cpu_features => FileState::PartlyPatched,
        Written::Unreadable(reason) => FileState::Unrecognised {
            reason: reason.clone(),
        },
        Written::Absent if seen.cpu_sites && seen.library == FileState::PatchedEarlierIdentity => {
            FileState::PatchedEarlierIdentity
        }
        _ => FileState::Original,
    }
}

/// Turns the switch on or off. Nothing is written unless every file can
/// take the change.
pub(crate) fn set(folder: &Folder, on: bool, signer: &dyn Signer) -> Report {
    let before = states(folder, signer);
    let done = change(folder, on, signer);
    Report::new(folder.reports(
        Part::CpuFeatures,
        signer,
        before,
        states(folder, signer),
        done,
    ))
}

fn change(folder: &Folder, on: bool, signer: &dyn Signer) -> Done {
    let seen = folder.seen(signer);
    if !seen.wine {
        return Refusal::Ntdll(format!(
            "it was not found at {}, so nothing was changed.",
            folder.ntdll.installed.display()
        ))
        .done();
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

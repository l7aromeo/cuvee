//! The switch for multi frame generation: 3x and 4x DLSS Frame Generation
//! in a CrossOver's D3DMetal bottles, where D3DMetal alone offers 2x.
//!
//! Cuvee's D3DMetal library, which the ray tracing switch has D3DMetal
//! opened through, makes the extra frames when the game's environment holds
//! `CUVEE_MFG=1`. The switch writes that variable into CrossOver's launcher,
//! `bin/wine`, right before the launcher sets the bottle's own variables, so
//! every bottle of the CrossOver gets it and a bottle that sets `CUVEE_MFG`
//! itself keeps its own value. A game started from a launcher app gets it
//! too: Wine sends the launcher's environment to the app's helper, which
//! sets it before D3DMetal, and the library with it, loads.
//!
//! Cuvee writes nothing per bottle: D3DMetal makes the frame interpolator
//! the library works in only where DLSS is on, which CrossOver's own
//! setting for each bottle decides.
//!
//! The rules, each tested in `frame_generation::tests`:
//!
//! 1. The line follows the launcher's rules ([`crate::script`]): it goes in
//!    and comes out on its own, beside the other switches' lines.
//! 2. It is offered for each kind of bottle, Intel or Arm, whose games open
//!    D3DMetal through Cuvee's library: the ray tracing switch decides that
//!    and reads it from disk, and this switch reuses its reading. A kind
//!    held back only because that switch is off waits on it, so both can
//!    turn on in one run. Anywhere else it says why, and what to do where
//!    something can be done.
//! 3. Turning it on is refused where no kind can use it. Turning it off is
//!    always possible, so a line Cuvee wrote can always be taken out.
//! 4. Under it, a second switch paces the frames to the display, on by
//!    default: turned off, a second line sets `CUVEE_MFG_PACING=uncapped`
//!    beside the first, so frames are shown as made, as with V-Sync off. It
//!    can only be turned off while multi frame generation is on, and turning
//!    that off takes both lines out. A bottle's own `CUVEE_MFG_PACING`
//!    still wins.
//! 5. Where the line is on but the library that makes the frames is one an
//!    earlier Cuvee wrote, the switch reads as an earlier version's.
//!    Turning it on puts this Cuvee's library in place first, whether or not
//!    the line is there, and leaves the line as it is where that fails.

use crate::library::stopped;
use crate::ray_tracing::{Cover, RayTracingView};
use crate::reach::{GraphicsLayer, Reach};
use crate::report::{Outcome, Report, Summary};
use crate::runner::Arch;
use crate::script::{
    self, Checker, Edit, FRAME_GENERATION_EDIT_INDEX, FRAME_PACING_EDIT_INDEX, Script, Side,
};

/// The variable that turns the library's frame generator on, and the only
/// value that does.
pub(crate) const GENERATOR_ON: (&str, &str) = ("CUVEE_MFG", "1");

/// The variable that chooses how the frames go out, and the only value that
/// leaves them unpaced.
pub(crate) const UNPACED: (&str, &str) = ("CUVEE_MFG_PACING", "uncapped");

/// The line the switch writes, before the bottle's variables are set so a
/// bottle's own value wins.
pub(crate) const LAUNCHER_EDIT: Edit = Edit {
    label: "Multi frame generation",
    anchor: crate::launcher_env::LAUNCHER_ANCHOR,
    anchor_name: "the line that sets the bottle's variables",
    side: Side::Before,
    lines: &[
        "    $ENV{CUVEE_MFG} = \"1\"; # Cuvee: multi frame generation; a bottle's own value, set next, wins",
    ],
    earlier: &[],
};

/// The line written while frames are not paced to the display, beside
/// [`LAUNCHER_EDIT`]'s and so before the bottle's variables too. Paced, the
/// default, writes nothing, so the library's own default applies.
pub(crate) const PACING_EDIT: Edit = Edit {
    label: "Pace frames to the display",
    anchor: crate::launcher_env::LAUNCHER_ANCHOR,
    anchor_name: "the line that sets the bottle's variables",
    side: Side::Before,
    lines: &[
        "    $ENV{CUVEE_MFG_PACING} = \"uncapped\"; # Cuvee: frames shown as made, not paced to the display; a bottle's own value, set next, wins",
    ],
    earlier: &[],
};

/// Why frames cannot be left unpaced: that is a choice under multi frame
/// generation, which is off.
pub(crate) const PACING_NEEDS_FRAME_GENERATION: &str =
    "Turn on Multi frame generation first: pacing is a choice under it.";

/// Where the library is not loaded only because the ray tracing switch is
/// off or partly on for that kind: turned on in the same run, it is.
pub(crate) const RAY_TRACING_OFF: &str =
    "Turn on Fix ray tracing crashes too: its library makes the frames.";

/// Where this CrossOver runs no such bottles, or runs them without D3DMetal.
const NO_D3DMETAL_INTEL: &str = "This CrossOver runs no Intel bottles with D3DMetal.";
const NO_D3DMETAL_ARM: &str = "This CrossOver's Arm bottles do not run D3DMetal.";

/// The switch on one CrossOver: its line, and whether each kind of bottle
/// can use it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameGenerationView {
    /// The launcher's line, patched where `bin/wine` sets `CUVEE_MFG=1`,
    /// and while it is, each library making the frames that an earlier Cuvee
    /// wrote.
    pub report: Report,
    /// The line that leaves frames unpaced, patched where `bin/wine` sets
    /// `CUVEE_MFG_PACING=uncapped`; original where frames are paced.
    pub unpaced: Report,
    /// Why Intel bottles cannot use it; `None` where they can.
    pub intel: Option<String>,
    /// Why Arm bottles cannot use it; `None` where they can.
    pub arm: Option<String>,
    /// A kind of bottle that can use it has the frames made by a library an
    /// earlier Cuvee wrote, line or no line: turning it on puts this one's
    /// in place.
    pub earlier_library: bool,
}

impl FrameGenerationView {
    /// Why `arch`'s bottles cannot use it, if they cannot.
    pub fn unavailable(&self, arch: Arch) -> Option<&str> {
        match arch {
            Arch::Intel => self.intel.as_deref(),
            Arch::Arm => self.arm.as_deref(),
        }
    }

    /// Whether some kind is held back only by the ray tracing switch being
    /// off, and none can use it now: turning that switch on first, in the
    /// same run, lets this one turn on.
    pub fn waits_on_ray_tracing(&self) -> bool {
        self.intel.is_some() && self.arm.is_some() && Arch::ALL.iter().any(|arch| self.waits(*arch))
    }

    /// Why turning it on is refused: no kind of bottle can use it. The ray
    /// tracing switch comes first where a kind waits on it, as turning that
    /// on is all there is to do; otherwise each kind's reason, once where
    /// they are the same.
    pub fn refusal(&self) -> Option<String> {
        let (intel, arm) = (self.intel.as_deref()?, self.arm.as_deref()?);
        Some(if self.waits_on_ray_tracing() {
            RAY_TRACING_OFF.to_owned()
        } else if intel == arm {
            intel.to_owned()
        } else {
            format!("Intel bottles: {intel} Arm bottles: {arm}")
        })
    }

    fn waits(&self, arch: Arch) -> bool {
        self.unavailable(arch) == Some(RAY_TRACING_OFF)
    }
}

/// The switch on a CrossOver whose launcher is `script`, as the ray tracing
/// switch `ray_tracing` reads, and where `dlss_off` says why this Mac keeps
/// DLSS off, if it does.
pub(crate) fn view(
    script: &Script,
    ray_tracing: &RayTracingView,
    dlss_off: Option<&str>,
) -> FrameGenerationView {
    let mut report = status(script);
    let unpaced = pacing_status(script);
    let earlier_library = dlss_off.is_none() && !ray_tracing.earlier.is_empty();
    if earlier_library && report.summary == Summary::Patched {
        report.files.extend(ray_tracing.earlier.iter().cloned());
        report = Report::new(report.files);
    }
    let why = |arch: Arch| -> Option<String> {
        if let Some(why) = dlss_off {
            return Some(why.to_owned());
        }
        if ray_tracing.loads_d3dmetal_library(arch) {
            return None;
        }
        Some(match ray_tracing.cover(arch) {
            Cover::Covered => RAY_TRACING_OFF.to_owned(),
            Cover::Absent => match arch {
                Arch::Intel => NO_D3DMETAL_INTEL.to_owned(),
                Arch::Arm => NO_D3DMETAL_ARM.to_owned(),
            },
            Cover::LeftOut(why) => format!(
                "Multi frame generation needs Cuvee's D3DMetal library, which cannot load here: {}.",
                why.reason()
            ),
        })
    };
    FrameGenerationView {
        report,
        unpaced,
        intel: why(Arch::Intel),
        arm: why(Arch::Arm),
        earlier_library,
    }
}

/// What the launcher holds of the line.
pub(crate) fn status(script: &Script) -> Report {
    Report::new(vec![script::status(
        script,
        script::EDITS,
        FRAME_GENERATION_EDIT_INDEX,
    )])
}

/// What the launcher holds of the line that leaves frames unpaced.
pub(crate) fn pacing_status(script: &Script) -> Report {
    Report::new(vec![script::status(
        script,
        script::EDITS,
        FRAME_PACING_EDIT_INDEX,
    )])
}

/// What the switch reaches: each kind of bottle that can use it, or will
/// once the ray tracing switch is on, in D3DMetal alone.
pub(crate) fn reach(view: &FrameGenerationView) -> Reach {
    let kinds = Arch::ALL
        .into_iter()
        .filter(|arch| view.unavailable(*arch).is_none() || view.waits(*arch));
    Reach::of(&view.report.summary, kinds, Some(GraphicsLayer::D3dMetal))
}

/// Writes the line, or takes it out by writing the kept original again
/// with every other line the launcher holds. Turning it on is refused where
/// `view` says no kind of bottle can use it.
pub(crate) fn set(
    script: &Script,
    view: &FrameGenerationView,
    on: bool,
    checker: &dyn Checker,
) -> Report {
    if let (true, Some(why)) = (on, view.refusal()) {
        let mut report = script::status(script, script::EDITS, FRAME_GENERATION_EDIT_INDEX);
        report.outcome = Outcome::Refused {
            reason: format!("{why} Nothing was changed."),
        };
        return Report::new(vec![report]);
    }
    if on {
        return Report::new(vec![script::turn(
            script,
            FRAME_GENERATION_EDIT_INDEX,
            true,
            checker,
        )]);
    }
    // The pacing line first: should the second write fail, frame
    // generation stays on with its default pacing, a state the switches
    // can show.
    let unpaced = script::turn(script, FRAME_PACING_EDIT_INDEX, false, checker);
    let refused = matches!(
        unpaced.outcome,
        Outcome::Refused { .. } | Outcome::Failed { .. }
    );
    let line = if refused {
        script::status(script, script::EDITS, FRAME_GENERATION_EDIT_INDEX)
    } else {
        script::turn(script, FRAME_GENERATION_EDIT_INDEX, false, checker)
    };
    Report::new(vec![line, unpaced])
}

/// Turns it on once `update` has put this Cuvee's library in place of an
/// earlier one: reports what changed of that, then the line, which stays as
/// it is where the library could not be replaced.
pub(crate) fn turn_on_updated(
    script: &Script,
    view: &FrameGenerationView,
    update: Report,
    checker: &dyn Checker,
) -> Report {
    let mut files = update.files;
    files.retain(|file| file.outcome != Outcome::Unchanged);
    let line = if files.iter().any(|file| stopped(&file.outcome)) {
        status(script)
    } else {
        set(script, view, true, checker)
    };
    files.extend(line.files);
    Report::new(files)
}

/// Paces frames to the display (`paced`), by taking the line that leaves
/// them unpaced out, or stops pacing them by writing it. Stopping is
/// refused while multi frame generation's own line is not on, as `view`
/// reads it: pacing is a choice under it.
pub(crate) fn set_pacing(
    script: &Script,
    view: &FrameGenerationView,
    paced: bool,
    checker: &dyn Checker,
) -> Report {
    // Held in any form a launcher can run, signed or about to be.
    let on = matches!(
        view.report.summary,
        Summary::Patched | Summary::PatchedUnsigned | Summary::PatchedEarlierIdentity
    );
    if !paced && !on {
        let mut report = script::status(script, script::EDITS, FRAME_PACING_EDIT_INDEX);
        report.outcome = Outcome::Refused {
            reason: format!("{PACING_NEEDS_FRAME_GENERATION} Nothing was changed."),
        };
        return Report::new(vec![report]);
    }
    Report::new(vec![script::turn(
        script,
        FRAME_PACING_EDIT_INDEX,
        !paced,
        checker,
    )])
}

#[cfg(test)]
mod tests;

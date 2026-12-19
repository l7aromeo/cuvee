//! What each switch of the Fixes and features row reaches on one runner: the
//! kinds of bottle it changes something for, and the graphics layer where it
//! works with one alone.
//!
//! Each switch's module says which of its parts are for which kind of bottle
//! and whether it changes them, with the same reading that decides what it
//! writes. A part it leaves as shipped reaches nothing. Here those kinds
//! become a [`Reach`]:
//!
//! 1. A switch whose files are of a build Cuvee does not support, or are
//!    missing, reaches no kind.
//! 2. Otherwise it reaches each kind of bottle one of its changed parts is
//!    for, whether the switch is on or off.
//! 3. The layer is said only where some kind is reached.

use crate::report::Summary;
use crate::runner::Arch;

/// A graphics layer a switch can work with alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphicsLayer {
    D3dMetal,
    Dxmt,
}

/// What one switch reaches on one runner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reach {
    pub intel: bool,
    pub arm: bool,
    /// The only layer whose games the switch helps; `None` when it helps
    /// games whatever they draw with, or reaches no kind of bottle.
    pub layer: Option<GraphicsLayer>,
}

impl Reach {
    /// Reaches no kind of bottle.
    pub const NOTHING: Reach = Reach {
        intel: false,
        arm: false,
        layer: None,
    };

    /// What a switch in `summary` reaches, whose changed parts are for
    /// `kinds`, and which works with `layer` alone where it names one.
    pub(crate) fn of(
        summary: &Summary,
        kinds: impl IntoIterator<Item = Arch>,
        layer: Option<GraphicsLayer>,
    ) -> Reach {
        if matches!(summary, Summary::Unsupported { .. } | Summary::Missing) {
            return Reach::NOTHING;
        }
        let reach = kinds
            .into_iter()
            .fold(Reach::NOTHING, |reach, kind| match kind {
                Arch::Intel => Reach {
                    intel: true,
                    ..reach
                },
                Arch::Arm => Reach { arm: true, ..reach },
            });
        Reach {
            layer: layer.filter(|_| reach.intel || reach.arm),
            ..reach
        }
    }
}

/// What every switch of the Fixes and features row reaches on one
/// CrossOver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reaches {
    pub wineloader: Reach,
    pub launcher_env: Reach,
    pub cpu_features: Reach,
    pub shader_cache: Reach,
    pub ray_tracing: Reach,
    pub video_decoder: Reach,
    pub frame_generation: Reach,
}

#[cfg(test)]
mod tests;

//! What `cuvee.conf`, the settings file beside Cuvee's two libraries, turns
//! on in them.
//!
//! The engine writes the file before `ntdll.so` starts loading the first, so
//! every Wine process finds it, however it was started. It holds plain
//! `key=value` lines:
//!
//! ```text
//! cpu_features=on
//! shader_cache_mib=10240
//! d3dmetal=<the SHA-256 of cuvee-d3dmetal.dylib, in hexadecimal>
//! ray_tracing=on
//! frame_generation=paced
//! ```
//!
//! The first three are for `cuvee.dylib`, which has D3DMetal opened through
//! the second library where the third names it; the others turn on that
//! library's parts. A part whose line is absent, says anything else or stands
//! twice is off, and other lines are ignored.

#[cfg(test)]
mod tests;

use crate::front::Digest;
use crate::shader_cache::{Limit, MIB};

/// The settings file's name, in the folder of the libraries that read it.
pub const FILE: &str = "cuvee.conf";

/// The line that turns the CPU part on, and the only value that does.
const CPU_FEATURES: &[u8] = b"cpu_features";
const ON: &[u8] = b"on";

/// The line that gives the shader cache's limit, in MiB.
const SHADER_CACHE_MIB: &[u8] = b"shader_cache_mib";

/// The line that has D3DMetal opened through Cuvee's library in front of it,
/// and gives that library's digest.
const D3DMETAL: &[u8] = b"d3dmetal";

/// The line that has that library keep games with ray tracing running.
const RAY_TRACING: &[u8] = b"ray_tracing";

/// The line that has it make the frames of multi frame generation, and says
/// how they go out.
const FRAME_GENERATION: &[u8] = b"frame_generation";

/// The variable of a game's environment that turns the frame generation part
/// on for it, with this value, or off, with any other, whatever the file says.
pub const OWN_FRAME_GENERATION: (&str, &str) = ("CUVEE_MFG", "1");

/// The variable of a game's environment that says how those frames go out, by
/// a name of [`Frames`], whatever the file says.
pub const OWN_FRAMES: &str = "CUVEE_MFG_PACING";

/// How the frames of multi frame generation go out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Frames {
    /// Evenly spaced, each on a refresh of the display.
    #[default]
    Paced,
    /// As they are made, as with V-Sync off.
    Uncapped,
}

impl Frames {
    pub const ALL: [Self; 2] = [Self::Paced, Self::Uncapped];

    /// What the line says for it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Paced => "paced",
            Self::Uncapped => "uncapped",
        }
    }

    /// The one `name` names; `None` for any other value.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|frames| frames.name() == name)
    }
}

/// What the libraries are asked to do. The default is nothing at all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// Fill in the CPU features Rosetta lacks.
    pub cpu_features: bool,
    /// Let Metal keep this much of each program's compiled shaders.
    pub shader_cache: Option<Limit>,
    /// Put the library with this digest in front of D3DMetal.
    pub d3dmetal: Option<Digest>,
    /// In that library, leave out what D3DMetal stops games with ray tracing
    /// for.
    pub ray_tracing: bool,
    /// In that library, make the frames of multi frame generation, which go
    /// out so.
    pub frame_generation: Option<Frames>,
}

impl Settings {
    /// Reads the settings from the file's bytes.
    #[must_use]
    pub fn parse(file: &[u8]) -> Self {
        Self {
            cpu_features: value(file, CPU_FEATURES) == Some(ON),
            shader_cache: value(file, SHADER_CACHE_MIB)
                .and_then(whole_number)
                .and_then(|mib| mib.checked_mul(MIB))
                .and_then(Limit::new),
            d3dmetal: value(file, D3DMETAL).and_then(Digest::parse),
            ray_tracing: value(file, RAY_TRACING) == Some(ON),
            frame_generation: value(file, FRAME_GENERATION)
                .and_then(|name| std::str::from_utf8(name).ok())
                .and_then(Frames::named),
        }
    }
}

/// The value of the one line for `key`; `None` when no line or more than one
/// has it.
fn value<'a>(file: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    let mut values = file
        .split(|&b| b == b'\n')
        .filter_map(|line| line.strip_prefix(key)?.strip_prefix(b"="));
    let value = values.next()?;
    values.next().is_none().then_some(value)
}

/// The number `digits` writes, in decimal digits alone: no sign and no space.
fn whole_number(digits: &[u8]) -> Option<u64> {
    if !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

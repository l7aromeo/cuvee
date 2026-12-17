//! What `cuvee.conf`, the settings file beside the library, turns on.
//!
//! The engine writes the file before `ntdll.so` starts loading the library,
//! so every Wine process finds it, however it was started. It holds plain
//! `key=value` lines:
//!
//! ```text
//! cpu_features=on
//! shader_cache_mib=10240
//! shader_cache_folder=<D3DMetal's folder for Metal's cache, as its strings give it>
//! ray_tracing=<the SHA-256 of cuvee-d3dmetal.dylib, in hexadecimal>
//! ```
//!
//! A part whose line is absent, says anything else or stands twice is off,
//! and other lines are ignored.

#[cfg(test)]
mod tests;

use crate::ray_tracing::Digest;
use crate::shader_cache::{Folder, Limit, MIB};

/// The settings file's name, in the folder of the library that reads it.
pub const FILE: &str = "cuvee.conf";

/// The line that turns the CPU part on, and the only value that does.
const CPU_FEATURES: &[u8] = b"cpu_features";
const ON: &[u8] = b"on";

/// The line that gives the shader cache's limit, in MiB.
const SHADER_CACHE_MIB: &[u8] = b"shader_cache_mib";

/// The line that gives D3DMetal's folder for Metal's cache, which the
/// library sets before Metal can fix another.
const SHADER_CACHE_FOLDER: &[u8] = b"shader_cache_folder";

/// The line that has games use ray tracing through Cuvee's library, and gives
/// the library's digest.
const RAY_TRACING: &[u8] = b"ray_tracing";

/// What the library is asked to do. The default is nothing at all.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// Fill in the CPU features Rosetta lacks.
    pub cpu_features: bool,
    /// Let Metal keep this much of each program's compiled shaders.
    pub shader_cache: Option<Limit>,
    /// Put the library with this digest in front of D3DMetal.
    pub ray_tracing: Option<Digest>,
    /// Have Metal keep the compiled shaders of games on D3DMetal in
    /// D3DMetal's folder for them.
    pub shader_cache_folder: Option<Folder>,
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
            ray_tracing: value(file, RAY_TRACING).and_then(Digest::parse),
            shader_cache_folder: value(file, SHADER_CACHE_FOLDER).and_then(Folder::parse),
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

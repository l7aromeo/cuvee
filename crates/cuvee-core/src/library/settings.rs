//! `cuvee.conf`, the settings Cuvee's libraries read as they start: plain
//! `key=value` lines, one for each switch that is on, and one naming the
//! library D3DMetal is opened through while a switch has a part in it. With
//! no file, or with no line for a part, a library leaves that part alone.

use std::path::Path;

pub(crate) use cuvee_cpu::settings::Frames;

use crate::fsx::fs;
use crate::runner::Arch;
use crate::shader_cache::ShaderCacheSize;

/// The CPU switch's line, which is there only while it is on.
const CPU_FEATURES: &str = "cpu_features";
const ON: &str = "on";
/// The shader switch's line: the size in MiB, there only while it is on.
const SHADER_CACHE_MIB: &str = "shader_cache_mib";
/// The SHA-256 of the installed `cuvee-d3dmetal.dylib`, there only while a
/// switch with a part in that library is on. `cuvee.dylib` has D3DMetal
/// opened through that file alone.
const D3DMETAL: &str = "d3dmetal";
/// The ray tracing switch's line, which is there only while it is on.
const RAY_TRACING: &str = "ray_tracing";
/// The multi frame generation switch's line, there only while it is on: how
/// its frames go out.
const FRAME_GENERATION: &str = "frame_generation";

/// What the shader switch's line holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ShaderCache {
    Size(ShaderCacheSize),
    /// A value Cuvee never writes, kept as it is while another switch
    /// changes its own line.
    Other(String),
}

/// What the libraries are told.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Settings {
    pub cpu_features: bool,
    pub shader_cache: Option<ShaderCache>,
    /// The line's value as it is, whether or not it is a file's SHA-256.
    pub d3dmetal: Option<String>,
    pub ray_tracing: bool,
    pub frame_generation: Option<Frames>,
}

impl Settings {
    /// The file as Cuvee writes it.
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        if self.cpu_features {
            text.push_str(&format!("{CPU_FEATURES}={ON}\n"));
        }
        match &self.shader_cache {
            Some(ShaderCache::Size(size)) => {
                text.push_str(&format!("{SHADER_CACHE_MIB}={}\n", size.mib()));
            }
            Some(ShaderCache::Other(value)) => {
                text.push_str(&format!("{SHADER_CACHE_MIB}={value}\n"));
            }
            None => {}
        }
        if let Some(sha256) = &self.d3dmetal {
            text.push_str(&format!("{D3DMETAL}={sha256}\n"));
        }
        if self.ray_tracing {
            text.push_str(&format!("{RAY_TRACING}={ON}\n"));
        }
        if let Some(frames) = self.frame_generation {
            text.push_str(&format!("{FRAME_GENERATION}={}\n", frames.name()));
        }
        text
    }

    fn parse(text: &str) -> Settings {
        let mut settings = Settings::default();
        for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
            match key {
                CPU_FEATURES => settings.cpu_features = value == ON,
                SHADER_CACHE_MIB => {
                    let size = value.parse().ok().map(ShaderCacheSize::from_mib);
                    settings.shader_cache = Some(match size {
                        Some(Ok(size)) => ShaderCache::Size(size),
                        _ => ShaderCache::Other(value.to_owned()),
                    });
                }
                D3DMETAL => settings.d3dmetal = Some(value.to_owned()),
                RAY_TRACING => settings.ray_tracing = value == ON,
                FRAME_GENERATION => settings.frame_generation = Frames::named(value),
                _ => {}
            }
        }
        settings
    }
}

/// The settings file as found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Written {
    Absent,
    /// Byte for byte what Cuvee writes for these settings.
    AsCuvee(Settings),
    /// Anything else, with what could be read in it.
    Otherwise(Settings),
    /// It could not be read: why, as a clause.
    Unreadable(String),
}

impl Written {
    /// What could be read in it.
    pub(crate) fn settings(&self) -> Settings {
        match self {
            Written::AsCuvee(settings) | Written::Otherwise(settings) => settings.clone(),
            Written::Absent | Written::Unreadable(_) => Settings::default(),
        }
    }
}

/// The settings file at `path`, in the folder of `arch`. The Arm library
/// has no CPU part, so Cuvee never writes that line there.
pub(crate) fn read(path: &Path, arch: Arch) -> Written {
    let data = match fs::read(path) {
        Ok(data) => data,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Written::Absent,
        Err(e) => return Written::Unreadable(format!("it could not be read: {e}")),
    };
    let mut settings = Settings::parse(&String::from_utf8_lossy(&data));
    settings.cpu_features &= arch == Arch::Intel;
    if settings != Settings::default() && settings.text().as_bytes() == data {
        Written::AsCuvee(settings)
    } else {
        Written::Otherwise(settings)
    }
}

#[cfg(test)]
mod tests;

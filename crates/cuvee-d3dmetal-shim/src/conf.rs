//! What `cuvee.conf`, beside the library, turns on in it.

use std::ffi::{OsStr, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::OnceLock;

use cuvee_cpu::settings::{FILE, Frames, Settings};
use cuvee_d3dmetal::pacing::decide::Mode;

use crate::apple;

/// The settings, read once as the library loads. Nothing is on without a
/// file that can be read.
pub(crate) fn settings() -> &'static Settings {
    static SETTINGS: OnceLock<Settings> = OnceLock::new();
    SETTINGS.get_or_init(|| {
        let inside = settings as *const c_void;
        apple::file_of(inside)
            .and_then(|library| {
                let library = Path::new(OsStr::from_bytes(library.to_bytes()));
                std::fs::read(library.with_file_name(FILE)).ok()
            })
            .map(|file| Settings::parse(&file))
            .unwrap_or_default()
    })
}

/// How the settings have frames go out.
pub(crate) fn mode() -> Mode {
    match settings().frame_generation {
        Some(Frames::Uncapped) => Mode::Uncapped,
        Some(Frames::Paced) | None => Mode::Paced,
    }
}

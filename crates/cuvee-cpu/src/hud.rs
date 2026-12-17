//! Metal's performance HUD in a CrossOver launcher app. Metal loads the
//! HUD's library when it builds its list of GPUs, if `MTL_HUD_ENABLED` is
//! set by then. A launcher app builds that list as it starts, before Wine
//! hands it the bottle's variables, so Metal never loads the HUD there; the
//! library loads it once Wine's Mac driver loads. Everywhere else Metal
//! builds the list later, with the variable set, and loads it itself.

/// The variable that turns Metal's HUD on.
pub const HUD_VARIABLE: &std::ffi::CStr = c"MTL_HUD_ENABLED";

/// The file name of Wine's Mac driver, which loads after Wine has set the
/// bottle's variables and before the game makes its first window.
const MAC_DRIVER: &[u8] = b"winemac.so";

/// The end of the HUD library's path, as Metal names it.
const HUD_FILE: &[u8] = b"/libMTLHud.dylib";

/// Where macOS keeps GPU drivers. Metal loads the one for the Mac's GPU
/// when it builds its list of GPUs, and not before.
const DRIVERS: &[u8] = b"/System/Library/Extensions/";

/// The part of a path inside a bundle.
const BUNDLE: &[u8] = b".bundle/";

/// Whether `file`, an image's file name, is Wine's Mac driver.
pub fn is_mac_driver(file: &[u8]) -> bool {
    file == MAC_DRIVER
}

/// Whether `path`, an image's path, is a GPU driver, which shows that Metal
/// has built its list of GPUs.
pub fn is_gpu_driver(path: &[u8]) -> bool {
    path.strip_prefix(DRIVERS)
        .is_some_and(|rest| rest.windows(BUNDLE.len()).any(|part| part == BUNDLE))
}

/// Whether `path`, an image's path, is the HUD's library.
pub fn is_hud(path: &[u8]) -> bool {
    path.ends_with(HUD_FILE)
}

/// The HUD library's path, found by its shape in Metal's constant data: a
/// NUL-ended string that starts with `/` and ends with the library's file
/// name. `None` unless there is exactly one.
pub fn library(sections: &[&[u8]]) -> Option<Vec<u8>> {
    let mut found = sections.iter().flat_map(|section| {
        section
            .split(|&b| b == 0)
            .filter(|text| text.starts_with(b"/") && is_hud(text))
    });
    let first = found.next()?;
    found.next().is_none().then(|| first.to_vec())
}

/// Whether to load the HUD: Metal has built its list of GPUs, so it will not
/// load it, the variable asks for it, and it is not loaded yet.
pub fn loads(gpus_listed: bool, variable: Option<&[u8]>, loaded: bool) -> bool {
    gpus_listed && !loaded && variable.is_some_and(|value| !value.is_empty() && value != b"0")
}

#[cfg(test)]
mod tests;

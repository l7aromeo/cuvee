//! The library in front of Apple's D3DMetal, `cuvee-d3dmetal.dylib`.
//!
//! Apple's `libd3dshared.dylib` opens it in D3DMetal's place and takes every
//! function from it. All but a few are D3DMetal's own, which this library
//! exports again. It has two parts, each on by a line of its own in
//! `cuvee.conf` beside it (`conf`); with neither, D3DMetal is as it was.
//!
//! The ray tracing part answers the few NVAPI calls D3DMetal cannot, in
//! `nvapi_QueryInterface`, by which a game finds NVAPI's functions, and
//! passes every other on.
//!
//! The frame generation part defines the NGX functions D3DMetal's frame
//! generation goes through, around D3DMetal's own, and wraps MetalFX's frame
//! interpolator, so that games asking for 3x and 4x get the extra frames from
//! Cuvee's generator, in `interpolator`. With it on, `pacing` stands in for
//! the game's layer's `nextDrawable`, so each frame reaches the display on a
//! refresh of its own. A game's environment goes over the file: `CUVEE_MFG`
//! turns this part on (`1`) or off, and `CUVEE_MFG_PACING` chooses `paced`
//! or `uncapped`.
//!
//! What those calls do is decided by `cuvee-d3dmetal`; this crate reads
//! their arguments from the game's memory and calls Apple's functions.
//! `unsafe` is allowed here; each block says why it is sound. All of it is
//! for macOS and is empty elsewhere.

#[cfg(target_os = "macos")]
#[macro_use]
mod convention;
#[cfg(target_os = "macos")]
mod apple;
#[cfg(target_os = "macos")]
mod conf;
#[cfg(target_os = "macos")]
mod generator;
#[cfg(target_os = "macos")]
mod geometry;
#[cfg(target_os = "macos")]
mod interpolator;
#[cfg(target_os = "macos")]
mod log;
#[cfg(target_os = "macos")]
mod lookup;
#[cfg(target_os = "macos")]
mod marker;
#[cfg(target_os = "macos")]
mod micromaps;
#[cfg(target_os = "macos")]
mod ngx;
#[cfg(target_os = "macos")]
mod pacing;

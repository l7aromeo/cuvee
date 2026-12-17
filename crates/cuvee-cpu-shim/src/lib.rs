//! The library Cuvee loads into Wine: `cuvee.dylib` in CrossOver's x86_64
//! Wine, which Rosetta runs, and `cv` in its arm64 Wine.
//!
//! Wine's `ntdll.so` loads it, by a load command Cuvee adds, before Wine's
//! own code runs. It reads `cuvee.conf` beside it and runs the parts that
//! file turns on; without the file it does nothing.
//!
//! The CPU part, in the x86_64 library only:
//! - announces CLFLUSHOPT, PREFETCHW, CLWB and RDPID in Rosetta's CPUID
//!   tables;
//! - puts a signal handler in front of Wine's that runs CLWB, RDPID and
//!   CLDEMOTE, reports a non-canonical address as #GP, and watches debug
//!   registers through page protection;
//! - sees the system calls that set, read and continue with a thread's
//!   context, and those that end a thread.
//!
//! The shader part, in both: once Metal loads, has it open its shader cache
//! with the limit the file gives.
//!
//! The HUD part, in both, whenever the file turns any part on: in a
//! CrossOver launcher app, Metal lists the GPUs as the app starts, before
//! Wine hands it the bottle's variables, so it never loads its performance
//! HUD there. Once Wine's Mac driver loads, with `MTL_HUD_ENABLED` set by
//! then and Metal's list already made, it loads the HUD's library, whose
//! path it finds in Metal's own data, exactly once. Anywhere else Metal
//! loads the HUD itself and this does nothing.
//!
//! The ray tracing part, in both: once Apple's `libd3dshared.dylib` loads,
//! has it open `cuvee-d3dmetal.dylib` in D3DMetal's place, and D3DMetal keep
//! its work on the GPU from overlapping. It answers what these two files ask
//! `getenv`, and leaves the environment as it is.
//!
//! Every choice is made by `cuvee-cpu`; this crate reads and writes the
//! process. `unsafe` is allowed here (AGENTS.md); each block says why it is
//! sound. The crate also builds `cuvee-metal-check`, which says whether the
//! shader part works on this Mac. All of it is for macOS and is empty
//! elsewhere.

#[cfg(target_os = "macos")]
mod darwin;
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
mod handler;
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
mod hooks;
#[cfg(target_os = "macos")]
mod hud;
#[cfg(target_os = "macos")]
mod image;
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
mod install;
#[cfg(target_os = "macos")]
mod metal;
#[cfg(target_os = "macos")]
mod pointer;
#[cfg(target_os = "macos")]
mod ray_tracing;
#[cfg(target_os = "macos")]
mod shader_cache;
#[cfg(target_os = "macos")]
mod start;
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
mod state;

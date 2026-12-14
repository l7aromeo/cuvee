//! `cuvee.dylib`: Cuvee's library for Windows programs under Rosetta.
//!
//! CrossOver's x86_64 `ntdll.so` loads it, by a load command Cuvee adds,
//! before Wine's own code runs. It then
//! - announces CLFLUSHOPT, PREFETCHW, CLWB and RDPID in Rosetta's CPUID
//!   tables;
//! - puts a signal handler in front of Wine's that runs CLWB, RDPID and
//!   CLDEMOTE, reports a non-canonical address as #GP, and watches debug
//!   registers through page protection;
//! - sees the system calls that set, read and continue with a thread's
//!   context, and those that end a thread.
//!
//! Every choice is made by `cuvee-cpu`; this crate reads and writes the
//! process. It is the one crate allowed `unsafe` (AGENTS.md); each block
//! says why it is sound. It builds for x86_64 macOS only and is empty
//! elsewhere.

#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
mod darwin;
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
mod handler;
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
mod hooks;
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
mod install;
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
mod state;

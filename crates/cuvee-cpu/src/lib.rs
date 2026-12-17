//! What the library Cuvee loads into Wine decides, as plain safe Rust.
//!
//! [`settings`] reads `cuvee.conf`, beside the library, which says which of
//! its parts run:
//!
//! - The CPU part. Rosetta 2 runs x86-64 Windows programs under CrossOver but
//!   leaves a few things out: it raises an illegal-instruction fault for
//!   CLWB, RDPID and CLDEMOTE, reports a non-canonical address as a page
//!   fault, does not announce some features it runs, and has no debug
//!   registers. The library sits in front of Wine's signal handlers and
//!   fills those gaps. Page numbers cite the PDF of Intel's Software
//!   Developer's Manual, combined volumes.
//! - The shader part, [`shader_cache`], raises the limit of what Metal keeps
//!   of a program's compiled shaders.
//! - The ray tracing part, [`ray_tracing`], puts Cuvee's own library in front
//!   of Apple's D3DMetal.
//!
//! Every choice is made here, by pure functions over plain values; the shim,
//! `cuvee-cpu-shim`, only reads and writes the process.
//!
//! The CPU part's instruction decoding, `insn`, `fault` and `debug`, needs an
//! x86 decoder and comes with the `decode` feature, on by default. The engine
//! turns it off, as it reads only the settings and D3DMetal's folder.

#![forbid(unsafe_code)]

pub mod cpuid;
#[cfg(feature = "decode")]
pub mod debug;
#[cfg(feature = "decode")]
pub mod fault;
#[cfg(feature = "decode")]
pub mod insn;
pub mod memory;
pub mod ray_tracing;
pub mod service;
pub mod settings;
pub mod shader_cache;

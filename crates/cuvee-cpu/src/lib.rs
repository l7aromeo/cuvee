//! What the library Cuvee loads into Wine decides, as plain safe Rust.
//!
//! [`settings`] reads `cuvee.conf`, beside the library, which says which of
//! its parts run:
//!
//! - The CPU part. Rosetta 2 runs x86-64 Windows programs under CrossOver but
//!   leaves a few things out: it raises an illegal-instruction fault for
//!   CLWB, RDPID, RDSEED, SERIALIZE and CLDEMOTE, reports a non-canonical
//!   address as a page fault, does not announce some features it runs, and
//!   has no debug registers. The library sits in front of Wine's signal
//!   handlers and fills those gaps. Page numbers cite the PDF of Intel's
//!   Software Developer's Manual, combined volumes.
//! - The shader part, [`shader_cache`], raises the limit of what Metal keeps
//!   of a program's compiled shaders.
//! - The front part, [`front`], has Apple's D3DMetal opened through Cuvee's
//!   second library, which reads the same file for the parts of its own.
//!
//! Every choice is made here, by pure functions over plain values; the shim,
//! `cuvee-cpu-shim`, only reads and writes the process.

#![forbid(unsafe_code)]

pub mod cpuid;
pub mod debug;
pub mod fault;
pub mod front;
pub mod held_cache;
pub mod insn;
pub mod memory;
pub mod service;
pub mod settings;
pub mod shader_cache;

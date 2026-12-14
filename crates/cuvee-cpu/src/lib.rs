//! What Cuvee's Rosetta library decides, as plain safe Rust.
//!
//! Rosetta 2 runs x86-64 Windows programs under CrossOver but leaves a few
//! things out: it raises an illegal-instruction fault for CLWB, RDPID and
//! CLDEMOTE, reports a non-canonical address as a page fault, does not
//! announce some features it runs, and has no debug registers. The library
//! `cuvee-cpu-shim` builds into `cuvee.dylib` sits in front of Wine's signal
//! handlers and fills those gaps. Every choice it makes is made here, by pure
//! functions over plain values; the shim only reads and writes the process.
//!
//! Page numbers cite the PDF of Intel's Software Developer's Manual, combined
//! volumes.

#![forbid(unsafe_code)]

pub mod cpuid;
pub mod debug;
pub mod fault;
pub mod insn;
pub mod memory;
pub mod service;

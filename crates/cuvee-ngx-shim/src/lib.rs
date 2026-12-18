//! Cuvee's NGX layer, the `nvngx.dll` a bottle loads in front of the one
//! Apple's Game Porting Toolkit ships, which it passes every other call to.
//!
//! What the layer decides is `cuvee-ngx`'s; this crate holds the boundaries
//! it crosses: the D3D12 objects it calls ([`d3d12`]), the generator's D3D12
//! work ([`interp`]), and the DLL's exports. On the Mac, [`harness`] drives
//! the same generator through Apple's D3DMetal outside Wine, for tests.
//! `unsafe` is allowed here, and each block says why it is sound.

pub mod d3d12;
#[cfg(target_os = "macos")]
pub mod harness;
pub mod interp;

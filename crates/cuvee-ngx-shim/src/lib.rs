//! Cuvee's NGX layer, the `nvngx.dll` a bottle loads in front of the one
//! Apple's Game Porting Toolkit ships, which it passes every other call to.
//!
//! What the layer decides is `cuvee-ngx`'s; this crate holds the boundaries
//! it crosses: the D3D12 objects it calls ([`d3d12`]), and the DLL's exports.
//! `unsafe` is allowed here, and each block says why it is sound.

pub mod d3d12;

//! What the library in front of Apple's D3DMetal decides.
//!
//! Some games describe ray tracing geometry with NVIDIA's opacity
//! micromaps, through NVAPI. D3DMetal has no such geometry and ends the
//! game when it meets one. A micromap only says which parts of a triangle
//! are see-through without asking the game's own shader, so leaving it out
//! gives the same picture with more shader work. Geometry the game marks as
//! opaque is the exception: its shader is never asked, so what the micromap
//! made see-through turns solid. The library passes the geometry on as
//! plain triangles ([`geometry`]) and accepts the arrays that hold the
//! micromaps without building them ([`micromaps`]).
//!
//! D3DMetal's frame generation makes one frame between two of the game's.
//! Games that ask for 3x or 4x get the extra frames from Cuvee's own frame
//! generator ([`mfg`]), which encodes in place of MetalFX's frame
//! interpolator when D3DMetal asks it for a frame.
//!
//! With frame generation each frame needs a refresh of its own; the
//! library owns the drawables D3DMetal presents and shows each frame at its
//! time ([`pacing`]).
//!
//! Everything here is safe code on values and bytes; `cuvee-d3dmetal-shim`
//! reads them from the game's memory and calls Apple's functions.

pub mod geometry;
pub mod mfg;
pub mod micromaps;
pub mod nvapi;
pub mod pacing;
pub mod tally;

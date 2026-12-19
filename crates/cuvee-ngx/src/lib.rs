//! What Cuvee's NGX layer decides.
//!
//! The layer is a Windows DLL that a bottle loads as `nvngx.dll`. It
//! passes every NGX call to the one Apple's Game Porting Toolkit ships,
//! and makes the frames that D3DMetal's frame generation cannot: the extra
//! phases of 3x and 4x. It makes them with Cuvee's own generator, D3D12
//! compute passes recorded on the game's command list.
//!
//! Everything here is safe code on values and bytes. `cuvee-ngx-shim`
//! holds the DLL's exports and the D3D12 calls.

pub mod dxgi;
pub mod dxil;
pub mod generator;
pub mod layer;
pub mod marker;
#[cfg(any(test, feature = "testing"))]
pub mod model;
pub mod ngx;
#[cfg(any(test, feature = "testing"))]
pub mod scenes;
pub mod trace;

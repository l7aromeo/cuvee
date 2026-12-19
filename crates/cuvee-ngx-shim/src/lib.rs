//! Cuvee's NGX layer, the `nvngx.dll` a bottle loads in front of the one
//! Apple's Game Porting Toolkit ships, which it passes every other call to.
//!
//! What the layer decides is `cuvee-ngx`'s; this crate holds the boundaries
//! it crosses: the D3D12 objects it calls ([`d3d12`]), the generator's D3D12
//! work ([`interp`]), and the DLL's exports ([`exports`]). On the Mac, [`harness`] drives
//! the same generator through Apple's D3DMetal outside Wine, for tests.
//! `unsafe` is allowed here, and each block says why it is sound.

/// Calls method `$method` of the COM object `$object` with the arguments
/// given. Only inside `unsafe`: the object must be live and of the type its
/// pointer says.
macro_rules! com {
    ($object:expr, $method:ident $(, $arg:expr)* $(,)?) => {{
        let object = $object;
        ((*(*object).vtbl).$method)(object $(, $arg)*)
    }};
}

pub mod d3d12;
pub mod exports;
#[cfg(target_os = "macos")]
pub mod harness;
pub mod interp;

//! The one function the library has in place of D3DMetal's.

use std::ffi::c_void;

use cuvee_d3dmetal::nvapi::Call;
use cuvee_d3dmetal::tally::Tallies;

use crate::{apple, geometry, log, micromaps};

windows! {
    /// Gives a game the NVAPI function of an id: the library's own for the
    /// calls it answers or pacing reads, and D3DMetal's for every other.
    ///
    /// # Safety
    ///
    /// None beyond its type: any id may be asked for.
    #[unsafe(no_mangle)]
    pub(crate) fn nvapi_QueryInterface(id: u32) -> *mut c_void {
        if let Some(function) = crate::pacing::function(id) {
            return function;
        }
        match Call::with_id(id) {
            Some(call) if apple::calls().is_some() => {
                static ASKED: Tallies = Tallies::new();
                log::count(ASKED.of(call), format_args!("the game looked up: {}", call.name()));
                function(call)
            }
            _ => apple::look_up(id),
        }
    }
}

/// The library's function for `call`.
fn function(call: Call) -> *mut c_void {
    let function = match call {
        Call::Build => geometry::build as *const (),
        Call::Prebuild => geometry::prebuild as *const (),
        Call::ArrayPrebuild => micromaps::size_query as *const (),
        Call::ArrayBuild => micromaps::build as *const (),
        Call::ArrayRelocate => micromaps::relocate as *const (),
        Call::ArrayPostbuild => micromaps::size_report as *const (),
    };
    function.cast_mut().cast()
}

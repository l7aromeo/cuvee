//! The calling convention of D3DMetal's functions. A game calls them
//! directly, so on x86_64 they follow Windows' convention. On arm64 that is
//! the same as the system's for the arguments they take.

/// Defines functions, or the type of a pointer to one, of that convention.
macro_rules! windows {
    ($(#[$meta:meta])* $vis:vis type $name:ident = fn($($arg:ty),*) $(-> $ret:ty)?;) => {
        $(#[$meta])*
        #[cfg(target_arch = "x86_64")]
        $vis type $name = unsafe extern "win64" fn($($arg),*) $(-> $ret)?;
        $(#[$meta])*
        #[cfg(not(target_arch = "x86_64"))]
        $vis type $name = unsafe extern "C" fn($($arg),*) $(-> $ret)?;
    };
    ($(#[$meta:meta])* $vis:vis fn $name:ident($($arg:ident: $ty:ty),*) -> $ret:ty $body:block) => {
        $(#[$meta])*
        #[cfg(target_arch = "x86_64")]
        $vis unsafe extern "win64" fn $name($($arg: $ty),*) -> $ret $body
        $(#[$meta])*
        #[cfg(not(target_arch = "x86_64"))]
        $vis unsafe extern "C" fn $name($($arg: $ty),*) -> $ret $body
    };
}

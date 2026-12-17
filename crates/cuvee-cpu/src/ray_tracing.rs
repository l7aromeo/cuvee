//! Having Apple's D3DMetal open Cuvee's library in front of itself.
//!
//! Apple's `libd3dshared.dylib` opens the file a variable of the environment
//! names in D3DMetal's place, and D3DMetal takes a variable that keeps work
//! on the GPU from overlapping. Both ask `getenv`, through one pointer each.
//! The shim puts its own function in front of `getenv` for these two files
//! alone, which answers for the one variable each of them asks for. The
//! environment itself stays as it is: other threads may be reading it, and
//! the game and what it starts must not see the variables.

#[cfg(test)]
mod tests;

use std::ffi::CStr;

/// The library that stands in front of D3DMetal, in the folder of the
/// library that reads the settings.
pub const FILE: &str = "cuvee-d3dmetal.dylib";

/// The bytes of a SHA-256.
pub const DIGEST_LEN: usize = 32;

/// The SHA-256 of the library as the engine installed it. A file with
/// another is never opened: macOS ends a process that runs changed code, and
/// D3DMetal one whose library does not open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Digest([u8; DIGEST_LEN]);

impl Digest {
    /// The digest `digits` writes, in 64 lowercase hexadecimal digits;
    /// `None` for anything else.
    #[must_use]
    pub fn parse(digits: &[u8]) -> Option<Self> {
        let (pairs, []) = digits.as_chunks::<2>() else {
            return None;
        };
        let pairs: &[_; DIGEST_LEN] = pairs.try_into().ok()?;
        let mut digest = [0; DIGEST_LEN];
        for (byte, [high, low]) in digest.iter_mut().zip(pairs) {
            *byte = (hexadecimal(*high)? << 4) + hexadecimal(*low)?;
        }
        Some(Self(digest))
    }

    /// Whether this is the digest `found`.
    #[must_use]
    pub fn is(&self, found: &[u8; DIGEST_LEN]) -> bool {
        self.0 == *found
    }
}

/// The value of a lowercase hexadecimal digit.
fn hexadecimal(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        _ => None,
    }
}

/// One of Apple's two files whose `getenv` is answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asker {
    /// `libd3dshared.dylib`, which opens D3DMetal.
    Shared,
    /// D3DMetal itself.
    D3dMetal,
}

impl Asker {
    /// The file that gives itself the name `install_name`; `None` for any
    /// other.
    #[must_use]
    pub fn named(install_name: &CStr) -> Option<Self> {
        const SHARED: &CStr = c"@rpath/libd3dshared.dylib";
        const D3DMETAL: &CStr =
            c"/System/Library/Frameworks/D3DMetal.framework/Versions/A/D3DMetal";
        if install_name == SHARED {
            Some(Self::Shared)
        } else if install_name == D3DMETAL {
            Some(Self::D3dMetal)
        } else {
            None
        }
    }

    /// The one variable that is answered for this file.
    #[must_use]
    pub fn variable(self) -> &'static CStr {
        match self {
            Self::Shared => c"D3DMETAL_FRAMEWORK_PATH",
            Self::D3dMetal => c"MPL_ALLOW_ENCODERS_OVERLAP",
        }
    }

    /// Whether this file's `getenv` is to be answered at all. `opened` says
    /// whether `libd3dshared` was given Cuvee's library. Without that, by a
    /// path of the user's or a `libd3dshared` that knows no such variable,
    /// D3DMetal runs alone and keeps its own behaviour.
    #[must_use]
    pub fn is_answered(self, opened: bool) -> bool {
        match self {
            Self::Shared => true,
            Self::D3dMetal => opened,
        }
    }

    /// Whether the library answers when this file asks for `name`: only for
    /// its own variable, and only when the environment does not hold it
    /// (`held`), so that a value the user set counts.
    #[must_use]
    pub fn answers(self, name: &CStr, held: bool) -> bool {
        !held && name == self.variable()
    }
}

/// What D3DMetal is told for its variable: no overlap.
pub const NO_OVERLAP: &CStr = c"0";

/// Where the one pointer to `function` lies among `pointers`, those a file
/// calls other libraries through: the address of each, and the function it
/// leads to. `None` when there is none or more than one: the file is not as
/// known, and is left alone.
#[must_use]
pub fn only_pointer(
    pointers: impl IntoIterator<Item = (u64, usize)>,
    function: usize,
) -> Option<u64> {
    let mut found = pointers
        .into_iter()
        .filter(|&(_, leads_to)| leads_to == function);
    let (address, _) = found.next()?;
    found.next().is_none().then_some(address)
}

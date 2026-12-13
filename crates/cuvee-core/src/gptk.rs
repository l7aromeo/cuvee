//! Apple's Game Porting Toolkit as Cuvee installs it into CrossOver: the
//! "Evaluation environment for Windows games" Apple offers for download.

pub(crate) mod install;
pub(crate) mod licence;
pub(crate) mod mirror;
mod payload;
pub(crate) mod tree;
mod version;

pub use install::{DllSignature, GptkKind, GptkSource};
pub use licence::GptkLicence;
pub use payload::{Payload, PayloadError, Verifier};
pub use version::GptkVersion;
#[cfg(test)]
pub(crate) use version::Prerelease;

#[cfg(test)]
mod tests;

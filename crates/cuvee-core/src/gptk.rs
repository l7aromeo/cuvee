//! Apple's Game Porting Toolkit as Cuvee installs it into CrossOver: the
//! "Evaluation environment for Windows games" Apple offers for download.

mod payload;
mod version;

pub use payload::{Payload, PayloadError, Verifier};
pub use version::{GptkVersion, Prerelease};

#[cfg(test)]
mod tests;

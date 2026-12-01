//! developer.apple.com as Cuvee reads it: the downloads listing that names
//! each GPTK release and where its disk image is.
//!
//! Only the shapes `gptk-apple-login` and `gptk-patch` were seen to work
//! with are accepted; anything else is refused with a sentence naming it,
//! so a change on Apple's side is looked at rather than guessed through.

mod listing;

pub use listing::{GPTK_NAME_PREFIX, GptkRelease, ListingDate, ListingError, gptk_releases};

#[cfg(test)]
mod tests;

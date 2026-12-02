//! developer.apple.com as Cuvee reads it: the downloads listing that names
//! each GPTK release and where its disk image is, and the download itself.
//!
//! Only the shapes `gptk-apple-login` and `gptk-patch` were seen to work
//! with are accepted; anything else is refused with a sentence naming it,
//! so a change on Apple's side is looked at rather than guessed through.

mod cookies;
mod error;
mod http;
mod listing;

pub use cookies::{AppleCookie, AppleCookies};
pub use error::AppleError;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use http::testing;
pub use http::{AppleClient, Download, DownloadProgress};
pub use listing::{GPTK_NAME_PREFIX, GptkRelease, ListingDate, ListingError, gptk_releases};

#[cfg(test)]
mod tests;

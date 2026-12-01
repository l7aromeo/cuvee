//! Why a call to Apple failed. A message names a host and path, a status, a
//! cookie's name or a file, never a cookie's value or a query string.

use std::path::PathBuf;

use super::listing::ListingError;

/// Why talking to Apple failed.
#[derive(Debug, thiserror::Error)]
pub enum AppleError {
    #[error("The Apple sign-in handed over a cookie, {name:?}, that cannot be sent as it is.")]
    InvalidCookie { name: String },
    #[error(
        "The Apple sign-in handed over two cookies named {name:?}, and which one to send cannot be told."
    )]
    DuplicateCookie { name: String },
    #[error("Apple asks to sign in again.")]
    SignInNeeded,
    #[error(
        "This Apple ID may not download Apple's Game Porting Toolkit: Apple lists it, but with no file to download."
    )]
    NotEntitled,
    #[error("Apple lists no Game Porting Toolkit to download.")]
    NoGptkListed,
    #[error("{0}")]
    UnexpectedListing(ListingError),
    #[error("Apple's downloads listing is larger than {limit} bytes.")]
    ListingTooLarge { limit: u64 },
    #[error("Apple answered HTTP {status} at {at}.")]
    UnexpectedStatus { status: u16, at: String },
    #[error("Apple set a cookie that cannot be read, at {at}.")]
    UnreadableCookie { at: String },
    #[error("Apple redirected from {at} without an address that can be followed.")]
    UnreadableRedirect { at: String },
    #[error("Apple redirected to {at}, which is not an Apple address over HTTPS.")]
    UntrustedRedirect { at: String },
    #[error("Apple redirected more than {max} times, last to {at}.")]
    TooManyRedirects { max: u32, at: String },
    #[error("The file Apple sent from {at} is not a disk image.")]
    NotADiskImage { at: String },
    #[error("Apple could not be reached at {at}: {why}.")]
    Network { at: String, why: String },
    #[error("could not read or write {}: {source}", .path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// A listing Apple answered but that holds no GPTK to download, or that
/// shows the session has ended: HTML (a sign-in page) or a result code
/// other than success, as the scripts read it.
impl From<ListingError> for AppleError {
    fn from(error: ListingError) -> AppleError {
        match error {
            ListingError::NotJson | ListingError::ResultCode(_) => AppleError::SignInNeeded,
            ListingError::NotEntitled => AppleError::NotEntitled,
            ListingError::NoGptk => AppleError::NoGptkListed,
            other => AppleError::UnexpectedListing(other),
        }
    }
}

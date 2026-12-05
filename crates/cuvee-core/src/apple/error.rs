//! Why a call to Apple failed. A message names a host and path, a status or
//! a file, never a cookie's name or value or a query string: some of Apple's
//! cookie names carry an id of the session, and messages reach the Log.

use std::path::PathBuf;

use super::listing::ListingError;

/// Why talking to Apple failed.
#[derive(Debug, thiserror::Error)]
pub enum AppleError {
    #[error("The Apple sign-in handed over a cookie that cannot be sent as it is.")]
    InvalidCookie,
    #[error(
        "The Apple sign-in handed over two cookies of one name, and which one to send cannot be told."
    )]
    DuplicateCookie,
    #[error("Apple asks to sign in again. {0}")]
    SignInNeeded(AppleRefusal),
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

/// Which of Apple's answers read as an ended session. Each is taken as one,
/// as the scripts take it; which one Apple gave is what the sentence is
/// for. Places are a host and path, as [`AppleError`]'s other messages.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AppleRefusal {
    /// A redirect to Apple's `/unauthorized`.
    #[error("{from} redirected (HTTP {status}) to {to}.")]
    Unauthorized {
        from: String,
        status: u16,
        to: String,
    },
    /// A downloads listing that is not JSON, such as a sign-in page.
    #[error("The downloads listing at {at} answered HTTP {status} {}, not JSON.", kind(.content_type))]
    NotJson {
        at: String,
        status: u16,
        content_type: Option<String>,
    },
    /// A downloads listing whose `resultCode` is not success.
    #[error(
        "The downloads listing at {at} answered with result code {code}{}.",
        apple_said(.result_string, .user_string)
    )]
    ResultCode {
        at: String,
        code: i64,
        result_string: Option<String>,
        user_string: Option<String>,
    },
    /// A web page where the disk image should be.
    #[error("The download at {at} answered HTTP {status} {}, not a disk image.", kind(.content_type))]
    WebPage {
        at: String,
        status: u16,
        content_type: Option<String>,
    },
}

/// Where and how Apple answered a listing, for the sentence of a refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Answer {
    pub(crate) at: String,
    pub(crate) status: u16,
    pub(crate) content_type: Option<String>,
}

impl AppleError {
    /// What the engine says when Apple's listing answers HTTP `status`
    /// with `content_type` and no JSON, as a sign-in page does once
    /// Apple's session has ended.
    pub fn listing_not_json(status: u16, content_type: Option<String>) -> AppleError {
        AppleError::listing(
            ListingError::NotJson,
            Answer {
                at: super::http::listing_place(),
                status,
                content_type,
            },
        )
    }

    /// What the engine says when Apple lists `name` with the file `path`,
    /// which is not a disk image path.
    pub fn listing_with_file(name: String, path: String) -> AppleError {
        AppleError::UnexpectedListing(ListingError::UnexpectedPath { name, path })
    }

    /// The error for a listing Apple answered as `answer` that holds no
    /// GPTK to download, or that shows the session has ended: one that is
    /// not JSON (a sign-in page) or has a result code other than success,
    /// as the scripts read it.
    pub(crate) fn listing(error: ListingError, answer: Answer) -> AppleError {
        let Answer {
            at,
            status,
            content_type,
        } = answer;
        match error {
            ListingError::NotJson => AppleError::SignInNeeded(AppleRefusal::NotJson {
                at,
                status,
                content_type,
            }),
            ListingError::ResultCode {
                code,
                result_string,
                user_string,
            } => AppleError::SignInNeeded(AppleRefusal::ResultCode {
                at,
                code,
                result_string,
                user_string,
            }),
            ListingError::NotEntitled => AppleError::NotEntitled,
            ListingError::NoGptk => AppleError::NoGptkListed,
            other => AppleError::UnexpectedListing(other),
        }
    }
}

/// The longest text of Apple's put in a message, in characters: a sentence
/// fits, a page does not.
pub(crate) const SHOWN_LIMIT: usize = 200;
/// Stands for a word of Apple's text with an `@` in it, which could be the
/// Apple ID, so that a message pasted into an issue does not carry it.
pub(crate) const ADDRESS_STAND_IN: &str = "[address]";
/// Ends a text cut at [`SHOWN_LIMIT`].
const CUT_MARK: char = '…';

/// Text of Apple's as a message may show it: on one line, any word with an
/// `@` replaced by [`ADDRESS_STAND_IN`], and cut at [`SHOWN_LIMIT`]
/// characters.
pub(crate) fn shown(text: &str) -> String {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .map(|word| {
            if word.contains('@') {
                ADDRESS_STAND_IN
            } else {
                word
            }
        })
        .collect();
    let line = words.join(" ");
    if line.chars().count() <= SHOWN_LIMIT {
        return line;
    }
    let mut cut: String = line.chars().take(SHOWN_LIMIT).collect();
    cut.push(CUT_MARK);
    cut
}

/// A Content-Type for a sentence: quoted, or said to be absent.
fn kind(content_type: &Option<String>) -> String {
    match content_type {
        Some(kind) => format!("with Content-Type \"{kind}\""),
        None => "with no Content-Type".into(),
    }
}

/// Apple's own words beside a result code, each named by its field, or
/// nothing when it gave none.
pub(crate) fn apple_said(result_string: &Option<String>, user_string: &Option<String>) -> String {
    let said: Vec<String> = [("resultString", result_string), ("userString", user_string)]
        .into_iter()
        .filter_map(|(field, text)| text.as_ref().map(|text| format!("{field} \"{text}\"")))
        .collect();
    if said.is_empty() {
        String::new()
    } else {
        format!(" ({})", said.join(", "))
    }
}

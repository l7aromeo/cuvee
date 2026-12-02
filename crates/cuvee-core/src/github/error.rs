//! Why a call to GitHub failed. A message names a host and path and a
//! status, never a token.

/// Why talking to GitHub failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GithubError {
    #[error("GitHub could not be reached at {at}: {why}.")]
    Network { at: String, why: String },
    #[error("GitHub answered HTTP {status} at {at}.")]
    UnexpectedStatus { status: u16, at: String },
    /// GitHub's limit on requests is reached; `reset` is when it lifts, in
    /// seconds since the Unix epoch, when GitHub says.
    #[error("GitHub has had too many requests from this Mac for now. Try again later.")]
    RateLimited { reset: Option<i64> },
    #[error("GitHub's answer at {at} is larger than {limit} bytes.")]
    TooLarge { at: String, limit: u64 },
    #[error("GitHub's answer at {at} is not one Cuvee reads: {why}.")]
    UnexpectedAnswer { at: String, why: String },
    #[error("{tag} is not a DXMT release Cuvee lists.")]
    UnknownRelease { tag: String },
    #[error("GitHub lists no checksum for {name}, so Cuvee cannot check it.")]
    NoChecksum { name: String },
    #[error("{name} did not arrive intact: {why}.")]
    Damaged { name: String, why: String },
    #[error("GitHub sent the download on to {at}, which Cuvee does not download from.")]
    UntrustedRedirect { at: String },
    #[error("GitHub redirected more than {max} times, last to {at}.")]
    TooManyRedirects { max: u32, at: String },
    #[error("{path} could not be written: {why}.")]
    Io { path: String, why: String },
}

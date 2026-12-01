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
}

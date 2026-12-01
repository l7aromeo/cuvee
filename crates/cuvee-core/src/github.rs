//! DXMT's builds as GitHub lists them: stable releases, each with one
//! archive, and the builds of the last commits on `main`, from the CI runs
//! that built them.
//!
//! Listing needs no sign-in. Only the shapes measured on DXMT's repository
//! are accepted; anything else is refused with a sentence naming it, so a
//! change on GitHub's side is looked at rather than guessed through.

mod download;
mod error;
mod http;
mod listing;

pub use error::GithubError;
pub use http::GithubClient;
pub use listing::{DxmtBuilds, DxmtCommitBuild, DxmtRelease, ReleaseAsset, RunArtifact};

#[cfg(test)]
mod tests;

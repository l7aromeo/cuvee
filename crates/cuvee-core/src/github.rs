//! DXMT's builds as GitHub lists them: stable releases, each with one
//! archive, and the builds of the last commits on `main`, from the CI runs
//! that built them, as copied unchanged to the owner's mirror, since GitHub
//! serves CI artifacts only to someone signed in.
//!
//! Nothing needs a sign-in. Only the shapes measured on DXMT's repository
//! are accepted; anything else is refused with a sentence naming it, so a
//! change on GitHub's side is looked at rather than guessed through.

mod download;
mod error;
mod http;
mod listing;

pub use error::GithubError;
pub use http::GithubClient;
pub use listing::{
    DxmtBuild, DxmtBuilds, DxmtCommitBuild, DxmtRelease, ReleaseAsset, RunArtifact, WithheldBuild,
};

#[cfg(test)]
mod tests;

//! Asking GitHub's API about DXMT. Listing needs no sign-in and follows no
//! redirect: every call goes to api.github.com and nowhere else.

use std::time::Duration;

use ureq::Agent;
use ureq::http::{StatusCode, Uri};

use super::GithubError;
use super::listing::{self, DxmtBuilds, DxmtCommitBuild};
use crate::net;

/// GitHub's API, where every listing call goes.
const API: &str = "https://api.github.com";
/// DXMT's repository, as the API names it.
const REPOSITORY: &str = "/repos/3Shain/dxmt";
/// DXMT's CI workflow, by its file, whose runs build each commit.
const WORKFLOW: &str = "ci.yml";
/// Commit builds offered: the owner's "last 3 commits".
const COMMITS: usize = 3;
/// Runs asked for in one page. More than [`COMMITS`], so runs the query
/// lets through but Cuvee does not want still leave three.
const RUNS_PAGE: usize = 10;
/// Releases asked for in one page; DXMT publishes a few a year.
const RELEASES_PAGE: usize = 30;
/// The largest answer read, 4 MiB. A page of runs, the largest, is about
/// 30 KiB per run.
const ANSWER_LIMIT: u64 = 4_194_304;
/// Longest wait for any one read of an answer.
const STALL_TIMEOUT: Duration = Duration::from_secs(60);
/// The media type and API version GitHub documents for these calls.
const ACCEPT: &str = "application/vnd.github+json";
const API_VERSION: (&str, &str) = ("X-GitHub-Api-Version", "2022-11-28");
/// The headers GitHub states its request limit in: requests left, and
/// when the limit lifts, in seconds since the Unix epoch.
const RATE_REMAINING: &str = "x-ratelimit-remaining";
const RATE_RESET: &str = "x-ratelimit-reset";

/// A client for GitHub's API.
pub struct GithubClient {
    agent: Agent,
    origin: String,
}

impl Default for GithubClient {
    fn default() -> GithubClient {
        GithubClient::new()
    }
}

impl GithubClient {
    /// api.github.com over HTTPS, trusting the certificates macOS trusts.
    pub fn new() -> GithubClient {
        GithubClient::at(API.into(), STALL_TIMEOUT)
    }

    /// A client for a plain-HTTP server on this Mac, standing in for
    /// GitHub, giving up on a read after `stall`. Built only for tests and
    /// with the `test-support` feature, so no release can be pointed
    /// elsewhere.
    #[cfg(any(test, feature = "test-support"))]
    pub fn local(port: u16, stall: Duration) -> GithubClient {
        GithubClient::at(format!("http://127.0.0.1:{port}"), stall)
    }

    fn at(origin: String, stall: Duration) -> GithubClient {
        GithubClient {
            agent: net::agent(stall),
            origin,
        }
    }

    /// DXMT's releases, and the builds of the last commits on `main` whose
    /// CI run succeeded, each with its clang artifacts.
    pub fn list_dxmt_builds(&self) -> Result<DxmtBuilds, GithubError> {
        let releases = self.read(
            &format!("{REPOSITORY}/releases?per_page={RELEASES_PAGE}"),
            listing::releases,
        )?;
        let runs = self.read(
            &format!(
                "{REPOSITORY}/actions/workflows/{WORKFLOW}/runs?branch=main&event=push&status=success&per_page={RUNS_PAGE}"
            ),
            |json| listing::runs(json, COMMITS),
        )?;
        let commits = runs
            .into_iter()
            .map(|run| {
                let (x86_64, x86) = self.read(
                    &format!(
                        "{REPOSITORY}/actions/runs/{}/artifacts?per_page=100",
                        run.id
                    ),
                    listing::artifacts,
                )?;
                Ok(DxmtCommitBuild {
                    sha: run.sha,
                    title: run.title,
                    date: run.date,
                    run_id: run.id,
                    x86_64,
                    x86,
                })
            })
            .collect::<Result<Vec<_>, GithubError>>()?;
        Ok(DxmtBuilds { releases, commits })
    }

    /// GETs `path` from the API and reads the answer with `read`.
    fn read<T>(
        &self,
        path: &str,
        read: impl FnOnce(&[u8]) -> Result<T, String>,
    ) -> Result<T, GithubError> {
        let uri: Uri = format!("{}{path}", self.origin).parse().map_err(|_| {
            GithubError::UnexpectedAnswer {
                at: path.to_owned(),
                why: "the address cannot be read".into(),
            }
        })?;
        let at = format!("{}{}", uri.host().unwrap_or_default(), uri.path());
        let mut response = self
            .agent
            .get(uri)
            .header("Accept", ACCEPT)
            .header(API_VERSION.0, API_VERSION.1)
            .call()
            .map_err(|error| GithubError::Network {
                at: at.clone(),
                why: error.to_string(),
            })?;
        let status = response.status();
        if !status.is_success() {
            let header = |name: &str| {
                response
                    .headers()
                    .get(name)
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_owned)
            };
            let spent = header(RATE_REMAINING).as_deref() == Some("0");
            return Err(
                if status == StatusCode::TOO_MANY_REQUESTS
                    || (status == StatusCode::FORBIDDEN && spent)
                {
                    GithubError::RateLimited {
                        reset: header(RATE_RESET).and_then(|text| text.parse().ok()),
                    }
                } else {
                    GithubError::UnexpectedStatus {
                        status: status.as_u16(),
                        at,
                    }
                },
            );
        }
        let body = response
            .body_mut()
            .with_config()
            .limit(ANSWER_LIMIT)
            .read_to_vec()
            .map_err(|error| match error {
                ureq::Error::BodyExceedsLimit(_) => GithubError::TooLarge {
                    at: at.clone(),
                    limit: ANSWER_LIMIT,
                },
                other => GithubError::Network {
                    at: at.clone(),
                    why: other.to_string(),
                },
            })?;
        read(&body).map_err(|why| GithubError::UnexpectedAnswer { at, why })
    }
}

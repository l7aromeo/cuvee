//! Asking GitHub about DXMT. Nothing needs a sign-in. A listing call goes
//! to api.github.com and follows no redirect; a download goes to
//! github.com and follows its redirect only to GitHub's asset host.

use std::path::Path;
use std::time::Duration;

use ureq::http::{Response, StatusCode, Uri};
use ureq::{Agent, Body};

use super::GithubError;
use super::disk::Answers;
use super::listing::{self, DxmtBuilds};
use crate::net;

/// GitHub's API, where every listing call goes, and GitHub's site, where
/// every download starts.
const API: &str = "https://api.github.com";
const WEB: &str = "https://github.com";
/// The hosts a release download may go to, over HTTPS: github.com, and
/// the host its redirect names, as measured on DXMT's releases.
const RELEASE_HOSTS: [&str; 2] = ["github.com", "release-assets.githubusercontent.com"];
/// HTTPS, the only scheme a real download takes.
const HTTPS: (&str, u16) = ("https", 443);
/// DXMT's repository, and Cuvee's own mirror of its CI builds, by owner
/// and name.
pub(crate) const DXMT: &str = "3Shain/dxmt";
pub(crate) const MIRROR: &str = "l7aromeo/dxmt-builds";
/// DXMT's CI workflow, by its file, whose runs build each commit.
const WORKFLOW: &str = "ci.yml";
/// Commit builds offered: the newest, and two to go back to.
const COMMITS: usize = 3;
/// Runs asked for in one page. More than [`COMMITS`], so runs the query
/// lets through but Cuvee does not want still leave three.
const RUNS_PAGE: usize = 10;
/// Releases asked for in one page: DXMT publishes a few a year, and the
/// mirror keeps a handful of runs.
const RELEASES_PAGE: usize = 30;
/// Tags asked for in one page, the most GitHub gives: DXMT tags its release
/// candidates beside the releases.
const TAGS_PAGE: usize = 100;
/// The largest answer read, 4 MiB. A page of runs, the largest, is about
/// 30 KiB per run.
pub(super) const ANSWER_LIMIT: u64 = 4_194_304;
/// Longest wait for any one read of an answer.
const STALL_TIMEOUT: Duration = Duration::from_secs(60);
/// The media type and API version GitHub documents for these calls.
const ACCEPT: &str = "application/vnd.github+json";
const API_VERSION: (&str, &str) = ("X-GitHub-Api-Version", "2022-11-28");
/// The headers GitHub states its request limit in: requests left, and
/// when the limit lifts, in seconds since the Unix epoch.
const RATE_REMAINING: &str = "x-ratelimit-remaining";
const RATE_RESET: &str = "x-ratelimit-reset";

/// A client for GitHub.
pub struct GithubClient {
    pub(crate) agent: Agent,
    api: String,
    pub(crate) web: String,
    /// Where a release download may go.
    pub(crate) release_hosts: Hosts,
    /// GitHub's answers and files as a sample disk holds them, read in
    /// place of the network; None for GitHub itself.
    pub(crate) answers: Option<Answers>,
}

impl Default for GithubClient {
    fn default() -> GithubClient {
        GithubClient::new()
    }
}

impl GithubClient {
    /// api.github.com and github.com over HTTPS, trusting the certificates
    /// macOS trusts.
    pub fn new() -> GithubClient {
        let (scheme, port) = HTTPS;
        GithubClient::at(
            API.into(),
            WEB.into(),
            Hosts {
                scheme,
                port: Some(port),
                names: RELEASE_HOSTS.map(str::to_owned).to_vec(),
            },
            STALL_TIMEOUT,
        )
    }

    /// A client for a plain-HTTP server on this Mac, standing in for
    /// GitHub, giving up on a read after `stall`. Built only for tests and
    /// with the `test-support` feature, so no release can be pointed
    /// elsewhere.
    #[cfg(any(test, feature = "test-support"))]
    pub fn local(port: u16, stall: Duration) -> GithubClient {
        let origin = format!("http://127.0.0.1:{port}");
        // Any port, so a test can stand a second server in for the host a
        // redirect names.
        let hosts = Hosts {
            scheme: "http",
            port: None,
            names: vec!["127.0.0.1".into()],
        };
        GithubClient::at(origin.clone(), origin, hosts, stall)
    }

    fn at(api: String, web: String, release_hosts: Hosts, stall: Duration) -> GithubClient {
        GithubClient {
            agent: net::agent(stall),
            api,
            web,
            release_hosts,
            answers: None,
        }
    }

    /// GitHub as the sample disk at `root` holds it: every answer and
    /// download is read from the disk, never the network. Refused unless
    /// this process runs confined to that disk.
    pub(crate) fn on_sample_disk(root: &Path) -> crate::error::Result<GithubClient> {
        Ok(GithubClient {
            answers: Some(Answers::of_sample_disk(root)?),
            ..GithubClient::new()
        })
    }

    /// DXMT's releases, each published one it does not offer with why,
    /// and the builds of its last commits on `main`
    /// whose CI run succeeded and which the mirror holds unchanged: each of
    /// the mirror's copies must have the SHA-256 DXMT's CI lists for it.
    /// A run on the mirror that DXMT does not list is not looked at.
    ///
    /// Which commit a release was made from changes only what is said of
    /// it, so the listing goes on without it when GitHub's tags cannot be
    /// read.
    pub fn list_dxmt_builds(&self) -> Result<DxmtBuilds, GithubError> {
        let (mut releases, withheld_releases) =
            self.read(&releases_path(DXMT), listing::releases)?;
        let runs = self.read(&runs_path(), |json| listing::runs(json, RUNS_PAGE))?;
        let mirrored = self.read(&releases_path(MIRROR), listing::mirror)?;
        let tags = self.read(&tags_path(), listing::tags).unwrap_or_default();
        listing::made_from(&mut releases, &tags, &runs);
        let mut commits = Vec::new();
        let mut withheld = Vec::new();
        let mut intel_only = Vec::new();
        for run in runs {
            if commits.len() == COMMITS {
                break;
            }
            let Some(copy) = mirrored.get(&run.id) else {
                continue;
            };
            let artifacts = self.read(&artifacts_path(run.id), listing::artifacts)?;
            match listing::commit_build(run, artifacts, copy) {
                Ok((build, no_arm)) => {
                    commits.push(build);
                    intel_only.extend(no_arm);
                }
                Err(build) => withheld.push(build),
            }
        }
        Ok(DxmtBuilds {
            releases,
            commits,
            withheld,
            intel_only,
            withheld_releases,
        })
    }

    /// GETs `path` from the API and reads the answer with `read`.
    fn read<T>(
        &self,
        path: &str,
        read: impl FnOnce(&[u8]) -> Result<T, String>,
    ) -> Result<T, GithubError> {
        if let Some(answers) = &self.answers {
            let body = answers.answer(path, ANSWER_LIMIT)?;
            let at = format!(
                "{}{}",
                super::disk::API_HOST,
                path.split('?').next().unwrap_or_default()
            );
            return read(&body).map_err(|why| GithubError::UnexpectedAnswer { at, why });
        }
        let uri: Uri =
            format!("{}{path}", self.api)
                .parse()
                .map_err(|_| GithubError::UnexpectedAnswer {
                    at: path.to_owned(),
                    why: "the address cannot be read".into(),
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
        if !response.status().is_success() {
            return Err(refusal(&response, at));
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

/// The API's list of `repository`'s releases.
pub(crate) fn releases_path(repository: &str) -> String {
    format!("/repos/{repository}/releases?per_page={RELEASES_PAGE}")
}

/// The API's list of DXMT's tags, each with the commit it names.
pub(crate) fn tags_path() -> String {
    format!("/repos/{DXMT}/tags?per_page={TAGS_PAGE}")
}

/// The API's list of DXMT's CI runs that built a push to `main`.
pub(crate) fn runs_path() -> String {
    format!(
        "/repos/{DXMT}/actions/workflows/{WORKFLOW}/runs?branch=main&event=push&status=success&per_page={RUNS_PAGE}"
    )
}

/// The API's list of the artifacts of DXMT's CI run `run_id`.
pub(crate) fn artifacts_path(run_id: u64) -> String {
    format!("/repos/{DXMT}/actions/runs/{run_id}/artifacts?per_page=100")
}

/// The addresses a download may go to: a scheme, a port (any, for a test
/// server), and the exact host names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hosts {
    scheme: &'static str,
    port: Option<u16>,
    names: Vec<String>,
}

impl Hosts {
    pub(crate) fn allow(&self, uri: &Uri) -> bool {
        let default = match uri.scheme_str() {
            Some("https") => 443,
            _ => 80,
        };
        uri.scheme_str() == Some(self.scheme)
            && self
                .port
                .is_none_or(|port| uri.port_u16().unwrap_or(default) == port)
            && uri
                .host()
                .is_some_and(|host| self.names.iter().any(|name| name == host))
    }
}

/// Why GitHub's answer is not a success: its request limit, or the
/// status.
pub(crate) fn refusal(response: &Response<Body>, at: String) -> GithubError {
    let status = response.status();
    let header = |name: &str| {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    let spent = header(RATE_REMAINING).as_deref() == Some("0");
    if status == StatusCode::TOO_MANY_REQUESTS || (status == StatusCode::FORBIDDEN && spent) {
        GithubError::RateLimited {
            reset: header(RATE_RESET).and_then(|text| text.parse().ok()),
        }
    } else {
        GithubError::UnexpectedStatus {
            status: status.as_u16(),
            at,
        }
    }
}

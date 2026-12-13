//! The HTTP transport every client of the engine uses: TLS that agrees
//! keys with ML-KEM and trusts what macOS trusts ([`tls`]), redirects left
//! to the client so it can check every hop, and statuses returned as
//! answers rather than errors.

mod tls;

pub(crate) use tls::logging;

use crate::fsx::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ureq::middleware::MiddlewareNext;
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::{
    ChainedConnector, ConnectProxyConnector, Connector, TcpConnector,
};
use ureq::{Agent, Body, SendBody};

/// Time to connect, and to receive a response's head. The body of a large
/// download has no total limit; it can be cancelled instead.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);
/// Sent as `User-Agent`; GitHub refuses requests without one.
const USER_AGENT: &str = concat!("Cuvee/", env!("CARGO_PKG_VERSION"));
/// Bytes read between progress reports, 64 KiB.
pub(crate) const CHUNK: usize = 65_536;
/// The suffix of a download while it is incomplete.
const PART_SUFFIX: &str = ".part";

/// How far a download has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadProgress {
    pub received: u64,
    /// From `Content-Length`, when the server sends one.
    pub total: Option<u64>,
}

/// How a download ended, when nothing failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Download {
    /// The file is at the destination.
    Complete,
    /// Stopped by the progress callback; nothing was left behind.
    Cancelled,
}

/// A download in progress, removed unless it was renamed into place.
pub(crate) struct Part {
    pub(crate) path: PathBuf,
}

impl Part {
    pub(crate) fn new(to: &Path) -> Part {
        let mut path = to.as_os_str().to_owned();
        path.push(PART_SUFFIX);
        Part { path: path.into() }
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        // Absent after the rename; a failure to remove it has no one to
        // report to, and the next download replaces it.
        let _ = fs::remove_file(&self.path);
    }
}

/// How a connection reaches the server before TLS: through the proxy the
/// environment names, if any, else directly, as ureq's own default does.
type Socket = ChainedConnector<(), ConnectProxyConnector, TcpConnector>;

fn socket() -> Socket {
    ConnectProxyConnector::default().chain(TcpConnector::default())
}

/// An agent giving up on any one read after `stall`.
pub(crate) fn agent(stall: Duration) -> Agent {
    agent_with(tls::Handshake::new(socket()), CONNECT_TIMEOUT, stall)
}

/// An agent making its TLS connections with `handshake`, giving up on a
/// connection after `connect`, each handshake included, and on any one
/// read after `stall`.
fn agent_with(handshake: tls::Handshake<Socket>, connect: Duration, stall: Duration) -> Agent {
    let config = Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .user_agent(USER_AGENT)
        .timeout_connect(Some(connect))
        .timeout_recv_response(Some(RESPONSE_TIMEOUT))
        .timeout_per_read(Some(stall))
        .middleware(offline_on_a_sample_disk)
        .build();
    Agent::with_parts(config, handshake, DefaultResolver::default())
}

/// Sends `request` on, unless writes are kept in a sample disk: sample
/// mode reaches no network, so every request is refused before any
/// connection is made.
fn offline_on_a_sample_disk(
    request: ureq::http::Request<SendBody>,
    next: MiddlewareNext,
) -> Result<ureq::http::Response<Body>, ureq::Error> {
    match crate::fsx::confined_to() {
        None => next.handle(request),
        Some(root) => Err(ureq::Error::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!(
                "no network request is made while Cuvee runs on the sample disk {}",
                root.display()
            ),
        ))),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use crate::github::GithubClient;
    use crate::testing::{Server, answer, sample_tempdir};

    /// The made-up server's patience in these tests.
    const STALL: Duration = Duration::from_secs(2);

    fn listing_server() -> Server {
        Server::start(|_, _| answer(200, &[("Content-Type", "application/json")], b"[]"))
    }

    #[test]
    fn a_request_reaches_the_server_with_no_sample_disk() {
        let server = listing_server();
        let _ = GithubClient::local(server.port, STALL).list_dxmt_builds();
        assert!(!server.seen().is_empty());
    }

    #[test]
    fn no_request_leaves_while_a_sample_disk_is_named() {
        let disk = sample_tempdir();
        crate::fsx::confine_to(&disk.path().canonicalize().unwrap()).unwrap();
        let server = listing_server();
        let error = GithubClient::local(server.port, STALL)
            .list_dxmt_builds()
            .unwrap_err()
            .to_string();
        assert!(error.contains("no network request is made"), "{error}");
        assert!(server.seen().is_empty(), "the server was reached");
    }
}

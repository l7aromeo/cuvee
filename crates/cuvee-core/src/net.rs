//! The HTTP transport every client of the engine uses: macOS's own TLS and
//! trust store, redirects left to the client so it can check every hop,
//! and statuses returned as answers rather than errors.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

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

/// An agent giving up on any one read after `stall`.
pub(crate) fn agent(stall: Duration) -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    let config = Agent::config_builder()
        .tls_config(tls)
        .max_redirects(0)
        .http_status_as_error(false)
        .user_agent(USER_AGENT)
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_recv_response(Some(RESPONSE_TIMEOUT))
        .timeout_per_read(Some(stall))
        .build();
    Agent::new_with_config(config)
}

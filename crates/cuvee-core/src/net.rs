//! The HTTP transport every client of the engine uses: macOS's own TLS and
//! trust store, redirects left to the client so it can check every hop,
//! and statuses returned as answers rather than errors.

use std::time::Duration;

use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

/// Time to connect, and to receive a response's head. The body of a large
/// download has no total limit; it can be cancelled instead.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);
/// Sent as `User-Agent`; GitHub refuses requests without one.
const USER_AGENT: &str = concat!("Cuvee/", env!("CARGO_PKG_VERSION"));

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

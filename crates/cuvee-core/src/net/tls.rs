//! TLS for every connection the engine makes: rustls with the aws-lc-rs
//! provider, agreeing keys with the hybrid group X25519MLKEM768 (ML-KEM-768
//! with X25519) first, and trusting what macOS trusts through its own
//! verifier.
//!
//! The ML-KEM key share makes the ClientHello about 1 KB larger, too large
//! for one packet, and some firewalls and proxies drop a ClientHello split
//! across packets. So a handshake that fails on the way, rather than on
//! what the server proved, is made once more on a new connection without
//! ML-KEM, and the Log says so. A host that needed it is then connected
//! without ML-KEM from the start, so each later connection does not wait
//! for the first handshake to fail again.

use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt;
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex, PoisonError};

use rustls::client::WantsClientCert;
use rustls::crypto::{CryptoProvider, aws_lc_rs};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, ConfigBuilder, NamedGroup, StreamOwned};
use rustls_platform_verifier::Verifier;
use ureq::Error;
use ureq::unversioned::transport::{
    Buffers, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout, Transport,
    TransportAdapter,
};

/// The group a first handshake offers first, and a retry leaves out.
pub(crate) const POST_QUANTUM: NamedGroup = NamedGroup::X25519MLKEM768;

thread_local! {
    /// Lines for the Log from handshakes made on this thread while
    /// [`logging`] runs; `None` when nothing listens.
    static NOTES: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

/// Runs `work`, then hands `log` every line a handshake wrote for the Log
/// while it ran. ureq connects on the thread that sends the request, so
/// the lines are this work's own and no other thread's.
pub(crate) fn logging<R>(log: &dyn Fn(&str), work: impl FnOnce() -> R) -> R {
    let outer = NOTES.replace(Some(Vec::new()));
    let result = work();
    let lines = NOTES.replace(outer).unwrap_or_default();
    for line in &lines {
        log(line);
    }
    result
}

fn note(line: String) {
    NOTES.with_borrow_mut(|notes| {
        if let Some(notes) = notes {
            notes.push(line);
        }
    });
}

/// The words the Log gets when `host`'s first handshake failed with
/// `error` and a second one is made without ML-KEM.
pub(crate) fn retried(host: &str, error: &io::Error) -> String {
    format!(
        "{host}: the secure connection with post-quantum key exchange failed ({error}), so Cuvee connected again without it"
    )
}

/// The two client configurations: the one every connection starts with,
/// and the one a retry uses.
struct Configs {
    preferred: Arc<ClientConfig>,
    without_ml_kem: Arc<ClientConfig>,
}

impl Configs {
    fn new(
        verifier: &dyn Fn(Arc<CryptoProvider>) -> Result<Verifier, rustls::Error>,
    ) -> Result<Configs, rustls::Error> {
        let preferred = aws_lc_rs::default_provider();
        let mut without_ml_kem = preferred.clone();
        without_ml_kem
            .kx_groups
            .retain(|group| group.name() != POST_QUANTUM);
        Ok(Configs {
            preferred: config(preferred, verifier)?,
            without_ml_kem: config(without_ml_kem, verifier)?,
        })
    }
}

fn config(
    provider: CryptoProvider,
    verifier: &dyn Fn(Arc<CryptoProvider>) -> Result<Verifier, rustls::Error>,
) -> Result<Arc<ClientConfig>, rustls::Error> {
    let provider = Arc::new(provider);
    let builder: ConfigBuilder<ClientConfig, WantsClientCert> =
        ClientConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()?
            .dangerous()
            // The platform's verifier is the safe one: it asks macOS.
            .with_custom_certificate_verifier(Arc::new(verifier(provider)?));
    Ok(Arc::new(builder.with_no_client_auth()))
}

/// Wraps what `socket` connects in TLS when the URL asks for it.
pub(crate) struct Handshake<S> {
    socket: S,
    /// Kept as built: an error is each connection's answer.
    configs: Result<Configs, rustls::Error>,
    /// The hosts whose handshake succeeded only without ML-KEM, for as long
    /// as this connector lives.
    without_ml_kem: Mutex<HashSet<String>>,
}

impl<S> Handshake<S> {
    /// Trusting what macOS trusts.
    pub(crate) fn new(socket: S) -> Handshake<S> {
        Handshake {
            socket,
            configs: Configs::new(&Verifier::new),
            without_ml_kem: Mutex::default(),
        }
    }

    /// Trusting `root` as well as what macOS trusts, for local servers.
    #[cfg(test)]
    pub(crate) fn trusting_also(
        socket: S,
        root: rustls::pki_types::CertificateDer<'static>,
    ) -> Handshake<S> {
        Handshake {
            socket,
            configs: Configs::new(&|provider| {
                Verifier::new_with_extra_roots([root.clone()], provider)
            }),
            without_ml_kem: Mutex::default(),
        }
    }

    fn hosts_without_ml_kem(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        // The set is whole after any panic: each change is one insert.
        self.without_ml_kem
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl<S: fmt::Debug> fmt::Debug for Handshake<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Handshake")
            .field("socket", &self.socket)
            .finish_non_exhaustive()
    }
}

impl<S: Connector<()>> Connector<()> for Handshake<S> {
    type Out = Either<S::Out, Tls<S::Out>>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<()>,
    ) -> Result<Option<Self::Out>, Error> {
        let Some(socket) = self.socket.connect(details, chained)? else {
            return Ok(None);
        };
        if !details.needs_tls() || socket.is_tls() {
            return Ok(Some(Either::A(socket)));
        }
        let configs = self
            .configs
            .as_ref()
            .map_err(|e| Error::Io(io::Error::other(e.clone())))?;
        let host = details
            .uri
            .host()
            .ok_or(Error::HostNotFound)?
            .trim_start_matches('[')
            .trim_end_matches(']');
        let name = ServerName::try_from(host.to_owned())
            .map_err(|e| Error::Io(io::Error::new(io::ErrorKind::InvalidInput, e)))?;
        let known = self.hosts_without_ml_kem().contains(host);
        let first = if known {
            &configs.without_ml_kem
        } else {
            &configs.preferred
        };
        match handshake(socket, first, &name, details) {
            Ok(tls) => Ok(Some(Either::B(tls))),
            Err(error) if !known && worth_retrying(&error) => {
                note(retried(host, &error));
                // A new connection, with all the time the first one had.
                let again = ConnectionDetails {
                    now: (details.current_time)(),
                    addrs: details.addrs.clone(),
                    current_time: details.current_time.clone(),
                    run_connector: details.run_connector.clone(),
                    register_shutdown: details.register_shutdown.clone(),
                    ..*details
                };
                let Some(socket) = self.socket.connect(&again, None)? else {
                    return Ok(None);
                };
                let tls = handshake(socket, &configs.without_ml_kem, &name, &again)?;
                self.hosts_without_ml_kem().insert(host.to_owned());
                Ok(Some(Either::B(tls)))
            }
            Err(error) => Err(Error::from(error)),
        }
    }
}

fn handshake<T: Transport>(
    socket: T,
    config: &Arc<ClientConfig>,
    name: &ServerName<'static>,
    details: &ConnectionDetails,
) -> io::Result<Tls<T>> {
    let mut conn = ClientConnection::new(config.clone(), name.clone()).map_err(io::Error::other)?;
    let mut sock = TransportAdapter::new(socket, details.current_time.clone());
    sock.set_timeout(details.timeout);
    conn.complete_io(&mut sock)?;
    Ok(Tls {
        buffers: LazyBuffers::new(
            details.config.input_buffer_size(),
            details.config.output_buffer_size(),
        ),
        stream: StreamOwned::new(conn, sock),
    })
}

/// Whether a handshake that failed with `error` may succeed without ML-KEM:
/// it was cut off, timed out or refused by an alert, as something that
/// drops a large ClientHello does. A failure rustls found itself, such as a
/// certificate macOS does not trust, would fail again the same way.
fn worth_retrying(error: &io::Error) -> bool {
    match error
        .get_ref()
        .and_then(|e| e.downcast_ref::<rustls::Error>())
    {
        Some(rustls::Error::AlertReceived(_)) | None => true,
        Some(_) => false,
    }
}

/// A connection after its handshake.
pub(crate) struct Tls<T: Transport> {
    buffers: LazyBuffers,
    stream: StreamOwned<ClientConnection, TransportAdapter<T>>,
}

impl<T: Transport> Transport for Tls<T> {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), Error> {
        self.stream.get_mut().set_timeout(timeout);
        let output = &self.buffers.output()[..amount];
        self.stream.write_all(output)?;
        Ok(())
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, Error> {
        self.stream.get_mut().set_timeout(timeout);
        let input = self.buffers.input_append_buf();
        let amount = self.stream.read(input)?;
        self.buffers.input_appended(amount);
        Ok(amount > 0)
    }

    fn is_open(&mut self) -> bool {
        self.stream.get_mut().get_mut().is_open()
    }

    fn is_tls(&self) -> bool {
        true
    }
}

impl<T: Transport> fmt::Debug for Tls<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tls")
            .field("socket", &self.stream.sock.inner())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use rcgen::{
    BasicConstraints, CertificateParams, CertifiedIssuer, DnType, ExtendedKeyUsagePurpose, IsCa,
    Issuer, KeyPair, KeyUsagePurpose, SanType,
};
use rustls::crypto::aws_lc_rs;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::server::Acceptor;
use rustls::{NamedGroup, ServerConfig, ServerConnection, StreamOwned};
use time::OffsetDateTime;

use super::{Handshake, POST_QUANTUM, logging};
use crate::net::{agent_with, socket};

/// Patience for a connection, handshake included, in these tests: long
/// enough for a handshake on this Mac, short enough that a server ignoring
/// one does not hold the test up.
const CONNECT: Duration = Duration::from_secs(2);
/// Patience for any one read once connected.
const STALL: Duration = Duration::from_secs(5);
/// What every request gets back.
const BODY: &str = "ok";
/// A fatal TLS alert, handshake_failure (40), in a TLS 1.2 record: how a
/// server or a box on the way refuses a ClientHello.
const HANDSHAKE_FAILURE: [u8; 7] = [0x15, 0x03, 0x03, 0x00, 0x02, 0x02, 0x28];
/// Bytes of the chunked body sent first: the chunk's size, without the
/// line end that completes it.
const CHUNKED_FIRST_PART: usize = 1;
/// How long the server waits between parts of an answer, or the client
/// between requests: long enough for the part before to arrive alone.
const PAUSE: Duration = Duration::from_millis(200);
/// Names a folder holding a root the System keychain trusts, as
/// [`ROOT_CERTIFICATE`] and [`ROOT_KEY`]. CI's Check job makes and trusts
/// one; on a Mac someone uses it stays unset, since trusting a root there
/// would change that Mac.
const SYSTEM_TRUSTED_ROOT: &str = "CUVEE_SYSTEM_TRUSTED_ROOT";
/// The root's certificate and its key, PEM, in that folder.
const ROOT_CERTIFICATE: &str = "root.pem";
const ROOT_KEY: &str = "root.key";
/// How long the made-up certificates stay valid: macOS refuses a TLS
/// certificate valid for longer than 825 days.
const VALIDITY: time::Duration = time::Duration::days(30);

/// A root and a server certificate it issued for 127.0.0.1.
struct Chain {
    root: CertificateDer<'static>,
    leaf: CertificateDer<'static>,
    key: PrivatePkcs8KeyDer<'static>,
}

/// A made-up root and a certificate it issued.
fn chain() -> Chain {
    let now = OffsetDateTime::now_utc();
    let mut root = CertificateParams::default();
    root.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    root.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    root.distinguished_name
        .push(DnType::CommonName, "Made-up root for Cuvee's tests");
    root.not_before = now - time::Duration::DAY;
    root.not_after = now + VALIDITY;
    let root = CertifiedIssuer::self_signed(root, KeyPair::generate().unwrap()).unwrap();
    issued_by(root.der().clone(), &root)
}

/// The root CI made in `dir` and the System keychain trusts, and a
/// certificate it issued.
fn chain_from(dir: &Path) -> Chain {
    let pem = std::fs::read_to_string(dir.join(ROOT_CERTIFICATE)).unwrap();
    let key = KeyPair::from_pem(&std::fs::read_to_string(dir.join(ROOT_KEY)).unwrap()).unwrap();
    let root = CertificateDer::from_pem_slice(pem.as_bytes()).unwrap();
    issued_by(root, &Issuer::from_ca_cert_pem(&pem, key).unwrap())
}

/// `root` and a certificate for 127.0.0.1 that `issuer`, its key, signed.
fn issued_by(root: CertificateDer<'static>, issuer: &Issuer<'_, KeyPair>) -> Chain {
    let now = OffsetDateTime::now_utc();
    let key = KeyPair::generate().unwrap();
    let mut leaf = CertificateParams::default();
    leaf.subject_alt_names = vec![SanType::IpAddress(Ipv4Addr::LOCALHOST.into())];
    leaf.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    leaf.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    leaf.not_before = now - time::Duration::DAY;
    leaf.not_after = now + VALIDITY;
    let leaf = leaf.signed_by(&key, issuer).unwrap();
    Chain {
        root,
        leaf: leaf.der().clone(),
        key: PrivatePkcs8KeyDer::from(key.serialize_der()),
    }
}

/// What a server, or a box on the way, does with a ClientHello offering
/// ML-KEM.
#[derive(Debug, Clone, Copy)]
enum OnMlKem {
    Answer,
    /// Closes the connection.
    Cut,
    /// Says nothing until the client gives up.
    Ignore,
    /// Sends a handshake_failure alert.
    Refuse,
}

/// How the server answers each request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    /// With [`BODY`], keeping the connection for the next request.
    KeepAlive,
    /// With [`BODY`], saying it closes the connection, and closing it.
    Close,
    /// With [`BODY`], then closing the connection without saying so.
    Vanish,
    /// With [`BODY`] chunked, the head and two parts of the body sent apart,
    /// the first ending inside the chunk's size line, so nothing can be read
    /// from it alone.
    ChunkedInTwo,
    /// With the first line of a response, then closing the connection as
    /// TLS does, with close_notify.
    CutHead,
}

/// A TLS server on this Mac answering every request with [`BODY`].
struct TlsServer {
    port: u16,
    /// The groups each ClientHello offered, one per connection.
    hellos: Arc<Mutex<Vec<Vec<NamedGroup>>>>,
    /// The group each completed handshake agreed.
    agreed: Arc<Mutex<Vec<NamedGroup>>>,
}

impl TlsServer {
    fn start(groups: &[NamedGroup], on_ml_kem: OnMlKem, chain: &Chain) -> TlsServer {
        TlsServer::start_with(groups, on_ml_kem, Answer::KeepAlive, chain)
    }

    fn start_with(
        groups: &[NamedGroup],
        on_ml_kem: OnMlKem,
        how: Answer,
        chain: &Chain,
    ) -> TlsServer {
        let mut provider = aws_lc_rs::default_provider();
        provider
            .kx_groups
            .retain(|group| groups.contains(&group.name()));
        let config = ServerConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![chain.leaf.clone()],
                PrivateKeyDer::Pkcs8(chain.key.clone_key()),
            )
            .unwrap();
        let config = Arc::new(config);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let hellos = Arc::new(Mutex::new(Vec::new()));
        let agreed = Arc::new(Mutex::new(Vec::new()));
        let (seen, done) = (hellos.clone(), agreed.clone());
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (config, seen, done) = (config.clone(), seen.clone(), done.clone());
                thread::spawn(move || serve(stream, &config, on_ml_kem, how, &seen, &done));
            }
        });
        TlsServer {
            port,
            hellos,
            agreed,
        }
    }

    fn url(&self) -> String {
        format!("https://127.0.0.1:{}/", self.port)
    }

    fn hellos(&self) -> Vec<Vec<NamedGroup>> {
        self.hellos.lock().unwrap().clone()
    }

    fn agreed(&self) -> Vec<NamedGroup> {
        self.agreed.lock().unwrap().clone()
    }
}

fn serve(
    mut stream: TcpStream,
    config: &Arc<ServerConfig>,
    on_ml_kem: OnMlKem,
    how: Answer,
    hellos: &Mutex<Vec<Vec<NamedGroup>>>,
    agreed: &Mutex<Vec<NamedGroup>>,
) {
    let mut acceptor = Acceptor::default();
    let accepted = loop {
        if !matches!(acceptor.read_tls(&mut stream), Ok(read) if read > 0) {
            return;
        }
        match acceptor.accept() {
            Ok(Some(accepted)) => break accepted,
            Ok(None) => {}
            Err(_) => return,
        }
    };
    let offered = accepted
        .client_hello()
        .named_groups()
        .unwrap_or_default()
        .to_vec();
    let offers_ml_kem = offered.contains(&POST_QUANTUM);
    hellos.lock().unwrap().push(offered);
    if offers_ml_kem {
        match on_ml_kem {
            OnMlKem::Answer => {}
            OnMlKem::Cut => return,
            OnMlKem::Ignore => {
                let _ = stream.read(&mut [0; 1]);
                return;
            }
            OnMlKem::Refuse => {
                let _ = stream.write_all(&HANDSHAKE_FAILURE);
                return;
            }
        }
    }
    let Ok(conn) = accepted.into_connection(config.clone()) else {
        return;
    };
    answer(StreamOwned::new(conn, stream), how, agreed);
}

/// Answers each request on the connection until the client closes it.
fn answer(
    tls: StreamOwned<ServerConnection, TcpStream>,
    how: Answer,
    agreed: &Mutex<Vec<NamedGroup>>,
) {
    let mut reader = BufReader::new(tls);
    let mut recorded = false;
    loop {
        let mut line = String::new();
        loop {
            line.clear();
            if !matches!(reader.read_line(&mut line), Ok(read) if read > 0) {
                return;
            }
            if line == "\r\n" {
                break;
            }
        }
        let tls = reader.get_mut();
        if !recorded {
            if let Some(group) = tls.conn.negotiated_key_exchange_group() {
                agreed.lock().unwrap().push(group.name());
            }
            recorded = true;
        }
        let sent = match how {
            Answer::KeepAlive | Answer::Close | Answer::Vanish => {
                let close = if how == Answer::Close {
                    "Connection: close\r\n"
                } else {
                    ""
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\n{close}Content-Length: {}\r\n\r\n{BODY}",
                    BODY.len()
                );
                tls.write_all(response.as_bytes())
            }
            Answer::ChunkedInTwo => {
                let head = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n";
                let body = format!("{:x}\r\n{BODY}\r\n0\r\n\r\n", BODY.len());
                let (first, rest) = body.split_at(CHUNKED_FIRST_PART);
                // Each part alone: a part arriving with the one before is
                // read from what is already buffered, without waiting.
                [head, first, rest].iter().try_for_each(|part| {
                    tls.write_all(part.as_bytes())?;
                    tls.flush()?;
                    thread::sleep(PAUSE);
                    Ok(())
                })
            }
            Answer::CutHead => {
                let _ = tls.write_all(b"HTTP/1.1 200 OK\r\n");
                tls.conn.send_close_notify();
                let _ = tls.flush();
                return;
            }
        };
        if sent.is_err() || matches!(how, Answer::Close | Answer::Vanish) {
            return;
        }
    }
}

/// A client trusting `chain`'s root as well as what macOS trusts.
fn client(chain: &Chain) -> ureq::Agent {
    agent_with(
        Handshake::trusting_also(socket(), chain.root.clone()),
        CONNECT,
        STALL,
    )
}

/// The body `url` answers with, and the lines written for the Log.
fn fetch(agent: &ureq::Agent, url: &str) -> (Result<String, ureq::Error>, Vec<String>) {
    let lines = RefCell::new(Vec::new());
    let body = logging(&|line| lines.borrow_mut().push(line.to_owned()), || {
        agent.get(url).call()?.body_mut().read_to_string()
    });
    (body, lines.into_inner())
}

fn assert_retried(lines: &[String]) {
    let [line] = lines else {
        panic!("one line for the Log, not {lines:?}");
    };
    assert!(
        line.starts_with(
            "127.0.0.1: the secure connection with post-quantum key exchange failed ("
        ) && line.ends_with("), so Cuvee connected again without it"),
        "{line}"
    );
}

#[test]
fn a_server_offering_ml_kem_agrees_it() {
    let chain = chain();
    let groups = [NamedGroup::X25519, POST_QUANTUM];
    let server = TlsServer::start(&groups, OnMlKem::Answer, &chain);
    let (body, lines) = fetch(&client(&chain), &server.url());
    assert_eq!(body.unwrap(), BODY);
    assert_eq!(server.agreed(), [POST_QUANTUM]);
    let hellos = server.hellos();
    assert_eq!(hellos.len(), 1, "{hellos:?}");
    assert_eq!(hellos[0].first(), Some(&POST_QUANTUM), "offered first");
    assert!(lines.is_empty(), "{lines:?}");
}

#[test]
fn a_server_offering_only_x25519_agrees_x25519() {
    let chain = chain();
    let server = TlsServer::start(&[NamedGroup::X25519], OnMlKem::Answer, &chain);
    let (body, lines) = fetch(&client(&chain), &server.url());
    assert_eq!(body.unwrap(), BODY);
    assert_eq!(server.agreed(), [NamedGroup::X25519]);
    assert_eq!(server.hellos().len(), 1, "no retry");
    assert!(lines.is_empty(), "{lines:?}");
}

#[test]
fn a_handshake_cut_off_is_made_again_without_ml_kem_and_logged() {
    let chain = chain();
    let server = TlsServer::start(&[NamedGroup::X25519], OnMlKem::Cut, &chain);
    let (body, lines) = fetch(&client(&chain), &server.url());
    assert_eq!(body.unwrap(), BODY);
    let hellos = server.hellos();
    assert_eq!(hellos.len(), 2, "{hellos:?}");
    assert!(hellos[0].contains(&POST_QUANTUM), "{hellos:?}");
    assert!(!hellos[1].contains(&POST_QUANTUM), "{hellos:?}");
    assert_eq!(server.agreed(), [NamedGroup::X25519]);
    assert_retried(&lines);
}

#[test]
fn a_handshake_left_unanswered_is_made_again_without_ml_kem() {
    let chain = chain();
    let server = TlsServer::start(&[NamedGroup::X25519], OnMlKem::Ignore, &chain);
    let (body, lines) = fetch(&client(&chain), &server.url());
    assert_eq!(body.unwrap(), BODY);
    assert_eq!(server.hellos().len(), 2);
    assert_eq!(server.agreed(), [NamedGroup::X25519]);
    assert_retried(&lines);
}

#[test]
fn a_handshake_refused_by_an_alert_is_made_again_without_ml_kem() {
    let chain = chain();
    let server = TlsServer::start(&[NamedGroup::X25519], OnMlKem::Refuse, &chain);
    let (body, lines) = fetch(&client(&chain), &server.url());
    assert_eq!(body.unwrap(), BODY);
    assert_eq!(server.hellos().len(), 2);
    assert_eq!(server.agreed(), [NamedGroup::X25519]);
    assert_retried(&lines);
}

#[test]
fn a_retry_that_fails_too_fails_the_request_after_two_handshakes() {
    let chain = chain();
    // Has no group the retry offers, so it is refused as well.
    let server = TlsServer::start(&[POST_QUANTUM], OnMlKem::Cut, &chain);
    let (body, lines) = fetch(&client(&chain), &server.url());
    assert!(body.is_err(), "{body:?}");
    assert_eq!(server.hellos().len(), 2);
    assert!(server.agreed().is_empty());
    assert_retried(&lines);
}

#[test]
fn a_certificate_macos_does_not_trust_is_refused_without_a_retry() {
    let chain = chain();
    let server = TlsServer::start(&[POST_QUANTUM], OnMlKem::Answer, &chain);
    // Only macOS's trust: the made-up root is in no Keychain.
    let agent = agent_with(Handshake::new(socket()), CONNECT, STALL);
    let (body, lines) = fetch(&agent, &server.url());
    let error = body.unwrap_err().to_string();
    assert!(error.contains("certificate"), "{error}");
    assert_eq!(server.hellos().len(), 1, "no retry");
    assert!(lines.is_empty(), "{lines:?}");
}

#[test]
fn one_connection_serves_requests_one_after_another() {
    let chain = chain();
    let server = TlsServer::start(&[POST_QUANTUM], OnMlKem::Answer, &chain);
    let agent = client(&chain);
    for _ in 0..2 {
        assert_eq!(fetch(&agent, &server.url()).0.unwrap(), BODY);
    }
    assert_eq!(server.hellos().len(), 1, "the connection was kept");
}

#[test]
fn a_host_that_needed_the_retry_is_connected_without_ml_kem_from_then_on() {
    let chain = chain();
    let groups = [NamedGroup::X25519];
    let server = TlsServer::start_with(&groups, OnMlKem::Cut, Answer::Close, &chain);
    let agent = client(&chain);
    let (body, first) = fetch(&agent, &server.url());
    assert_eq!(body.unwrap(), BODY);
    assert_retried(&first);
    let (body, second) = fetch(&agent, &server.url());
    assert_eq!(body.unwrap(), BODY);
    assert!(second.is_empty(), "{second:?}");
    let hellos = server.hellos();
    assert_eq!(hellos.len(), 3, "{hellos:?}");
    assert!(!hellos[2].contains(&POST_QUANTUM), "{hellos:?}");
}

#[test]
fn a_kept_connection_the_server_has_closed_is_not_used_again() {
    let chain = chain();
    let server = TlsServer::start_with(&[POST_QUANTUM], OnMlKem::Answer, Answer::Vanish, &chain);
    let agent = client(&chain);
    assert_eq!(fetch(&agent, &server.url()).0.unwrap(), BODY);
    thread::sleep(PAUSE);
    assert_eq!(fetch(&agent, &server.url()).0.unwrap(), BODY);
    assert_eq!(server.hellos().len(), 2, "a new connection");
}

#[test]
fn a_body_arriving_in_parts_too_short_to_read_is_read_whole() {
    let chain = chain();
    let server = TlsServer::start_with(
        &[POST_QUANTUM],
        OnMlKem::Answer,
        Answer::ChunkedInTwo,
        &chain,
    );
    assert_eq!(fetch(&client(&chain), &server.url()).0.unwrap(), BODY);
}

#[test]
fn a_response_closed_in_its_head_fails_as_cut_off() {
    let chain = chain();
    let server = TlsServer::start_with(&[POST_QUANTUM], OnMlKem::Answer, Answer::CutHead, &chain);
    let error = fetch(&client(&chain), &server.url()).0.unwrap_err();
    assert!(
        matches!(&error, ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::UnexpectedEof),
        "{error:?}"
    );
}

#[test]
fn a_root_only_macos_trust_supplies_is_trusted() {
    let Some(dir) = std::env::var_os(SYSTEM_TRUSTED_ROOT) else {
        eprintln!(
            "SKIPPED a_root_only_macos_trust_supplies_is_trusted: {SYSTEM_TRUSTED_ROOT} is not set (CI sets it)"
        );
        return;
    };
    let chain = chain_from(Path::new(&dir));
    let server = TlsServer::start(&[POST_QUANTUM], OnMlKem::Answer, &chain);
    // The production verifier, given no root: only macOS's trust has it.
    let agent = agent_with(Handshake::new(socket()), CONNECT, STALL);
    let (body, lines) = fetch(&agent, &server.url());
    assert_eq!(body.unwrap(), BODY);
    assert_eq!(server.agreed(), [POST_QUANTUM]);
    assert!(lines.is_empty(), "{lines:?}");
}

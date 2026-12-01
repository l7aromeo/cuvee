//! Talking to developer.apple.com: the downloads listing and the download
//! of a disk image, with the session cookies the app hands in.
//!
//! Redirects are followed here, not by ureq, so that every cookie Apple sets
//! goes on to the next hop, as curl's cookie engine does for the scripts:
//! the download endpoint sets `ADCDownloadAuth` and redirects to the CDN,
//! which serves the image only when that cookie comes back. Only HTTPS
//! addresses under apple.com are followed.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ureq::http::header::{CONTENT_LENGTH, CONTENT_TYPE, COOKIE, LOCATION, SET_COOKIE};
use ureq::http::{Response, StatusCode, Uri};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, Body};

use super::listing::is_disk_image_path;
use super::{AppleCookies, AppleError, GptkRelease, ListingError, gptk_releases};

/// Apple's developer site, where the listing and the download start.
const ORIGIN: &str = "https://developer.apple.com";
/// Every host the listing and download may lead to is this or under it.
const TRUSTED_DOMAIN: &str = "apple.com";
/// The scheme and port every hop must use outside tests.
const HTTPS: (&str, u16) = ("https", 443);
/// The listing endpoint, as spaceship and `gptk-apple-login` call it.
const LISTING_PATH: &str = "/services-account/QH65B2/downloadws/listDownloads.action";
/// The download endpoint. `remotePath` follows unencoded, as the scripts
/// send it.
const DOWNLOAD_PATH: &str = "/services-account/download?path=";
/// Where the CDN sends a request without a valid `ADCDownloadAuth`.
const UNAUTHORIZED_PATH: &str = "/unauthorized";
/// Redirects followed before giving up. A download takes two hops.
const MAX_REDIRECTS: u32 = 5;
/// The largest listing read, 10 MiB. Apple's lists every download of an
/// account, a few hundred entries of a few hundred bytes each.
const LISTING_LIMIT: u64 = 10_485_760;
/// Time to connect, and to receive a response's head. The body of a large
/// download has no total limit; it can be cancelled instead.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);
/// Longest wait for any one read from the connection. A stalled body fails
/// after it, since a cancel is only seen between reads.
const STALL_TIMEOUT: Duration = Duration::from_secs(60);
/// Bytes read between progress reports, 64 KiB.
const CHUNK: usize = 65_536;
/// A UDIF disk image ends in a 512-byte trailer starting with `koly`.
const UDIF_TRAILER: u64 = 512;
const UDIF_MAGIC: &[u8; 4] = b"koly";
/// The suffix of a download while it is incomplete.
const PART_SUFFIX: &str = ".part";
/// Sent as `User-Agent`.
const USER_AGENT: &str = concat!("Cuvee/", env!("CARGO_PKG_VERSION"));

/// How far a download has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadProgress {
    pub received: u64,
    /// From `Content-Length`, when Apple sends one.
    pub total: Option<u64>,
}

/// How a download ended, when nothing failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Download {
    /// The disk image is at the destination.
    Complete,
    /// Stopped by the progress callback; nothing was left behind.
    Cancelled,
}

/// The addresses a hop may go to: a scheme, a port, and a domain the host
/// must be or be under.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Trust {
    scheme: &'static str,
    port: u16,
    domain: String,
}

impl Trust {
    fn allows(&self, uri: &Uri) -> bool {
        let Some(host) = uri.host() else {
            return false;
        };
        let under = host
            .strip_suffix(self.domain.as_str())
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'));
        uri.scheme_str() == Some(self.scheme)
            && uri.port_u16().unwrap_or(self.port) == self.port
            && under
    }
}

/// A client for Apple's developer site.
pub struct AppleClient {
    agent: Agent,
    origin: String,
    trust: Trust,
    /// Seconds since the Unix epoch, for cookie expiry; tests pin it.
    clock: fn() -> i64,
}

impl Default for AppleClient {
    fn default() -> AppleClient {
        AppleClient::new()
    }
}

impl AppleClient {
    /// developer.apple.com over HTTPS, trusting the certificates macOS
    /// trusts.
    pub fn new() -> AppleClient {
        let (scheme, port) = HTTPS;
        AppleClient::at(
            ORIGIN.into(),
            Trust {
                scheme,
                port,
                domain: TRUSTED_DOMAIN.into(),
            },
            STALL_TIMEOUT,
        )
    }

    /// A client for a plain-HTTP server on this Mac, standing in for Apple,
    /// giving up on a read after `stall`. Built only for tests and with the
    /// `test-support` feature, so no release can be pointed elsewhere.
    #[cfg(any(test, feature = "test-support"))]
    pub fn local(port: u16, stall: Duration) -> AppleClient {
        AppleClient::at(
            format!("http://127.0.0.1:{port}"),
            Trust {
                scheme: "http",
                port,
                domain: "127.0.0.1".into(),
            },
            stall,
        )
    }

    fn at(origin: String, trust: Trust, stall: Duration) -> AppleClient {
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
        AppleClient {
            agent: Agent::new_with_config(config),
            origin,
            trust,
            clock: now,
        }
    }

    /// The same client reading the time from `clock`.
    #[cfg(test)]
    pub(crate) fn with_clock(mut self, clock: fn() -> i64) -> AppleClient {
        self.clock = clock;
        self
    }

    /// Apple's GPTK releases, newest first. `cookies` are left as Apple
    /// left them, renewed, added or removed, whether the call succeeds or
    /// not, for the app to keep.
    pub fn list_releases(
        &self,
        cookies: &mut AppleCookies,
    ) -> Result<Vec<GptkRelease>, AppleError> {
        // The origin is a constant, or a local server's in tests.
        let uri = format!("{}{LISTING_PATH}", self.origin)
            .parse()
            .map_err(|_| AppleError::UnreadableRedirect {
                at: self.origin.clone(),
            })?;
        let (mut response, at) = self.follow(Method::Post, uri, cookies)?;
        expect_success(&response, &at)?;
        let body = response
            .body_mut()
            .with_config()
            .limit(LISTING_LIMIT)
            .read_to_vec()
            .map_err(|error| match error {
                ureq::Error::BodyExceedsLimit(_) => AppleError::ListingTooLarge {
                    limit: LISTING_LIMIT,
                },
                other => network(&at, &other),
            })?;
        gptk_releases(&body).map_err(AppleError::from)
    }

    /// Downloads `release`'s disk image to `to`, through `to` + `.part`
    /// renamed once complete and checked to be a disk image. `progress` is
    /// called after every chunk and stops the download by breaking; nothing
    /// is left behind then or on any failure. `cookies` are left as Apple
    /// left them, as for [`AppleClient::list_releases`].
    pub fn download(
        &self,
        cookies: &mut AppleCookies,
        release: &GptkRelease,
        to: &Path,
        progress: &mut dyn FnMut(DownloadProgress) -> ControlFlow<()>,
    ) -> Result<Download, AppleError> {
        let uri = Some(&release.remote_path)
            .filter(|path| is_disk_image_path(path))
            .and_then(|path| format!("{}{DOWNLOAD_PATH}{path}", self.origin).parse().ok())
            .ok_or_else(|| {
                AppleError::UnexpectedListing(ListingError::UnexpectedPath {
                    name: release.name.clone(),
                    path: release.remote_path.clone(),
                })
            })?;
        let (response, at) = self.follow(Method::Get, uri, cookies)?;
        expect_success(&response, &at)?;
        let is_html = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|kind| {
                kind.trim_start()
                    .to_ascii_lowercase()
                    .starts_with("text/html")
            });
        if is_html {
            return Err(AppleError::SignInNeeded);
        }
        let total = response
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|text| text.parse().ok());

        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(io_at(parent))?;
        }
        let part = Part::new(to);
        let mut file = File::create(&part.path).map_err(io_at(&part.path))?;
        let mut body = response.into_body().into_reader();
        let mut buffer = vec![0; CHUNK];
        let mut received = 0;
        loop {
            let read = body
                .read(&mut buffer)
                .map_err(|error| AppleError::Network {
                    at: at.clone(),
                    why: error.to_string(),
                })?;
            if read == 0 {
                break;
            }
            file.write_all(&buffer[..read]).map_err(io_at(&part.path))?;
            received += read as u64;
            if progress(DownloadProgress { received, total }).is_break() {
                return Ok(Download::Cancelled);
            }
        }
        drop(file);
        if !is_udif(&part.path).map_err(io_at(&part.path))? {
            return Err(AppleError::NotADiskImage { at });
        }
        fs::rename(&part.path, to).map_err(io_at(to))?;
        Ok(Download::Complete)
    }

    /// Requests `uri` and follows its redirects, taking in every cookie set
    /// on the way. Returns the first answer that is not a redirect, and the
    /// host and path it came from.
    fn follow(
        &self,
        mut method: Method,
        mut uri: Uri,
        cookies: &mut AppleCookies,
    ) -> Result<(Response<Body>, String), AppleError> {
        for _ in 0..=MAX_REDIRECTS {
            let at = place(&uri);
            if !self.trust.allows(&uri) {
                return Err(AppleError::UntrustedRedirect { at });
            }
            let response = method
                .send(&self.agent, &uri, cookies.header((self.clock)()))
                .map_err(|error| network(&at, &error))?;
            for value in response.headers().get_all(SET_COOKIE) {
                value
                    .to_str()
                    .ok()
                    .and_then(|text| {
                        let host = uri.host().unwrap_or_default();
                        cookies.absorb(text, host, (self.clock)()).ok()
                    })
                    .ok_or_else(|| AppleError::UnreadableCookie { at: at.clone() })?;
            }
            let status = response.status();
            if !status.is_redirection() {
                return Ok((response, at));
            }
            uri = response
                .headers()
                .get(LOCATION)
                .and_then(|value| value.to_str().ok())
                .and_then(|location| resolve(&uri, location))
                .ok_or(AppleError::UnreadableRedirect { at })?;
            if uri.path().starts_with(UNAUTHORIZED_PATH) {
                return Err(AppleError::SignInNeeded);
            }
            if status != StatusCode::TEMPORARY_REDIRECT && status != StatusCode::PERMANENT_REDIRECT
            {
                method = Method::Get;
            }
        }
        Err(AppleError::TooManyRedirects {
            max: MAX_REDIRECTS,
            at: place(&uri),
        })
    }
}

/// The two requests Apple's endpoints take. A redirect other than 307 or
/// 308 turns a POST into a GET, as curl and browsers do.
#[derive(Debug, Clone, Copy)]
enum Method {
    Get,
    Post,
}

impl Method {
    fn send(
        self,
        agent: &Agent,
        uri: &Uri,
        cookie: Option<String>,
    ) -> Result<Response<Body>, ureq::Error> {
        match self {
            Method::Get => {
                let request = agent.get(uri.clone());
                match cookie {
                    Some(cookie) => request.header(COOKIE, cookie).call(),
                    None => request.call(),
                }
            }
            Method::Post => {
                let request = agent.post(uri.clone());
                match cookie {
                    Some(cookie) => request.header(COOKIE, cookie).send_empty(),
                    None => request.send_empty(),
                }
            }
        }
    }
}

/// A download in progress, removed unless it was renamed into place.
struct Part {
    path: PathBuf,
}

impl Part {
    fn new(to: &Path) -> Part {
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

/// `Location` as an absolute address: whole, or a path on the same origin.
fn resolve(from: &Uri, location: &str) -> Option<Uri> {
    if location.starts_with('/') && !location.starts_with("//") {
        let scheme = from.scheme_str()?;
        let authority = from.authority()?;
        format!("{scheme}://{authority}{location}").parse().ok()
    } else {
        let uri: Uri = location.parse().ok()?;
        let whole = uri.scheme().is_some() && uri.host().is_some();
        whole.then_some(uri)
    }
}

/// Host and path, for messages: no port, no query, which holds the path
/// of the file asked for and could hold anything a redirect puts there.
fn place(uri: &Uri) -> String {
    format!("{}{}", uri.host().unwrap_or_default(), uri.path())
}

fn expect_success(response: &Response<Body>, at: &str) -> Result<(), AppleError> {
    if response.status().is_success() {
        Ok(())
    } else {
        Err(AppleError::UnexpectedStatus {
            status: response.status().as_u16(),
            at: at.to_owned(),
        })
    }
}

fn network(at: &str, error: &ureq::Error) -> AppleError {
    AppleError::Network {
        at: at.to_owned(),
        why: error.to_string(),
    }
}

fn io_at(path: &Path) -> impl FnOnce(std::io::Error) -> AppleError + '_ {
    move |source| AppleError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Seconds since the Unix epoch, for cookie expiry; 0 for a clock set
/// before it.
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        })
}

/// Whether the file ends in a UDIF trailer.
fn is_udif(path: &Path) -> std::io::Result<bool> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    if length < UDIF_TRAILER {
        return Ok(false);
    }
    file.seek(SeekFrom::Start(length - UDIF_TRAILER))?;
    let mut magic = [0; UDIF_MAGIC.len()];
    file.read_exact(&mut magic)?;
    Ok(&magic == UDIF_MAGIC)
}

/// A plain-HTTP server on this Mac that answers as a test tells it, standing
/// in for Apple's endpoints.
#[cfg(any(test, feature = "test-support"))]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test support: a panic is the test's failure"
)]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "some parts serve only core's own tests")
)]
pub(crate) mod testing {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, Mutex};
    use std::thread;

    /// One request as the server saw it.
    #[derive(Debug, Clone)]
    pub struct Seen {
        pub method: String,
        pub target: String,
        pub cookie: Option<String>,
    }

    pub type Route = dyn Fn(&Seen, u16) -> Vec<u8> + Send + Sync;

    /// A server answering every request with `route`, one connection each.
    pub struct Server {
        pub port: u16,
        seen: Arc<Mutex<Vec<Seen>>>,
    }

    impl Server {
        pub fn start(route: impl Fn(&Seen, u16) -> Vec<u8> + Send + Sync + 'static) -> Server {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let seen = Arc::new(Mutex::new(Vec::new()));
            let log = Arc::clone(&seen);
            let route: Box<Route> = Box::new(route);
            thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { break };
                    let request = read_request(&stream);
                    log.lock().unwrap().push(request.clone());
                    let _ = stream.write_all(&route(&request, port));
                }
            });
            Server { port, seen }
        }

        pub fn seen(&self) -> Vec<Seen> {
            self.seen.lock().unwrap().clone()
        }
    }

    pub(crate) fn read_request(stream: &TcpStream) -> Seen {
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let mut words = line.split_whitespace();
        let method = words.next().unwrap_or_default().to_owned();
        let target = words.next().unwrap_or_default().to_owned();
        let mut cookie = None;
        let mut length = 0;
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).unwrap();
            let header = header.trim_end();
            if header.is_empty() {
                break;
            }
            let (name, value) = header.split_once(':').unwrap();
            if name.eq_ignore_ascii_case("cookie") {
                cookie = Some(value.trim().to_owned());
            } else if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap();
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        Seen {
            method,
            target,
            cookie,
        }
    }

    /// A whole answer with `headers` and `body`, closing the connection.
    pub fn answer(status: u16, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
        let mut out = format!("HTTP/1.1 {status} X\r\nConnection: close\r\n");
        for (name, value) in headers {
            out.push_str(&format!("{name}: {value}\r\n"));
        }
        out.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
        let mut out = out.into_bytes();
        out.extend_from_slice(body);
        out
    }

    pub fn redirect(status: u16, location: &str, set_cookie: Option<&str>) -> Vec<u8> {
        let mut headers = vec![("Location", location)];
        if let Some(cookie) = set_cookie {
            headers.push(("Set-Cookie", cookie));
        }
        answer(status, &headers, b"")
    }
}

#[cfg(test)]
mod tests;

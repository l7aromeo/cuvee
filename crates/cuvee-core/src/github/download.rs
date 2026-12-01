//! Downloading a DXMT release's archive: from github.com, through the
//! redirect GitHub answers with, into a file checked against the size and
//! SHA-256 GitHub lists for it.
//!
//! The rules, each tested in `download::tests`:
//!
//! 1. Only a release Cuvee lists is fetched: its tag and archive name are
//!    checked again, so nothing else can be put in the address.
//! 2. An archive GitHub gives no checksum for is not downloaded.
//! 3. Every hop goes over HTTPS to github.com or GitHub's asset host, and
//!    no further than [`MAX_REDIRECTS`] hops.
//! 4. The file is written as `.part` and renamed only once its size and
//!    SHA-256 are GitHub's; a cancel or any failure leaves nothing behind.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::ops::ControlFlow;
use std::path::Path;

use rsa::sha2::{Digest, Sha256};
use ureq::http::Uri;
use ureq::http::header::LOCATION;

use super::GithubError;
use super::http::{GithubClient, refusal};
use super::listing::{DxmtRelease, archive_name, is_tag};
use crate::digest;
use crate::net::{CHUNK, Download, DownloadProgress, Part};

/// DXMT's repository as github.com's pages name it.
const REPOSITORY_PAGE: &str = "/3Shain/dxmt";
/// Hops followed before giving up. github.com answers a release download
/// with one redirect to its asset host.
const MAX_REDIRECTS: u32 = 3;

impl GithubClient {
    /// Downloads `release`'s archive to `to`, through `to` + `.part`
    /// renamed once its size and SHA-256 are the ones GitHub lists.
    /// `progress` is called after every chunk and stops the download by
    /// breaking; nothing is left behind then or on any failure.
    pub fn download_release(
        &self,
        release: &DxmtRelease,
        to: &Path,
        progress: &mut dyn FnMut(DownloadProgress) -> ControlFlow<()>,
    ) -> Result<Download, GithubError> {
        let asset = &release.asset;
        if !is_tag(&release.tag) || asset.name != archive_name(&release.tag) {
            return Err(GithubError::UnknownRelease {
                tag: release.tag.clone(),
            });
        }
        let expected = asset
            .sha256
            .clone()
            .ok_or_else(|| GithubError::NoChecksum {
                name: asset.name.clone(),
            })?;
        let address = format!(
            "{}{REPOSITORY_PAGE}/releases/download/{}/{}",
            self.web, release.tag, asset.name
        );
        let uri = address.parse().map_err(|_| GithubError::UnknownRelease {
            tag: release.tag.clone(),
        })?;
        let (response, at) = self.follow(uri)?;

        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(io_at(parent))?;
        }
        let part = Part::new(to);
        let mut file = File::create(&part.path).map_err(io_at(&part.path))?;
        let mut body = response.into_body().into_reader();
        let mut buffer = vec![0; CHUNK];
        let mut sum = Sha256::new();
        let mut received = 0;
        let damaged = |why: String| GithubError::Damaged {
            name: asset.name.clone(),
            why,
        };
        loop {
            let read = body
                .read(&mut buffer)
                .map_err(|error| GithubError::Network {
                    at: at.clone(),
                    why: error.to_string(),
                })?;
            if read == 0 {
                break;
            }
            received += read as u64;
            if received > asset.size {
                return Err(damaged(format!(
                    "it is larger than the {} bytes GitHub lists",
                    asset.size
                )));
            }
            file.write_all(&buffer[..read]).map_err(io_at(&part.path))?;
            sum.update(&buffer[..read]);
            let now = DownloadProgress {
                received,
                total: Some(asset.size),
            };
            if progress(now).is_break() {
                return Ok(Download::Cancelled);
            }
        }
        if received != asset.size {
            return Err(damaged(format!(
                "it ended after {received} of the {} bytes GitHub lists",
                asset.size
            )));
        }
        if digest::hex(&sum.finalize()) != expected {
            return Err(damaged("its checksum is not the one GitHub lists".into()));
        }
        file.sync_all().map_err(io_at(&part.path))?;
        drop(file);
        fs::rename(&part.path, to).map_err(io_at(to))?;
        Ok(Download::Complete)
    }

    /// Requests `uri` and follows its redirects while each goes to a host
    /// a release download may use. Returns the first successful answer and
    /// the host and path it came from.
    fn follow(
        &self,
        mut uri: Uri,
    ) -> Result<(ureq::http::Response<ureq::Body>, String), GithubError> {
        for _ in 0..=MAX_REDIRECTS {
            let at = place(&uri);
            if !self.release_hosts.allow(&uri) {
                return Err(GithubError::UntrustedRedirect { at });
            }
            let response =
                self.agent
                    .get(uri.clone())
                    .call()
                    .map_err(|error| GithubError::Network {
                        at: at.clone(),
                        why: error.to_string(),
                    })?;
            let status = response.status();
            if status.is_redirection() {
                uri = response
                    .headers()
                    .get(LOCATION)
                    .and_then(|value| value.to_str().ok())
                    .and_then(|location| location.parse::<Uri>().ok())
                    .filter(|next| next.scheme().is_some() && next.host().is_some())
                    .ok_or_else(|| GithubError::UnexpectedAnswer {
                        at,
                        why: "its redirect names no full address".into(),
                    })?;
                continue;
            }
            if !status.is_success() {
                return Err(refusal(&response, at));
            }
            return Ok((response, at));
        }
        Err(GithubError::TooManyRedirects {
            max: MAX_REDIRECTS,
            at: place(&uri),
        })
    }
}

/// Host and path, for messages: no port, and no query, which on GitHub's
/// asset host holds a signed token.
fn place(uri: &Uri) -> String {
    format!("{}{}", uri.host().unwrap_or_default(), uri.path())
}

fn io_at(path: &Path) -> impl FnOnce(std::io::Error) -> GithubError + '_ {
    move |error| GithubError::Io {
        path: path.display().to_string(),
        why: error.to_string(),
    }
}

#[cfg(test)]
mod tests;

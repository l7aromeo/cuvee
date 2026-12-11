//! Downloading a DXMT build: a release's archive from DXMT, or a commit
//! build's two archives, three with its Arm build, from the mirror. Each starts at github.com, goes
//! through the redirect GitHub answers with, and is checked against the
//! size and SHA-256 listed for it.
//!
//! The rules, each tested in `download::tests`:
//!
//! 1. Only a build Cuvee lists is fetched: a release's tag and archive
//!    name are checked again, and a commit build's files are named by its
//!    run id, so nothing else can be put in the address.
//! 2. A file with no listed checksum is not downloaded. A commit build's
//!    checksums are the ones DXMT's CI lists, not the mirror's.
//! 3. Every hop goes over HTTPS to github.com or GitHub's asset host, and
//!    no further than [`MAX_REDIRECTS`] hops.
//! 4. Each file is written as `.part` and renamed only once its size and
//!    SHA-256 are the listed ones; a cancel or any failure leaves nothing
//!    behind, not even a commit build's earlier files.

use crate::fsx::fs::{self};
use std::io::{Read, Write};
use std::ops::ControlFlow;
use std::path::Path;

use rsa::sha2::{Digest, Sha256};
use ureq::http::Uri;
use ureq::http::header::LOCATION;

use super::GithubError;
use super::http::{DXMT, GithubClient, MIRROR, refusal};
use super::listing::{
    ARTIFACT_ARM64, ARTIFACT_X86, ARTIFACT_X86_64, DxmtCommitBuild, DxmtRelease, RunArtifact,
    SHA256_HEX, archive_names, is_hex, is_tag, mirror_asset_name, mirror_tag,
};
use crate::digest;
use crate::net::{CHUNK, Download, DownloadProgress, Part};

/// Hops followed before giving up. github.com answers a release download
/// with one redirect to its asset host.
const MAX_REDIRECTS: u32 = 3;

/// One file to fetch: where it is listed and what it must be.
struct Wanted<'a> {
    repository: &'a str,
    tag: &'a str,
    name: &'a str,
    size: u64,
    sha256: &'a str,
}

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
        if !is_tag(&release.tag) || !archive_names(&release.tag).contains(&asset.name) {
            return Err(GithubError::UnknownRelease {
                tag: release.tag.clone(),
            });
        }
        let sha256 = asset
            .sha256
            .as_deref()
            .ok_or_else(|| GithubError::NoChecksum {
                name: asset.name.clone(),
            })?;
        let wanted = Wanted {
            repository: DXMT,
            tag: &release.tag,
            name: &asset.name,
            size: asset.size,
            sha256,
        };
        self.fetch(&wanted, to, 0, asset.size, progress)
    }

    /// Downloads `build`'s 64-bit and 32-bit archives from the mirror to
    /// `x86_64_to` and `x86_to`, and its Arm archive, when it has one and
    /// `arm64_to` is given, to `arm64_to`; each checked against the SHA-256
    /// DXMT's CI lists.
    /// `progress` counts the files as one download. When one fails or is
    /// cancelled, those before it are removed too.
    pub fn download_commit_build(
        &self,
        build: &DxmtCommitBuild,
        x86_64_to: &Path,
        x86_to: &Path,
        arm64_to: Option<&Path>,
        progress: &mut dyn FnMut(DownloadProgress) -> ControlFlow<()>,
    ) -> Result<Download, GithubError> {
        let tag = mirror_tag(build.run_id);
        let mut files: Vec<(String, &RunArtifact, &Path)> = vec![
            (mirror_asset_name(ARTIFACT_X86_64), &build.x86_64, x86_64_to),
            (mirror_asset_name(ARTIFACT_X86), &build.x86, x86_to),
        ];
        if let (Some(arm64), Some(to)) = (&build.arm64, arm64_to) {
            files.push((mirror_asset_name(ARTIFACT_ARM64), arm64, to));
        }
        for (name, artifact, _) in &files {
            if !is_hex(&artifact.sha256, SHA256_HEX) {
                return Err(GithubError::NoChecksum { name: name.clone() });
            }
        }
        let total = files.iter().fold(0u64, |total, (_, artifact, _)| {
            total.saturating_add(artifact.size)
        });
        let mut before = 0u64;
        for (index, (name, artifact, to)) in files.iter().enumerate() {
            let wanted = Wanted {
                repository: MIRROR,
                tag: &tag,
                name,
                size: artifact.size,
                sha256: &artifact.sha256,
            };
            let fetched = self.fetch(&wanted, to, before, total, progress);
            if !matches!(fetched, Ok(Download::Complete)) {
                // The files before are no use without this one.
                for (_, _, done) in &files[..index] {
                    let _ = fs::remove_file(done);
                }
                return fetched;
            }
            before = before.saturating_add(artifact.size);
        }
        Ok(Download::Complete)
    }

    /// Fetches `wanted` to `to`. `progress` sees `before` bytes already
    /// received out of `total`.
    fn fetch(
        &self,
        wanted: &Wanted,
        to: &Path,
        before: u64,
        total: u64,
        progress: &mut dyn FnMut(DownloadProgress) -> ControlFlow<()>,
    ) -> Result<Download, GithubError> {
        let address = format!(
            "{}{}",
            self.web,
            download_path(wanted.repository, wanted.tag, wanted.name)
        );
        let uri: Uri = address.parse().map_err(|_| GithubError::UnknownRelease {
            tag: wanted.tag.to_owned(),
        })?;
        let (mut body, at): (Box<dyn Read>, String) = match &self.answers {
            Some(answers) => answers.download(uri.path())?,
            None => {
                let (response, at) = self.follow(uri)?;
                (Box::new(response.into_body().into_reader()), at)
            }
        };

        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(io_at(parent))?;
        }
        let part = Part::new(to);
        let mut file = fs::create(&part.path).map_err(io_at(&part.path))?;
        let mut buffer = vec![0; CHUNK];
        let mut sum = Sha256::new();
        let mut received = 0;
        let damaged = |why: String| GithubError::Damaged {
            name: wanted.name.to_owned(),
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
            if received > wanted.size {
                return Err(damaged(format!(
                    "it is larger than the {} bytes listed",
                    wanted.size
                )));
            }
            file.write_all(&buffer[..read]).map_err(io_at(&part.path))?;
            sum.update(&buffer[..read]);
            let now = DownloadProgress {
                received: before + received,
                total: Some(total),
            };
            if progress(now).is_break() {
                return Ok(Download::Cancelled);
            }
        }
        if received != wanted.size {
            return Err(damaged(format!(
                "it ended after {received} of the {} bytes listed",
                wanted.size
            )));
        }
        if digest::hex(&sum.finalize()) != wanted.sha256 {
            return Err(damaged("its checksum is not the one listed".into()));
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

/// Where github.com serves the file `name` of `repository`'s release
/// `tag`.
pub(crate) fn download_path(repository: &str, tag: &str, name: &str) -> String {
    format!("/{repository}/releases/download/{tag}/{name}")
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

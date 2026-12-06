//! GitHub as a sample disk holds it: each answer GitHub would send, and
//! each file it would serve, kept under the disk's `github/` folder at the
//! host and path it comes from. A sample engine reads DXMT's listing and
//! downloads from there, through the same readers and checks as GitHub's
//! own answers. An answer that is missing reads as GitHub out of reach,
//! which is how a sample shows an offline Mac or a build no longer listed.

use std::io::Read;
use std::path::{Path, PathBuf};

use super::GithubError;
use crate::error::Error;
use crate::fsx::fs;

/// The disk's folder holding GitHub's answers and files.
const GITHUB_DIR: &str = "github";
/// GitHub's API host, the folder its answers are kept in.
pub(crate) const API_HOST: &str = "api.github.com";
/// GitHub's site, the folder its downloads are kept in.
pub(crate) const WEB_HOST: &str = "github.com";
/// Added to an API path's last part to name its answer's file: GitHub's
/// answers are JSON.
const ANSWER_EXTENSION: &str = ".json";
/// What a missing answer reads as: GitHub's network failure, with this
/// reason.
const MISSING: &str = "the sample disk holds no answer here";

/// GitHub's answers and files on a sample disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Answers {
    /// `<disk>/github`, below the disk's canonical folder.
    dir: PathBuf,
}

impl Answers {
    /// The answers on the sample disk at `root`. Refused unless this
    /// process's writes are kept in that same disk: only a sample engine
    /// reads GitHub from a disk.
    pub(crate) fn of_sample_disk(root: &Path) -> crate::error::Result<Answers> {
        let disk = root.canonicalize().map_err(crate::error::io_at(root))?;
        if crate::fsx::confined_to() != Some(disk.as_path()) {
            return Err(Error::NotSampleDisk {
                path: disk,
                why: "GitHub is read from a sample disk only by Cuvee running on it".into(),
            });
        }
        Ok(Answers {
            dir: disk.join(GITHUB_DIR),
        })
    }

    /// The answer kept for the API's `path`, its query left out, at most
    /// `limit` bytes.
    pub(crate) fn answer(&self, path: &str, limit: u64) -> Result<Vec<u8>, GithubError> {
        let (file, at) = self.file(API_HOST, path, ANSWER_EXTENSION)?;
        let size = fs::metadata(&file)
            .map_err(|error| network(&at, &error))?
            .len();
        if size > limit {
            return Err(GithubError::TooLarge { at, limit });
        }
        fs::read(&file).map_err(|error| network(&at, &error))
    }

    /// The file github.com serves at `path`, opened for reading, and the
    /// host and path it stands for.
    pub(crate) fn download(&self, path: &str) -> Result<(Box<dyn Read>, String), GithubError> {
        let (file, at) = self.file(WEB_HOST, path, "")?;
        let opened = fs::File::open(&file).map_err(|error| network(&at, &error))?;
        Ok((Box::new(opened), at))
    }

    /// The file kept for `host` and `path`, with `extension` added to its
    /// name, and the host and path for messages. An address that would
    /// lead out of the disk's answers is refused, whether by its parts or
    /// by a link it passes through.
    fn file(
        &self,
        host: &str,
        path: &str,
        extension: &str,
    ) -> Result<(PathBuf, String), GithubError> {
        let at = format!("{host}{}", without_query(path));
        let leads_out = || GithubError::UnexpectedAnswer {
            at: at.clone(),
            why: "the address leads out of the sample disk's answers".into(),
        };
        let file = place(&self.dir, host, path, extension).ok_or_else(leads_out)?;
        let resolved = file.canonicalize().map_err(|error| network(&at, &error))?;
        if !resolved.starts_with(&self.dir) {
            return Err(leads_out());
        }
        Ok((resolved, at))
    }
}

/// Where the answers folder `dir` keeps `host`'s `path`, its query left
/// out and `extension` added to its name; None when a part of the path
/// would lead out of the folder.
fn place(dir: &Path, host: &str, path: &str, extension: &str) -> Option<PathBuf> {
    let path = without_query(path);
    let parts: Vec<&str> = path.strip_prefix('/').unwrap_or(path).split('/').collect();
    if parts
        .iter()
        .any(|part| part.is_empty() || *part == "." || *part == ".." || part.contains('\\'))
    {
        return None;
    }
    let mut file = dir.join(host);
    file.extend(&parts);
    file.as_mut_os_string().push(extension);
    Some(file)
}

fn without_query(path: &str) -> &str {
    path.split('?').next().unwrap_or_default()
}

/// Where a sample disk at `root` keeps the API's answer for `path`.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn answer_file(root: &Path, path: &str) -> Option<PathBuf> {
    place(&root.join(GITHUB_DIR), API_HOST, path, ANSWER_EXTENSION)
}

/// Where a sample disk at `root` keeps the file github.com serves at
/// `path`.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn download_file(root: &Path, path: &str) -> Option<PathBuf> {
    place(&root.join(GITHUB_DIR), WEB_HOST, path, "")
}

/// A failed read of a kept answer, said as GitHub out of reach: a missing
/// file is an answer that never came.
fn network(at: &str, error: &std::io::Error) -> GithubError {
    let why = if error.kind() == std::io::ErrorKind::NotFound {
        MISSING.to_owned()
    } else {
        error.to_string()
    };
    GithubError::Network {
        at: at.to_owned(),
        why,
    }
}

#[cfg(test)]
mod tests;

//! The DXMT jobs. Preparing a build: a release's archive from DXMT, or a
//! commit build's two archives from the mirror, downloaded and checked,
//! unpacked, DXMT's files recognised and gathered with an NVAPI for each
//! runner kind, and signed, ready to go into CrossOver, Yaagl and the
//! bottles.
//!
//! The rules, each tested in `dxmt_jobs::tests`:
//!
//! 1. Preparing needs a key store, checked before anything is downloaded.
//! 2. Everything happens under Cuvee's `Downloads/dxmt` folder. What an
//!    earlier run left of the same build there is removed first.
//! 3. A cancel is seen during the download and between steps; then, as on
//!    any failure, nothing of the build is left behind.
//! 4. Once the build is gathered, the archives and the unpacked folders
//!    are removed; the signed build stays for the install.

use std::fs::{self, DirBuilder};
use std::ops::ControlFlow;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use super::Engine;
use crate::dxmt::{self, Archive, DxmtError, DxmtPayload};
use crate::error::{Error, Result};
use crate::github::{DxmtBuild, GithubError};
use crate::jobs::{CancelToken, JobSink};
use crate::net::{Download, DownloadProgress};
use crate::signing::{self, SigningError};

/// The folder under Cuvee's downloads where DXMT builds are prepared.
const WORK_DIR: &str = "dxmt";
/// A commit is shown by the first seven digits of its id, as Git does.
const SHORT_SHA: usize = 7;
/// The folders a build is unpacked into are this user's alone.
const PRIVATE: u32 = 0o700;

/// Where one build is prepared.
struct Work {
    /// What each archive is downloaded to, with how it is packed and the
    /// folder it is unpacked into.
    archives: Vec<(PathBuf, Archive, PathBuf)>,
    /// The folder holding the unpacked folders.
    unpacked: PathBuf,
    /// The gathered and signed build.
    build: PathBuf,
    /// The build as people read it: a tag, or a short commit id.
    label: String,
}

impl Work {
    fn of(dir: &Path, build: &DxmtBuild) -> Work {
        match build {
            DxmtBuild::Release(release) => {
                let unpacked = dir.join(format!("{}.unpacked", release.tag));
                Work {
                    archives: vec![(
                        dir.join(&release.asset.name),
                        Archive::TarGz,
                        unpacked.join("release"),
                    )],
                    unpacked,
                    build: dir.join(&release.tag),
                    label: release.tag.clone(),
                }
            }
            DxmtBuild::Commit(commit) => {
                let key = format!("run-{}", commit.run_id);
                let unpacked = dir.join(format!("{key}.unpacked"));
                Work {
                    archives: ["x86_64", "x86"]
                        .iter()
                        .map(|half| {
                            (
                                dir.join(format!("{key}-{half}.zip")),
                                Archive::Zip,
                                unpacked.join(half),
                            )
                        })
                        .collect(),
                    unpacked,
                    build: dir.join(&key),
                    label: commit.sha.chars().take(SHORT_SHA).collect(),
                }
            }
        }
    }

    /// Everything of this build in the work folder.
    fn all(&self) -> Vec<&Path> {
        let mut all: Vec<&Path> = self.archives.iter().map(|(a, _, _)| a.as_path()).collect();
        all.extend([self.unpacked.as_path(), self.build.as_path()]);
        all
    }
}

impl Engine {
    /// Downloads `build`, checks it against the checksums DXMT lists,
    /// unpacks it, recognises DXMT's files and signs them, under Cuvee's
    /// downloads folder. Returns the signed build. The rules are in this
    /// module's documentation.
    pub fn prepare_dxmt(
        &self,
        build: &DxmtBuild,
        sink: &dyn JobSink,
        cancel: &CancelToken,
    ) -> Result<DxmtPayload> {
        let store = self.key_store.as_deref().ok_or_else(|| {
            Error::Signing(SigningError::KeyStore("no key store was given".into()))
        })?;
        let work = Work::of(&self.paths.downloads().join(WORK_DIR), build);
        for leftover in work.all() {
            remove(leftover)?;
        }
        let result = self.prepare(build, &work, store, sink, cancel);
        // The archives and the unpacked folders are never needed again; the
        // build only when it is complete.
        for path in work.all() {
            if result.is_ok() && path == work.build {
                continue;
            }
            if let Err(error) = remove(path) {
                sink.log(&error.to_string());
            }
        }
        result
    }

    fn prepare(
        &self,
        build: &DxmtBuild,
        work: &Work,
        store: &dyn signing::KeyStore,
        sink: &dyn JobSink,
        cancel: &CancelToken,
    ) -> Result<DxmtPayload> {
        let (chain, _) = signing::load_or_create(&self.paths.signing(), store)?;
        sink.step(&format!("Downloading DXMT {}", work.label));
        let mut progress = |now: DownloadProgress| {
            sink.progress(now.received, now.total);
            if cancel.is_cancelled() {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let download = match build {
            DxmtBuild::Release(release) => {
                self.github
                    .download_release(release, &work.archives[0].0, &mut progress)
            }
            DxmtBuild::Commit(commit) => self.github.download_commit_build(
                commit,
                &work.archives[0].0,
                &work.archives[1].0,
                &mut progress,
            ),
        }
        .map_err(|error: GithubError| DxmtError::from(error))?;
        if download == Download::Cancelled {
            return Err(Error::Cancelled);
        }
        sink.step(&format!("Checking DXMT {}", work.label));
        DirBuilder::new()
            .mode(PRIVATE)
            .create(&work.unpacked)
            .map_err(|error| dxmt::io_error(&work.unpacked, error))?;
        for (archive, kind, into) in &work.archives {
            dxmt::unpack(archive, *kind, into)?;
        }
        let sources: Vec<&Path> = work
            .archives
            .iter()
            .map(|(_, _, into)| into.as_path())
            .collect();
        let payload = DxmtPayload::gather(&sources, &work.build)?;
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        sink.step(&format!("Signing DXMT {}", work.label));
        dxmt::sign(&payload, &chain, self.signer.as_ref())?;
        Ok(payload)
    }
}

/// Removes a file or folder of Cuvee's own, if it is there.
fn remove(path: &Path) -> Result<()> {
    let gone = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    };
    gone.map_err(|error| Error::from(crate::dxmt::io_error(path, error)))
}

#[cfg(test)]
mod tests;

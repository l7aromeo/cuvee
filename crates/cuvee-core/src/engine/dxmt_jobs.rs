//! The DXMT jobs. Preparing a release: its archive downloaded and checked,
//! unpacked, its files recognised and gathered, and signed, ready to go
//! into CrossOver, Yaagl and the bottles.
//!
//! The rules, each tested in `dxmt_jobs::tests`:
//!
//! 1. Preparing needs a key store, checked before anything is downloaded.
//! 2. Everything happens under Cuvee's `Downloads/dxmt` folder. What an
//!    earlier run left of the same build there is removed first.
//! 3. A cancel is seen during the download and between steps; then, as on
//!    any failure, nothing of the build is left behind.
//! 4. Once the build is gathered, the archive and the unpacked folder are
//!    removed; the signed build stays for the install.

use std::fs;
use std::ops::ControlFlow;
use std::path::Path;

use super::Engine;
use crate::dxmt::{self, DxmtError, DxmtPayload};
use crate::error::{Error, Result};
use crate::github::DxmtRelease;
use crate::jobs::{CancelToken, JobSink};
use crate::net::Download;
use crate::signing::{self, SigningError};

/// The folder under Cuvee's downloads where DXMT builds are prepared.
const WORK_DIR: &str = "dxmt";

impl Engine {
    /// Downloads `release`, checks it against GitHub's checksum, unpacks
    /// it, recognises DXMT's files and signs them, under Cuvee's
    /// downloads folder. Returns the signed build. The rules are in this
    /// module's documentation.
    pub fn prepare_dxmt_release(
        &self,
        release: &DxmtRelease,
        sink: &dyn JobSink,
        cancel: &CancelToken,
    ) -> Result<DxmtPayload> {
        let store = self.key_store.as_deref().ok_or_else(|| {
            Error::Signing(SigningError::KeyStore("no key store was given".into()))
        })?;
        let work = self.paths.downloads().join(WORK_DIR);
        let archive = work.join(&release.asset.name);
        let unpacked = work.join(format!("{}.unpacked", release.tag));
        let build = work.join(&release.tag);
        for leftover in [&archive, &unpacked, &build] {
            remove(leftover)?;
        }
        let result = self.prepare(release, store, &archive, &unpacked, &build, sink, cancel);
        // The archive and the unpacked folder are never needed again; the
        // build only when it is complete.
        let mut cleanup = vec![&archive, &unpacked];
        if result.is_err() {
            cleanup.push(&build);
        }
        for path in cleanup {
            if let Err(error) = remove(path) {
                sink.log(&error.to_string());
            }
        }
        result
    }

    #[expect(clippy::too_many_arguments, reason = "the paths of one preparation")]
    fn prepare(
        &self,
        release: &DxmtRelease,
        store: &dyn signing::KeyStore,
        archive: &Path,
        unpacked: &Path,
        build: &Path,
        sink: &dyn JobSink,
        cancel: &CancelToken,
    ) -> Result<DxmtPayload> {
        let (chain, _) = signing::load_or_create(&self.paths.signing(), store)?;
        sink.step(&format!("Downloading DXMT {}", release.tag));
        let download = self
            .github
            .download_release(release, archive, &mut |progress| {
                sink.progress(progress.received, progress.total);
                if cancel.is_cancelled() {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            })
            .map_err(DxmtError::from)?;
        if download == Download::Cancelled {
            return Err(Error::Cancelled);
        }
        sink.step(&format!("Checking DXMT {}", release.tag));
        dxmt::unpack(archive, unpacked)?;
        let payload = DxmtPayload::gather(&[unpacked], build)?;
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        sink.step(&format!("Signing DXMT {}", release.tag));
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

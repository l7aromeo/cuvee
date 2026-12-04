//! A signer for tests that behaves like codesign without running it.

use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::Signer;

/// Signs like codesign: a bundle's CodeResources is rewritten, and a file
/// verifies only with content that was signed, or an original's vendor
/// signature.
#[derive(Default)]
pub struct FakeSigner {
    pub fail: bool,
    /// Each signature of a plain file differs, as one with a signing time
    /// does: its last byte changes. Ad hoc signing, Cuvee's, gives the same
    /// bytes each time.
    pub restamps: bool,
    pub signed: AtomicUsize,
    pub contents: Mutex<Vec<Vec<u8>>>,
    pub identifiers: Mutex<Vec<Option<String>>>,
}

/// The binary a sign path stands for: the file, or lib.so in a bundle.
fn signed_content(path: &Path) -> Option<Vec<u8>> {
    fs::read(if path.is_dir() {
        path.join("lib.so")
    } else {
        path.to_path_buf()
    })
    .ok()
}

impl Signer for FakeSigner {
    fn sign(&self, path: &Path, identifier: Option<&str>) -> Result<(), String> {
        self.signed.fetch_add(1, Ordering::SeqCst);
        self.identifiers
            .lock()
            .unwrap()
            .push(identifier.map(str::to_owned));
        if path.is_dir() {
            fs::write(path.join("CodeResources"), b"rewritten by signing")
                .map_err(|e| e.to_string())?;
        }
        if self.fail {
            return Err("signing refused".into());
        }
        if self.restamps && path.is_file() {
            let mut data = fs::read(path).map_err(|e| e.to_string())?;
            if let Some(last) = data.last_mut() {
                *last = last.wrapping_add(1);
            }
            fs::write(path, data).map_err(|e| e.to_string())?;
        }
        self.contents.lock().unwrap().extend(signed_content(path));
        Ok(())
    }

    fn verify(&self, path: &Path) -> Result<(), String> {
        let content = signed_content(path).ok_or("nothing to verify")?;
        let vendor = content.windows(VENDOR.len()).any(|w| w == VENDOR);
        if vendor || self.contents.lock().unwrap().contains(&content) {
            Ok(())
        } else {
            Err("code does not match its signature".into())
        }
    }
}

pub(crate) const VENDOR: &[u8] = b"vendor signature";

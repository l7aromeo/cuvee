use std::sync::Arc;

use cuvee_core::testing::{keep_signing_chain, tempdir};

use crate::error::KeyStoreError;
use crate::{CuveeEngine, KeyStore};

/// A key store that holds nothing: these tests make no chain.
struct NoKey;

impl KeyStore for NoKey {
    fn load(&self) -> Result<Option<Vec<u8>>, KeyStoreError> {
        Ok(None)
    }

    fn save(&self, _: Vec<u8>) -> Result<(), KeyStoreError> {
        Ok(())
    }
}

#[test]
fn an_engine_says_whether_it_keeps_a_signing_chain() {
    let dir = tempdir();
    let home = dir.path().join("home");
    let engine = CuveeEngine::in_folders(
        home.to_string_lossy().into_owned(),
        Vec::new(),
        Arc::new(NoKey),
        crate::tests::MACOS,
    );
    assert!(!engine.has_signing_chain());
    keep_signing_chain(&home);
    assert!(engine.has_signing_chain());
}

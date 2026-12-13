//! What the app holds across calls: Apple's session cookies, the key
//! store, and a job's cancel request.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cuvee_core as core;

use crate::CuveeEngine;
use crate::error::{EngineError, KeyStoreError};
use crate::types::AppleCookie;

/// Apple's session cookies. A call to Apple updates them in place,
/// whether it succeeds or not, so the app reads them back after every call
/// and keeps what it reads.
///
/// A call using the jar holds it until it returns; reading it meanwhile
/// waits.
#[derive(uniffi::Object)]
pub struct CookieJar(Mutex<core::AppleCookies>);

#[uniffi::export]
impl CookieJar {
    /// A jar of the cookies the app kept. A cookie that cannot be sent as
    /// it is, or a name given twice, is refused with the engine's sentence.
    #[uniffi::constructor]
    pub fn new(cookies: Vec<AppleCookie>) -> Result<Arc<Self>, EngineError> {
        let jar = core::AppleCookies::new(cookies.into_iter().map(Into::into))?;
        Ok(Arc::new(CookieJar(Mutex::new(jar))))
    }

    /// The cookies as they are now.
    pub fn cookies(&self) -> Vec<AppleCookie> {
        self.held().iter().cloned().map(Into::into).collect()
    }
}

impl CookieJar {
    /// The cookies, for one call. A panic while they were held breaks an
    /// invariant but leaves the jar as the engine last wrote it, which is
    /// still what the app should keep.
    pub(crate) fn held(&self) -> MutexGuard<'_, core::AppleCookies> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Where the key that signs GPTK's DLLs is kept: the Keychain, in the app.
#[uniffi::export(with_foreign)]
pub trait KeyStore: Send + Sync {
    /// The key saved before, or none when there is none.
    fn load(&self) -> Result<Option<Vec<u8>>, KeyStoreError>;
    /// Saves `key`, replacing any key saved before.
    fn save(&self, key: Vec<u8>) -> Result<(), KeyStoreError>;
}

/// Hands the engine's key store calls to the app's [`KeyStore`].
pub(crate) struct ForeignKeyStore(pub(crate) Arc<dyn KeyStore>);

impl core::KeyStore for ForeignKeyStore {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        self.0.load().map_err(|error| error.to_string())
    }

    fn save(&self, key: &[u8]) -> Result<(), String> {
        self.0.save(key.to_vec()).map_err(|error| error.to_string())
    }
}

#[uniffi::export]
impl CuveeEngine {
    /// True when the engine keeps a signing chain. A development build signs
    /// with the release's key, so it makes no chain of its own while one is
    /// kept.
    pub fn has_signing_chain(&self) -> bool {
        self.engine.has_signing_chain()
    }
}

/// Asks a running job to stop. The job stops between steps, never inside
/// one, so nothing is left half done.
#[derive(Debug, Default, uniffi::Object)]
pub struct CancelToken(pub(crate) core::CancelToken);

#[uniffi::export]
impl CancelToken {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(CancelToken::default())
    }

    pub fn cancel(&self) {
        self.0.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.is_cancelled()
    }
}

#[cfg(test)]
mod tests;

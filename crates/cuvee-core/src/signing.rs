//! Cuvee's own code-signing chain for the Windows DLLs it installs: a root
//! certificate that bottles trust, and a leaf that signs. The leaf's
//! private key is kept through a [`KeyStore`] the app provides (the
//! Keychain); the certificates, which are public, are kept as files.
//!
//! The root's private key signs the leaf once and is then dropped, so a
//! leaked leaf key can sign DLLs but cannot issue further certificates.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::{DecodePrivateKey, EncodePrivateKey};
use rsa::rand_core::{OsRng, RngCore};
use rsa::sha2::Sha256;
use rsa::{RsaPrivateKey, RsaPublicKey};
use x509_cert::Certificate;
use x509_cert::builder::{Builder, CertificateBuilder, Profile};
use x509_cert::der::{Decode, Encode};
use x509_cert::ext::pkix::ExtendedKeyUsage;
use x509_cert::name::Name;
use x509_cert::serial_number::SerialNumber;
use x509_cert::spki::{EncodePublicKey, SubjectPublicKeyInfoOwned};
use x509_cert::time::{Time, Validity};

use crate::authenticode::issued_by;

/// RSA modulus size for both keys (decision D3).
pub const KEY_BITS: usize = 3072;
/// How long both certificates are valid: ten 365-day years, in seconds
/// (decision D3).
const VALIDITY: Duration = Duration::from_secs(315_360_000);
/// Bytes of randomness in a serial number. 16 keeps it unique and, with
/// the top bit cleared, within RFC 5280's 20 positive octets.
const SERIAL_BYTES: usize = 16;
/// The certificates' names.
const ROOT_NAME: &str = "CN=Cuvee Code Signing Root,O=Cuvee";
const LEAF_NAME: &str = "CN=Cuvee Code Signing,O=Cuvee";
/// The files the certificates are kept in, DER-encoded.
const ROOT_FILE: &str = "root.cer";
const LEAF_FILE: &str = "leaf.cer";
/// Extended key usage `codeSigning` (RFC 5280 4.2.1.12).
const CODE_SIGNING: x509_cert::der::asn1::ObjectIdentifier =
    x509_cert::der::asn1::ObjectIdentifier::new_unwrap("1.3.6.1.5.5.7.3.3");

/// Where the leaf's private key is kept, as PKCS#8 DER. The app keeps it in
/// the Keychain; tests keep it in memory.
pub trait KeyStore: Send + Sync {
    /// The key saved before, or `None` when there is none.
    fn load(&self) -> Result<Option<Vec<u8>>, String>;
    /// Saves `key`, replacing any key saved before.
    fn save(&self, key: &[u8]) -> Result<(), String>;
}

/// A [`KeyStore`] in memory, for tests and previews.
#[derive(Default)]
pub struct MemoryKeyStore {
    key: Mutex<Option<Vec<u8>>>,
}

impl KeyStore for MemoryKeyStore {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        let key = self.key.lock().map_err(|_| POISONED.to_owned())?;
        Ok(key.clone())
    }

    fn save(&self, key: &[u8]) -> Result<(), String> {
        let mut held = self.key.lock().map_err(|_| POISONED.to_owned())?;
        *held = Some(key.to_vec());
        Ok(())
    }
}

/// Why a [`MemoryKeyStore`] cannot be used: a thread panicked holding it.
const POISONED: &str = "the key store was left unusable by a crash";

/// Why the signing chain could not be loaded or made.
#[derive(Debug, thiserror::Error)]
pub enum SigningError {
    #[error("the signing key could not be read or saved: {0}")]
    KeyStore(String),
    #[error("could not read or write {}: {source}", .path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("the signing chain could not be made: {0}")]
    Crypto(String),
}

fn crypto(error: impl fmt::Display) -> SigningError {
    SigningError::Crypto(error.to_string())
}

/// How [`load_or_create`] came by the chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The chain kept before.
    Loaded,
    /// A new chain, because none was kept or what was kept did not belong
    /// together. Bottles must trust its root before its signatures count.
    Created,
}

/// The leaf that signs, the root that issued it, and the leaf's key.
pub struct SigningIdentity {
    root: Certificate,
    leaf: Certificate,
    key: RsaPrivateKey,
}

/// Certificates only: the key is never printed.
impl fmt::Debug for SigningIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SigningIdentity")
            .field("root", &self.root.tbs_certificate.subject.to_string())
            .field("leaf", &self.leaf.tbs_certificate.subject.to_string())
            .finish_non_exhaustive()
    }
}

impl SigningIdentity {
    /// The certificate bottles must trust.
    pub fn root(&self) -> &Certificate {
        &self.root
    }

    /// The certificate signatures are made with.
    pub fn leaf(&self) -> &Certificate {
        &self.leaf
    }

    pub(crate) fn signing_key(&self) -> SigningKey<Sha256> {
        SigningKey::new(self.key.clone())
    }

    /// A new chain with keys of `bits` bits, valid for ten years from `now`.
    pub(crate) fn create(bits: usize, now: SystemTime) -> Result<SigningIdentity, SigningError> {
        let validity = Validity {
            not_before: Time::try_from(now).map_err(crypto)?,
            not_after: Time::try_from(now + VALIDITY).map_err(crypto)?,
        };
        SigningIdentity::create_with(bits, validity, validity)
    }

    /// A new chain whose root and leaf are valid over the given windows.
    pub(crate) fn create_with(
        bits: usize,
        root_validity: Validity,
        leaf_validity: Validity,
    ) -> Result<SigningIdentity, SigningError> {
        let root_key = RsaPrivateKey::new(&mut OsRng, bits).map_err(crypto)?;
        let leaf_key = RsaPrivateKey::new(&mut OsRng, bits).map_err(crypto)?;
        let root_name = Name::from_str(ROOT_NAME).map_err(crypto)?;
        let root_public = public_key_info(&RsaPublicKey::from(&root_key))?;
        let root_signer = SigningKey::<Sha256>::new(root_key);

        let root = CertificateBuilder::new(
            Profile::Root,
            serial()?,
            root_validity,
            root_name.clone(),
            root_public,
            &root_signer,
        )
        .map_err(crypto)?
        .build::<rsa::pkcs1v15::Signature>()
        .map_err(crypto)?;

        let mut leaf = CertificateBuilder::new(
            Profile::Leaf {
                issuer: root_name,
                enable_key_agreement: false,
                enable_key_encipherment: false,
            },
            serial()?,
            leaf_validity,
            Name::from_str(LEAF_NAME).map_err(crypto)?,
            public_key_info(&RsaPublicKey::from(&leaf_key))?,
            &root_signer,
        )
        .map_err(crypto)?;
        leaf.add_extension(&ExtendedKeyUsage(vec![CODE_SIGNING]))
            .map_err(crypto)?;
        let leaf = leaf.build::<rsa::pkcs1v15::Signature>().map_err(crypto)?;

        Ok(SigningIdentity {
            root,
            leaf,
            key: leaf_key,
        })
    }

    /// Whether the root issued the leaf, both are valid at `now`, and the
    /// key is the one the leaf certifies: a chain that can sign DLLs bottles
    /// trust.
    fn holds_at(&self, now: SystemTime) -> bool {
        let current = |certificate: &Certificate| {
            let validity = &certificate.tbs_certificate.validity;
            validity.not_before.to_system_time() <= now
                && now <= validity.not_after.to_system_time()
        };
        self.leaf.tbs_certificate.issuer == self.root.tbs_certificate.subject
            && issued_by(&self.leaf, &self.root)
            && current(&self.root)
            && current(&self.leaf)
            && self.key_matches_leaf()
    }

    /// Whether the key is the one the leaf certifies.
    fn key_matches_leaf(&self) -> bool {
        public_key_info(&RsaPublicKey::from(&self.key))
            .is_ok_and(|info| info == self.leaf.tbs_certificate.subject_public_key_info)
    }
}

fn public_key_info(key: &RsaPublicKey) -> Result<SubjectPublicKeyInfoOwned, SigningError> {
    let der = key.to_public_key_der().map_err(crypto)?;
    SubjectPublicKeyInfoOwned::from_der(der.as_bytes()).map_err(crypto)
}

/// A random positive serial number.
fn serial() -> Result<SerialNumber, SigningError> {
    let mut bytes = [0; SERIAL_BYTES];
    OsRng.fill_bytes(&mut bytes);
    // Clearing the top bit keeps the INTEGER positive; setting the next
    // keeps it at full length, so it is never zero.
    bytes[0] = (bytes[0] & 0x7f) | 0x40;
    SerialNumber::new(&bytes).map_err(crypto)
}

/// The chain kept in `dir` with its key in `store`, or a new one of
/// [`KEY_BITS`]-bit keys when none is kept or the parts kept do not belong
/// together: a root that did not issue the leaf, a certificate not valid
/// now, or a key that is not the leaf's. A key store that cannot be read
/// is an error, never a reason to make a new chain.
pub fn load_or_create(
    dir: &Path,
    store: &dyn KeyStore,
) -> Result<(SigningIdentity, Origin), SigningError> {
    load_or_create_with(dir, store, KEY_BITS, SystemTime::now())
}

pub(crate) fn load_or_create_with(
    dir: &Path,
    store: &dyn KeyStore,
    bits: usize,
    now: SystemTime,
) -> Result<(SigningIdentity, Origin), SigningError> {
    let key = store.load().map_err(SigningError::KeyStore)?;
    if let Some(identity) = key.and_then(|key| load(dir, &key, now)) {
        return Ok((identity, Origin::Loaded));
    }
    let identity = SigningIdentity::create(bits, now)?;
    let key = identity.key.to_pkcs8_der().map_err(crypto)?;
    store.save(key.as_bytes()).map_err(SigningError::KeyStore)?;
    fs::create_dir_all(dir).map_err(|source| SigningError::Io {
        path: dir.to_path_buf(),
        source,
    })?;
    write_certificate(&dir.join(LEAF_FILE), &identity.leaf)?;
    write_certificate(&dir.join(ROOT_FILE), &identity.root)?;
    Ok((identity, Origin::Created))
}

/// The chain in `dir` with `key`, when both certificates read and the
/// chain holds at `now`.
fn load(dir: &Path, key: &[u8], now: SystemTime) -> Option<SigningIdentity> {
    let read = |name: &str| {
        fs::read(dir.join(name))
            .ok()
            .and_then(|der| Certificate::from_der(&der).ok())
    };
    let identity = SigningIdentity {
        root: read(ROOT_FILE)?,
        leaf: read(LEAF_FILE)?,
        key: RsaPrivateKey::from_pkcs8_der(key).ok()?,
    };
    identity.holds_at(now).then_some(identity)
}

/// Writes `certificate` to `path` through a temporary file renamed over it.
fn write_certificate(path: &Path, certificate: &Certificate) -> Result<(), SigningError> {
    let der = certificate.to_der().map_err(crypto)?;
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".new");
    let temporary = PathBuf::from(temporary);
    let io = |source| SigningError::Io {
        path: path.to_path_buf(),
        source,
    };
    fs::write(&temporary, der).map_err(io)?;
    fs::rename(&temporary, path).map_err(io)
}

/// Throwaway chains for tests, made once per test run.
#[cfg(test)]
pub(crate) mod testing {
    use std::sync::OnceLock;
    use std::time::SystemTime;

    use super::SigningIdentity;

    /// Key size of throwaway chains: quick to make in a debug build, and
    /// signed and checked by the same code as [`super::KEY_BITS`] keys.
    pub(crate) const TEST_BITS: usize = 1024;

    /// One throwaway chain.
    pub(crate) fn identity() -> &'static SigningIdentity {
        static IDENTITY: OnceLock<SigningIdentity> = OnceLock::new();
        IDENTITY.get_or_init(|| SigningIdentity::create(TEST_BITS, SystemTime::now()).unwrap())
    }

    /// A second, unrelated throwaway chain with the same names.
    pub(crate) fn other_identity() -> &'static SigningIdentity {
        static IDENTITY: OnceLock<SigningIdentity> = OnceLock::new();
        IDENTITY.get_or_init(|| SigningIdentity::create(TEST_BITS, SystemTime::now()).unwrap())
    }
}

#[cfg(test)]
mod tests;

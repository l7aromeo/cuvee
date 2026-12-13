//! Cuvee's own code-signing chain for the Windows DLLs it installs: a root
//! certificate that bottles trust, and a leaf that signs. The leaf's
//! private key is kept through a [`KeyStore`] the app provides (the
//! Keychain); the certificates, which are public, are kept as files.
//!
//! The root's private key signs the leaf once and is then dropped, so a
//! leaked leaf key can sign DLLs but cannot issue further certificates.

use crate::fsx::fs;
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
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

/// RSA modulus size for both keys: 3072 bits is 128-bit security
/// (NIST SP 800-57), enough for the certificates' whole lifetime.
pub(crate) const KEY_BITS: usize = 3072;
/// The step a job shows while it reads the signing key. macOS may hold the
/// read until the user answers its Keychain prompt, so the window says what
/// the run waits on rather than an earlier step.
pub const KEYCHAIN_STEP: &str = "Waiting for the Keychain to open Cuvee's signing key";
/// How long both certificates are valid: ten 365-day years, in seconds.
/// Long, because the root's key is dropped once it has issued the leaf:
/// a new leaf needs a new root, registered again in every bottle.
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

/// A [`KeyStore`] in memory, gone when the process ends: the key of an
/// engine on a sample disk, so sample mode never makes or reads a Keychain
/// item, and the tests'.
#[derive(Default)]
pub(crate) struct MemoryKeyStore {
    key: std::sync::Mutex<Option<Vec<u8>>>,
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
pub(crate) enum Origin {
    /// The chain kept before.
    Loaded,
    /// A new chain, because none was kept or what was kept did not belong
    /// together. Bottles must trust its root before its signatures count.
    Created,
}

/// The leaf that signs, the root that issued it, and the leaf's key.
pub(crate) struct SigningIdentity {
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
    pub(crate) fn root(&self) -> &Certificate {
        &self.root
    }

    /// The certificate signatures are made with.
    pub(crate) fn leaf(&self) -> &Certificate {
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
        SigningIdentity::create_named(bits, root_validity, leaf_validity, ROOT_NAME, LEAF_NAME)
    }

    /// A new chain with these names for its root and leaf.
    fn create_named(
        bits: usize,
        root_validity: Validity,
        leaf_validity: Validity,
        root_name: &str,
        leaf_name: &str,
    ) -> Result<SigningIdentity, SigningError> {
        let root_key = RsaPrivateKey::new(&mut OsRng, bits).map_err(crypto)?;
        let leaf_key = RsaPrivateKey::new(&mut OsRng, bits).map_err(crypto)?;
        let root_name = Name::from_str(root_name).map_err(crypto)?;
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
            Name::from_str(leaf_name).map_err(crypto)?,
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
pub(crate) fn load_or_create(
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

/// The root certificate kept in `dir`, read without the key, to tell
/// Cuvee's signatures apart; `None` when none is kept or it cannot be read.
pub(crate) fn kept_root(dir: &Path) -> Option<Certificate> {
    let der = fs::read(dir.join(ROOT_FILE)).ok()?;
    Certificate::from_der(&der).ok()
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
    use std::sync::OnceLock;
    use std::time::{Duration, UNIX_EPOCH};

    use super::{SigningIdentity, Time, Validity};

    /// Key size of throwaway chains: quick to make in a debug build, and
    /// signed and checked by the same code as [`super::KEY_BITS`] keys.
    pub(crate) const TEST_BITS: usize = 1024;

    /// When the made-up chains start to be valid, in seconds since 1970:
    /// 2026-01-01 00:00:00 UTC, before any run of these tests. Fixed, so a
    /// chain's dates never depend on when a test first asks for it: taken
    /// from the clock then, they could start a second after a `now` the
    /// test read before, and the chain would not yet be valid at it.
    const MADE_UP_FROM_SECS: u64 = 1_767_225_600;

    /// The made-up chains' dates: from [`MADE_UP_FROM_SECS`], with no end
    /// (RFC 5280's 99991231235959Z), so they hold at whatever clock a test
    /// reads, and no date to come makes them expire.
    pub(crate) fn made_up_validity() -> Validity {
        Validity {
            not_before: Time::try_from(UNIX_EPOCH + Duration::from_secs(MADE_UP_FROM_SECS))
                .unwrap(),
            not_after: Time::INFINITY,
        }
    }

    /// One throwaway chain.
    pub(crate) fn identity() -> &'static SigningIdentity {
        static IDENTITY: OnceLock<SigningIdentity> = OnceLock::new();
        IDENTITY.get_or_init(|| {
            SigningIdentity::create_with(TEST_BITS, made_up_validity(), made_up_validity()).unwrap()
        })
    }

    /// A chain of someone else's, with names of its own, standing in for a
    /// vendor's.
    pub(crate) fn foreign_identity() -> &'static SigningIdentity {
        static IDENTITY: OnceLock<SigningIdentity> = OnceLock::new();
        IDENTITY.get_or_init(|| {
            SigningIdentity::create_named(
                TEST_BITS,
                made_up_validity(),
                made_up_validity(),
                "CN=Made-up Vendor Root,O=Made-up Vendor",
                "CN=Made-up Vendor Signing,O=Made-up Vendor",
            )
            .unwrap()
        })
    }

    /// A chain named as the earlier tool `build-dxmt` named its own, which
    /// signed DXMT's DLLs before Cuvee.
    pub(crate) fn earlier_tool_identity() -> &'static SigningIdentity {
        static IDENTITY: OnceLock<SigningIdentity> = OnceLock::new();
        IDENTITY.get_or_init(|| {
            SigningIdentity::create_named(
                TEST_BITS,
                made_up_validity(),
                made_up_validity(),
                "CN=DXMT Root CA,O=DXMT,C=US",
                "CN=DXMT Code Signing,O=DXMT,C=US",
            )
            .unwrap()
        })
    }

    /// Writes `identity`'s root to `dir`, as a kept chain leaves it.
    pub(crate) fn keep_root(dir: &std::path::Path, identity: &SigningIdentity) {
        crate::fsx::fs::create_dir_all(dir).unwrap();
        super::write_certificate(&dir.join(super::ROOT_FILE), &identity.root).unwrap();
    }

    /// A key store holding `identity`'s key, with its certificates written
    /// to `dir`, so [`super::load_or_create`] loads it rather than making
    /// a chain of full-size keys.
    #[cfg(test)]
    pub(crate) fn kept(dir: &std::path::Path, identity: &SigningIdentity) -> super::MemoryKeyStore {
        use super::KeyStore;
        use rsa::pkcs8::EncodePrivateKey;
        crate::fsx::fs::create_dir_all(dir).unwrap();
        super::write_certificate(&dir.join(super::ROOT_FILE), &identity.root).unwrap();
        super::write_certificate(&dir.join(super::LEAF_FILE), &identity.leaf).unwrap();
        let store = super::MemoryKeyStore::default();
        store
            .save(identity.key.to_pkcs8_der().unwrap().as_bytes())
            .unwrap();
        store
    }

    /// What [`Sequence`] records when the key is read from its store.
    pub(crate) const KEY_READ: &str = "the key store is read";

    /// A job's steps and the reads of its key store, in the order they
    /// came, so a test sees what the window showed while the Keychain
    /// was asked.
    #[derive(Clone, Default)]
    pub(crate) struct Sequence(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

    impl Sequence {
        pub(crate) fn events(&self) -> Vec<String> {
            self.0.lock().unwrap().clone()
        }

        fn push(&self, event: &str) {
            self.0.lock().unwrap().push(event.to_owned());
        }

        /// A key store that records each read here, then answers as
        /// `inner` does.
        pub(crate) fn store(&self, inner: Box<dyn super::KeyStore>) -> SequencedStore {
            SequencedStore {
                inner,
                sequence: self.clone(),
            }
        }
    }

    impl crate::jobs::JobSink for Sequence {
        fn step(&self, text: &str) {
            self.push(text);
        }
        fn log(&self, _: &str) {}
        fn target_finished(&self, _: &std::path::Path, _: &crate::jobs::TargetOutcome) {}
    }

    pub(crate) struct SequencedStore {
        inner: Box<dyn super::KeyStore>,
        sequence: Sequence,
    }

    impl super::KeyStore for SequencedStore {
        fn load(&self) -> Result<Option<Vec<u8>>, String> {
            self.sequence.push(KEY_READ);
            self.inner.load()
        }

        fn save(&self, key: &[u8]) -> Result<(), String> {
            self.inner.save(key)
        }
    }

    /// A key store the user would not let Cuvee read.
    pub(crate) struct DeniedStore;

    impl super::KeyStore for DeniedStore {
        fn load(&self) -> Result<Option<Vec<u8>>, String> {
            Err("the user denied access".into())
        }

        fn save(&self, _: &[u8]) -> Result<(), String> {
            Err("the user denied saving".into())
        }
    }

    /// A second, unrelated throwaway chain with the same names.
    pub(crate) fn other_identity() -> &'static SigningIdentity {
        static IDENTITY: OnceLock<SigningIdentity> = OnceLock::new();
        IDENTITY.get_or_init(|| {
            SigningIdentity::create_with(TEST_BITS, made_up_validity(), made_up_validity()).unwrap()
        })
    }
}

#[cfg(test)]
mod tests;

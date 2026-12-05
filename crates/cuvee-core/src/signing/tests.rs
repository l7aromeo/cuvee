//! The chain and where it is kept, with throwaway keys and a key store in
//! memory. Nothing here touches the Keychain.

use std::time::{SystemTime, UNIX_EPOCH};

use x509_cert::der::asn1::ObjectIdentifier;
use x509_cert::ext::pkix::{BasicConstraints, KeyUsage, KeyUsages};

use super::testing::{
    TEST_BITS, earlier_tool_identity, foreign_identity, identity, made_up_validity, other_identity,
};
use super::*;
use crate::authenticode::issued_by;
use crate::testing::tempdir;

/// Basic constraints, key usage and extended key usage (RFC 5280).
const BASIC_CONSTRAINTS: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.29.19");
const KEY_USAGE: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.29.15");
const EXTENDED_KEY_USAGE: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.29.37");

fn extension<T: for<'a> Decode<'a>>(certificate: &Certificate, oid: ObjectIdentifier) -> Option<T> {
    certificate
        .tbs_certificate
        .extensions
        .as_ref()?
        .iter()
        .find(|extension| extension.extn_id == oid)
        .map(|extension| T::from_der(extension.extn_value.as_bytes()).unwrap())
}

/// A key store whose every call fails.
struct BrokenStore;

impl KeyStore for BrokenStore {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        Err("locked".into())
    }
    fn save(&self, _: &[u8]) -> Result<(), String> {
        Err("locked".into())
    }
}

/// A key store that reads as empty and refuses to save.
struct ReadOnlyStore;

impl KeyStore for ReadOnlyStore {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        Ok(None)
    }
    fn save(&self, _: &[u8]) -> Result<(), String> {
        Err("read-only".into())
    }
}

fn load_or_create_test(
    dir: &Path,
    store: &dyn KeyStore,
) -> Result<(SigningIdentity, Origin), SigningError> {
    load_or_create_with(dir, store, TEST_BITS, SystemTime::now())
}

#[test]
fn the_root_is_a_self_issued_certificate_authority() {
    let root = identity().root();
    let tbs = &root.tbs_certificate;
    assert_eq!(tbs.subject.to_string(), ROOT_NAME);
    assert_eq!(tbs.issuer, tbs.subject);
    assert!(issued_by(root, root));
    let constraints: BasicConstraints = extension(root, BASIC_CONSTRAINTS).unwrap();
    assert!(constraints.ca);
    let usage: KeyUsage = extension(root, KEY_USAGE).unwrap();
    assert!(usage.0.contains(KeyUsages::KeyCertSign));
}

#[test]
fn the_leaf_is_issued_by_the_root_for_code_signing_only() {
    let (root, leaf) = (identity().root(), identity().leaf());
    let tbs = &leaf.tbs_certificate;
    assert_eq!(tbs.subject.to_string(), LEAF_NAME);
    assert_eq!(tbs.issuer, root.tbs_certificate.subject);
    assert!(issued_by(leaf, root));
    assert!(!issued_by(leaf, other_identity().root()));
    let constraints: BasicConstraints = extension(leaf, BASIC_CONSTRAINTS).unwrap();
    assert!(!constraints.ca);
    let usage: KeyUsage = extension(leaf, KEY_USAGE).unwrap();
    assert!(usage.0.contains(KeyUsages::DigitalSignature));
    assert!(!usage.0.contains(KeyUsages::KeyCertSign));
    let purposes: ExtendedKeyUsage = extension(leaf, EXTENDED_KEY_USAGE).unwrap();
    assert_eq!(purposes.0, [CODE_SIGNING]);
    assert!(identity().key_matches_leaf());
}

#[test]
fn the_made_up_chains_hold_at_any_clock_a_test_reads() {
    // Dates taken from the clock when a chain is first asked for would
    // start after a `now` the test read before.
    let now = SystemTime::now();
    let made_up = made_up_validity();
    for chain in [
        identity(),
        other_identity(),
        foreign_identity(),
        earlier_tool_identity(),
    ] {
        for certificate in [chain.root(), chain.leaf()] {
            // Compared as instants: a certificate holds a date before 2050
            // as UTCTime, as RFC 5280 asks.
            let validity = certificate.tbs_certificate.validity;
            assert_eq!(
                validity.not_before.to_system_time(),
                made_up.not_before.to_system_time()
            );
            assert_eq!(
                validity.not_after.to_system_time(),
                made_up.not_after.to_system_time()
            );
        }
    }
    assert!(made_up.not_before.to_system_time() <= now);
}

#[test]
fn serial_numbers_are_positive_full_length_and_differ() {
    let serials: Vec<_> = (0..8).map(|_| serial().unwrap()).collect();
    for serial in &serials {
        let bytes = serial.as_bytes();
        assert_eq!(bytes.len(), SERIAL_BYTES);
        assert_eq!(bytes[0] & 0xc0, 0x40, "{bytes:02x?}");
    }
    assert_ne!(serials[0], serials[1]);
    assert_ne!(
        identity().root().tbs_certificate.serial_number,
        identity().leaf().tbs_certificate.serial_number
    );
}

#[test]
fn production_keys_are_3072_bits() {
    assert_eq!(KEY_BITS, 3072);
}

#[test]
fn a_new_chain_is_made_kept_and_then_loaded() {
    let dir = tempdir();
    let signing = dir.path().join("Signing");
    let store = MemoryKeyStore::default();
    let (made, origin) = load_or_create_test(&signing, &store).unwrap();
    assert_eq!(origin, Origin::Created);
    assert_eq!(
        fs::read(signing.join(ROOT_FILE)).unwrap(),
        made.root().to_der().unwrap()
    );
    assert_eq!(
        fs::read(signing.join(LEAF_FILE)).unwrap(),
        made.leaf().to_der().unwrap()
    );
    assert_eq!(
        store.load().unwrap().unwrap(),
        made.key.to_pkcs8_der().unwrap().as_bytes()
    );
    let mut names: Vec<_> = fs::read_dir(&signing)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, [LEAF_FILE, ROOT_FILE]);

    let (loaded, origin) = load_or_create_test(&signing, &store).unwrap();
    assert_eq!(origin, Origin::Loaded);
    assert_eq!(loaded.root(), made.root());
    assert_eq!(loaded.leaf(), made.leaf());
}

#[test]
fn parts_that_do_not_belong_together_give_a_new_chain() {
    let keep = |dir: &Path, store: &MemoryKeyStore| load_or_create_test(dir, store).unwrap().0;
    type Damage = fn(&Path, &MemoryKeyStore);
    let cases: [(&str, Damage); 5] = [
        ("no key", |_, store| *store.key.lock().unwrap() = None),
        ("no root", |dir, _| {
            fs::remove_file(dir.join(ROOT_FILE)).unwrap()
        }),
        ("no leaf", |dir, _| {
            fs::remove_file(dir.join(LEAF_FILE)).unwrap()
        }),
        ("a damaged leaf", |dir, _| {
            fs::write(dir.join(LEAF_FILE), b"x").unwrap()
        }),
        ("another chain's key", |_, store| {
            let other = other_identity().key.to_pkcs8_der().unwrap();
            store.save(other.as_bytes()).unwrap();
        }),
    ];
    for (what, damage) in cases {
        let dir = tempdir();
        let store = MemoryKeyStore::default();
        let first = keep(dir.path(), &store);
        damage(dir.path(), &store);
        let (second, origin) = load_or_create_test(dir.path(), &store).unwrap();
        assert_eq!(origin, Origin::Created, "{what}");
        assert_ne!(second.leaf(), first.leaf(), "{what}");
        assert_eq!(
            load_or_create_test(dir.path(), &store).unwrap().1,
            Origin::Loaded,
            "{what}"
        );
    }
    let dir = tempdir();
    let store = MemoryKeyStore::default();
    keep(dir.path(), &store);
    store.save(b"not a key").unwrap();
    assert_eq!(
        load_or_create_test(dir.path(), &store).unwrap().1,
        Origin::Created
    );
}

#[test]
fn a_key_store_that_cannot_be_read_stops_rather_than_replacing_the_chain() {
    let dir = tempdir();
    let error = load_or_create_test(dir.path(), &BrokenStore).unwrap_err();
    assert!(
        matches!(&error, SigningError::KeyStore(why) if why == "locked"),
        "{error:?}"
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_key_that_cannot_be_saved_leaves_no_certificates() {
    let dir = tempdir();
    let signing = dir.path().join("Signing");
    let error = load_or_create_test(&signing, &ReadOnlyStore).unwrap_err();
    assert!(
        matches!(&error, SigningError::KeyStore(why) if why == "read-only"),
        "{error:?}"
    );
    assert!(!signing.exists());
}

#[test]
fn a_folder_that_cannot_be_made_is_an_io_error() {
    let dir = tempdir();
    let file = dir.path().join("file");
    fs::write(&file, b"").unwrap();
    let error = load_or_create_test(&file.join("Signing"), &MemoryKeyStore::default()).unwrap_err();
    assert!(
        matches!(&error, SigningError::Io { path, .. } if path == &file.join("Signing")),
        "{error:?}"
    );
}

#[test]
fn a_certificate_that_cannot_be_written_is_an_io_error_naming_it() {
    let dir = tempdir();
    fs::create_dir(dir.path().join(LEAF_FILE)).unwrap();
    fs::write(dir.path().join(LEAF_FILE).join("x"), b"").unwrap();
    let error = load_or_create_test(dir.path(), &MemoryKeyStore::default()).unwrap_err();
    assert!(
        matches!(&error, SigningError::Io { path, .. } if path == &dir.path().join(LEAF_FILE)),
        "{error:?}"
    );
}

#[test]
fn the_memory_store_keeps_the_last_key_saved() {
    let store = MemoryKeyStore::default();
    assert_eq!(store.load().unwrap(), None);
    store.save(b"one").unwrap();
    store.save(b"two").unwrap();
    assert_eq!(store.load().unwrap().as_deref(), Some(&b"two"[..]));
}

#[test]
fn debug_names_the_certificates_and_never_shows_the_key() {
    let shown = format!("{:?}", identity());
    assert_eq!(
        shown,
        format!("SigningIdentity {{ root: \"{ROOT_NAME}\", leaf: \"{LEAF_NAME}\", .. }}")
    );
}

/// A made-up "now": 2027-01-15 08:00:00 UTC.
fn t0() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_800_000_000)
}

fn window(from: SystemTime, to: SystemTime) -> Validity {
    Validity {
        not_before: Time::try_from(from).unwrap(),
        not_after: Time::try_from(to).unwrap(),
    }
}

/// Keeps `identity` in `dir` and `store` as `load_or_create` would.
fn keep(dir: &Path, store: &MemoryKeyStore, identity: &SigningIdentity) {
    store
        .save(identity.key.to_pkcs8_der().unwrap().as_bytes())
        .unwrap();
    write_certificate(&dir.join(ROOT_FILE), identity.root()).unwrap();
    write_certificate(&dir.join(LEAF_FILE), identity.leaf()).unwrap();
}

fn origin_at(dir: &Path, store: &MemoryKeyStore, now: SystemTime) -> Origin {
    load_or_create_with(dir, store, TEST_BITS, now).unwrap().1
}

#[test]
fn a_chain_is_made_valid_for_ten_years_from_the_clock_it_is_given() {
    let dir = tempdir();
    let store = MemoryKeyStore::default();
    let (made, _) = load_or_create_with(dir.path(), &store, TEST_BITS, t0()).unwrap();
    for certificate in [made.root(), made.leaf()] {
        let validity = certificate.tbs_certificate.validity;
        assert_eq!(validity.not_before.to_system_time(), t0());
        assert_eq!(validity.not_after.to_system_time(), t0() + VALIDITY);
    }
    assert_eq!(VALIDITY.as_secs(), 3650 * 86_400);
}

#[test]
fn a_chain_is_loaded_only_within_its_validity() {
    let second = Duration::from_secs(1);
    let cases = [
        ("at its start", t0(), Origin::Loaded),
        ("at its end", t0() + VALIDITY, Origin::Loaded),
        ("a second before it starts", t0() - second, Origin::Created),
        (
            "a second after it ends",
            t0() + VALIDITY + second,
            Origin::Created,
        ),
    ];
    for (when, now, expected) in cases {
        let dir = tempdir();
        let store = MemoryKeyStore::default();
        load_or_create_with(dir.path(), &store, TEST_BITS, t0()).unwrap();
        assert_eq!(origin_at(dir.path(), &store, now), expected, "{when}");
    }
}

#[test]
fn a_chain_whose_root_or_leaf_alone_has_expired_is_replaced() {
    let past = window(t0() - VALIDITY * 2, t0() - VALIDITY);
    let current = window(t0(), t0() + VALIDITY);
    for (which, root, leaf) in [("root", past, current), ("leaf", current, past)] {
        let identity = SigningIdentity::create_with(TEST_BITS, root, leaf).unwrap();
        let dir = tempdir();
        let store = MemoryKeyStore::default();
        keep(dir.path(), &store, &identity);
        assert_eq!(
            origin_at(dir.path(), &store, t0()),
            Origin::Created,
            "{which}"
        );
    }
    let identity = SigningIdentity::create_with(TEST_BITS, current, current).unwrap();
    let dir = tempdir();
    let store = MemoryKeyStore::default();
    keep(dir.path(), &store, &identity);
    assert_eq!(origin_at(dir.path(), &store, t0()), Origin::Loaded);
}

#[test]
fn a_root_that_did_not_issue_the_leaf_is_replaced() {
    let now = SystemTime::now();
    // Another chain's root, with the same name but another key.
    let dir = tempdir();
    let store = MemoryKeyStore::default();
    keep(dir.path(), &store, identity());
    write_certificate(&dir.path().join(ROOT_FILE), other_identity().root()).unwrap();
    assert_eq!(origin_at(dir.path(), &store, now), Origin::Created);

    // The right key under another name.
    let dir = tempdir();
    let store = MemoryKeyStore::default();
    keep(dir.path(), &store, identity());
    let mut renamed = identity().root().clone();
    renamed.tbs_certificate.subject = Name::from_str("CN=Someone Else").unwrap();
    write_certificate(&dir.path().join(ROOT_FILE), &renamed).unwrap();
    assert_eq!(origin_at(dir.path(), &store, now), Origin::Created);

    let dir = tempdir();
    let store = MemoryKeyStore::default();
    keep(dir.path(), &store, identity());
    assert_eq!(origin_at(dir.path(), &store, now), Origin::Loaded);
}

//! The trusted root in copies of user.reg written by hand in Wine's shape,
//! in a temporary folder; never a real bottle. Certificates are throwaway.

use super::*;
use crate::signing::testing::{identity, other_identity};
use crate::testing::tempdir;

const USER_REG: &str = "WINE REGISTRY Version 2
;; All keys relative to REGISTRY\\\\User\\\\S-1-5-21-0-0-0-1000

#arch=win64

[Environment] 1794223111
#time=1dc5e2f0a1b2c3e
\"TEMP\"=\"C:\\\\temp\"
";

struct Bottle {
    _dir: tempfile::TempDir,
    trust: RootTrust,
}

fn bottle(user_reg: Option<&str>) -> Bottle {
    let dir = tempdir();
    let trust = RootTrust {
        user_reg: dir.path().join("bottle").join("user.reg"),
        added_record: dir.path().join("keep").join("trusted-roots"),
    };
    fs::create_dir_all(trust.user_reg.parent().unwrap()).unwrap();
    if let Some(text) = user_reg {
        fs::write(&trust.user_reg, text).unwrap();
    }
    Bottle { _dir: dir, trust }
}

fn root() -> &'static Certificate {
    identity().root()
}

fn text(trust: &RootTrust) -> String {
    fs::read_to_string(&trust.user_reg).unwrap()
}

fn key_name(certificate: &Certificate) -> String {
    format!(r"{ROOT_STORE}\{}", thumbprint(certificate).unwrap())
}

/// The key the scripts would have added for `certificate`.
fn foreign_key(certificate: &Certificate) -> String {
    let der = certificate.to_der().unwrap();
    let mut file = RegFile::parse(USER_REG.as_bytes());
    let mut lines = vec![TIME_LINE.to_owned()];
    lines.extend(hex_lines(BLOB, &blob(&der).unwrap()));
    file.append_key(&key_name(certificate), &lines);
    String::from_utf8(file.bytes()).unwrap()
}

#[test]
fn the_thumbprint_is_the_upper_case_sha1_of_the_certificate() {
    let der = root().to_der().unwrap();
    let thumbprint = thumbprint(root()).unwrap();
    assert_eq!(thumbprint.len(), 40);
    assert!(
        thumbprint
            .chars()
            .all(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
    );
    assert_eq!(thumbprint, hex_upper(&Sha1::digest(&der)));
    assert_ne!(
        thumbprint,
        crate::certstore::thumbprint(other_identity().root()).unwrap()
    );
}

/// FIPS 180 SHA-1 examples: one block, and two blocks.
#[test]
fn the_thumbprint_is_sha1_as_fips_180_defines_it() {
    for (input, expected) in [
        (&b"abc"[..], "A9993E364706816ABA3E25717850C26C9CD0D89D"),
        (
            &b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"[..],
            "84983E441C3BD26EBAAE4AA1F95129E5E54670F1",
        ),
    ] {
        assert_eq!(der_thumbprint(input), expected);
    }
}

#[test]
fn the_blob_holds_the_thumbprint_then_the_certificate_as_windows_stores_them() {
    let der = root().to_der().unwrap();
    let blob = blob(&der).unwrap();
    let sha1 = Sha1::digest(&der);
    let mut expected = vec![3, 0, 0, 0, 1, 0, 0, 0, 20, 0, 0, 0];
    expected.extend_from_slice(&sha1);
    expected.extend_from_slice(&[32, 0, 0, 0, 1, 0, 0, 0]);
    expected.extend_from_slice(&(der.len() as u32).to_le_bytes());
    expected.extend_from_slice(&der);
    assert_eq!(blob, expected);
    assert_eq!(certificate_in(&blob), Some(&der[..]));
}

#[test]
fn the_certificate_is_found_among_other_properties_and_never_past_the_end() {
    let der = root().to_der().unwrap();
    let mut extra = vec![0x14, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 0xaa, 0xbb];
    extra.extend(blob(&der).unwrap());
    assert_eq!(certificate_in(&extra), Some(&der[..]));
    let whole = blob(&der).unwrap();
    for cut in [1, 11, whole.len() - 1] {
        assert_eq!(certificate_in(&whole[..cut]), None, "{cut}");
    }
    let mut trailing = whole.clone();
    trailing.push(0);
    assert_eq!(certificate_in(&trailing), None);
    assert_eq!(certificate_in(&whole[..PROPERTY_HEADER + 20]), None);
    let mut huge = whole.clone();
    huge[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(certificate_in(&huge), None);
}

#[test]
fn the_root_is_added_as_a_key_of_the_root_store_and_recorded() {
    let bottle = bottle(Some(USER_REG));
    let trust = &bottle.trust;
    assert_eq!(trust.state(root()), FileState::Original);
    let report = trust.set(root());
    assert_eq!(report.label, TRUSTED_ROOT);
    assert_eq!(report.path, trust.user_reg);
    assert_eq!(
        (report.before, report.after, report.outcome),
        (FileState::Original, FileState::Patched, Outcome::Patched)
    );
    assert_eq!(text(trust), foreign_key(root()));
    assert!(text(trust).starts_with(USER_REG));
    assert_eq!(
        fs::read_to_string(&trust.added_record).unwrap(),
        format!("{}\n", thumbprint(root()).unwrap())
    );
}

#[test]
fn a_root_already_trusted_is_left_as_it_is() {
    let bottle = bottle(Some(USER_REG));
    let trust = &bottle.trust;
    trust.set(root());
    let after_first = text(trust);
    let report = trust.set(root());
    assert_eq!(report.outcome, Outcome::Unchanged);
    assert_eq!(report.after, FileState::Patched);
    assert_eq!(text(trust), after_first);
}

#[test]
fn a_root_someone_else_added_is_theirs_and_stays() {
    let bottle = bottle(Some(&foreign_key(root())));
    let trust = &bottle.trust;
    let theirs = FileState::OwnValues {
        keys: vec![thumbprint(root()).unwrap()],
    };
    assert_eq!(trust.state(root()), theirs);
    assert_eq!(trust.set(root()).outcome, Outcome::Unchanged);
    assert!(!trust.added_record.exists());
    let report = trust.unset(root());
    assert_eq!((report.outcome, report.after), (Outcome::Unchanged, theirs));
    assert_eq!(text(trust), foreign_key(root()));
}

#[test]
fn removal_gives_back_the_file_as_it_was_and_forgets_the_record() {
    let bottle = bottle(Some(USER_REG));
    let trust = &bottle.trust;
    trust.set(root());
    let report = trust.unset(root());
    assert_eq!(
        (report.before, report.after, report.outcome),
        (FileState::Patched, FileState::Original, Outcome::Removed)
    );
    assert_eq!(text(trust), USER_REG);
    assert!(!trust.added_record.exists());
    assert_eq!(trust.unset(root()).outcome, Outcome::Unchanged);
}

/// A user.reg and record as an earlier run left them: a key added by this
/// engine for each of `added`, on top of `text`.
fn trusted_before(trust: &RootTrust, text: &str, added: &[&Certificate]) {
    let mut file = RegFile::parse(text.as_bytes());
    let mut record = String::new();
    for certificate in added {
        let mut lines = vec![TIME_LINE.to_owned()];
        lines.extend(hex_lines(
            BLOB,
            &blob(&certificate.to_der().unwrap()).unwrap(),
        ));
        file.append_key(&key_name(certificate), &lines);
        record.push_str(&format!("{}\n", thumbprint(certificate).unwrap()));
    }
    file.write(&trust.user_reg).unwrap();
    fs::create_dir_all(trust.added_record.parent().unwrap()).unwrap();
    fs::write(&trust.added_record, record).unwrap();
}

fn record(trust: &RootTrust) -> Option<String> {
    fs::read_to_string(&trust.added_record).ok()
}

#[test]
fn every_root_this_engine_added_is_removed_even_an_earlier_one() {
    let bottle = bottle(None);
    let trust = &bottle.trust;
    trusted_before(trust, USER_REG, &[other_identity().root(), root()]);
    assert_eq!(trust.unset(root()).outcome, Outcome::Removed);
    assert_eq!(text(trust), USER_REG);
    assert_eq!(record(trust), None);
}

#[test]
fn a_new_root_takes_the_place_of_the_earlier_one_this_engine_added() {
    let bottle = bottle(Some(USER_REG));
    let trust = &bottle.trust;
    trust.set(other_identity().root());
    let report = trust.set(root());
    assert_eq!(
        (report.before, report.after, report.outcome),
        (FileState::Original, FileState::Patched, Outcome::Patched)
    );
    assert_eq!(text(trust), foreign_key(root()));
    assert_eq!(
        record(trust),
        Some(format!("{}\n", thumbprint(root()).unwrap()))
    );
}

#[test]
fn an_earlier_root_goes_even_when_the_current_one_is_trusted_already() {
    // As a run that made a new chain and stopped before the bottles left it.
    let bottle = bottle(None);
    let trust = &bottle.trust;
    trusted_before(trust, USER_REG, &[other_identity().root(), root()]);
    let report = trust.set(root());
    assert_eq!(
        (report.before, report.after, report.outcome),
        (FileState::Patched, FileState::Patched, Outcome::Patched)
    );
    assert_eq!(text(trust), foreign_key(root()));
    assert_eq!(
        record(trust),
        Some(format!("{}\n", thumbprint(root()).unwrap()))
    );
    assert_eq!(trust.set(root()).outcome, Outcome::Unchanged);
}

#[test]
fn an_earlier_root_goes_beside_a_current_root_someone_else_added() {
    let bottle = bottle(None);
    let trust = &bottle.trust;
    trusted_before(trust, &foreign_key(root()), &[other_identity().root()]);
    let report = trust.set(root());
    assert_eq!(report.outcome, Outcome::Patched);
    assert_eq!(text(trust), foreign_key(root()));
    assert_eq!(record(trust), None);
}

#[test]
fn an_earlier_key_whose_certificate_changed_stays_and_is_forgotten() {
    let bottle = bottle(None);
    let trust = &bottle.trust;
    let earlier = other_identity().root();
    trusted_before(trust, USER_REG, &[earlier]);
    // The earlier root's key now holds another certificate: not ours.
    let changed = text(trust).replace(
        &hex_lines(BLOB, &blob(&earlier.to_der().unwrap()).unwrap()).join("\n"),
        &hex_lines(BLOB, &blob(&root().to_der().unwrap()).unwrap()).join("\n"),
    );
    assert_ne!(changed, text(trust));
    fs::write(&trust.user_reg, &changed).unwrap();
    let report = trust.set(root());
    assert_eq!(report.outcome, Outcome::Patched);
    assert!(text(trust).starts_with(&changed));
    assert_eq!(
        record(trust),
        Some(format!("{}\n", thumbprint(root()).unwrap()))
    );
}

#[test]
fn a_key_wine_saved_again_is_still_recognised_and_removed() {
    let bottle = bottle(Some(USER_REG));
    let trust = &bottle.trust;
    trust.set(root());
    // Wine stamps the key, writes its time and may wrap the data anew.
    let name = key_name(root()).replace('\\', "\\\\");
    let saved = text(trust)
        .replace(
            &format!("[{name}] 0"),
            &format!("[{}] 1794223111", name.to_lowercase()),
        )
        .replace(TIME_LINE, "#time=19db1ded53e8000")
        .replace(",\\\n  ", ",\\\n    ");
    fs::write(&trust.user_reg, &saved).unwrap();
    assert_eq!(trust.state(root()), FileState::Patched);
    assert_eq!(trust.unset(root()).outcome, Outcome::Removed);
    assert_eq!(text(trust), USER_REG);
}

#[test]
fn a_key_whose_certificate_changed_is_no_longer_this_engine_s() {
    let bottle = bottle(Some(USER_REG));
    let trust = &bottle.trust;
    trust.set(root());
    let name = key_name(root());
    let other_der = other_identity().root().to_der().unwrap();
    let mut file = RegFile::read(&trust.user_reg).unwrap().unwrap();
    let key = file.key(&name).unwrap();
    file.remove_key(&key);
    let mut lines = vec![TIME_LINE.to_owned()];
    lines.extend(hex_lines(BLOB, &blob(&other_der).unwrap()));
    file.append_key(&name, &lines);
    file.write(&trust.user_reg).unwrap();
    let changed = text(trust);

    let theirs = FileState::OwnValues {
        keys: vec![thumbprint(root()).unwrap()],
    };
    assert_eq!(trust.state(root()), theirs);
    let report = trust.unset(root());
    assert_eq!(report.outcome, Outcome::Unchanged);
    assert_eq!(text(trust), changed);
    assert!(!trust.added_record.exists());
}

#[test]
fn a_key_without_a_readable_blob_is_not_removed() {
    for blob_lines in [
        vec![],
        vec!["\"Blob\"=hex:zz".to_owned()],
        vec!["\"Blob\"=hex:01,02".to_owned()],
    ] {
        let bottle = bottle(Some(USER_REG));
        let trust = &bottle.trust;
        let mut file = RegFile::parse(USER_REG.as_bytes());
        file.append_key(&key_name(root()), &blob_lines);
        file.write(&trust.user_reg).unwrap();
        fs::create_dir_all(trust.added_record.parent().unwrap()).unwrap();
        fs::write(
            &trust.added_record,
            format!("{}\n", thumbprint(root()).unwrap()),
        )
        .unwrap();
        let before = text(trust);
        assert!(
            matches!(trust.state(root()), FileState::OwnValues { .. }),
            "{blob_lines:?}"
        );
        assert_eq!(
            trust.unset(root()).outcome,
            Outcome::Unchanged,
            "{blob_lines:?}"
        );
        assert_eq!(text(trust), before);
    }
}

#[test]
fn a_bottle_without_user_reg_is_missing_and_never_given_one() {
    let bottle = bottle(None);
    let trust = &bottle.trust;
    assert_eq!(trust.state(root()), FileState::Missing);
    let report = trust.set(root());
    assert_eq!(
        (report.outcome, report.after),
        (Outcome::Unchanged, FileState::Missing)
    );
    assert!(!trust.user_reg.exists());
    assert!(!trust.added_record.exists());

    fs::create_dir_all(trust.added_record.parent().unwrap()).unwrap();
    fs::write(&trust.added_record, "ABC\n").unwrap();
    assert_eq!(trust.unset(root()).outcome, Outcome::Unchanged);
    assert!(!trust.added_record.exists());
    assert!(!trust.user_reg.exists());
}

#[test]
fn files_that_cannot_be_read_are_reported_and_left_alone() {
    let bottle = bottle(None);
    let trust = &bottle.trust;
    fs::create_dir(&trust.user_reg).unwrap();
    assert!(matches!(
        trust.state(root()),
        FileState::Unrecognised { .. }
    ));
    assert!(matches!(trust.unset(root()).outcome, Outcome::Unchanged));

    let bottle = self::bottle(Some(USER_REG));
    let trust = &bottle.trust;
    fs::create_dir_all(&trust.added_record).unwrap();
    assert!(matches!(trust.set(root()).outcome, Outcome::Failed { .. }));
    assert!(matches!(
        trust.unset(root()).outcome,
        Outcome::Failed { .. }
    ));
    assert_eq!(text(trust), USER_REG);
}

#[test]
fn a_record_that_cannot_be_written_stops_before_user_reg_changes() {
    let bottle = bottle(Some(USER_REG));
    let trust = &bottle.trust;
    let blocker = trust.added_record.parent().unwrap();
    fs::write(blocker, b"").unwrap();
    let report = trust.set(root());
    assert!(
        matches!(report.outcome, Outcome::Failed { .. }),
        "{report:?}"
    );
    assert_eq!(text(trust), USER_REG);
}

#[test]
fn status_reports_without_changing_anything() {
    let bottle = bottle(Some(USER_REG));
    let trust = &bottle.trust;
    let report = trust.status(root());
    assert_eq!(
        (report.before, report.after, report.outcome),
        (FileState::Original, FileState::Original, Outcome::Unchanged)
    );
    assert_eq!(text(trust), USER_REG);
}

//! Engine behaviour on small made-up Mach-O images.

use super::testing::{FakeSigner, VENDOR};
use super::*;
use crate::macho::testing::{TEXT_OFFSET, image};
use crate::report::WRITTEN_AGAIN_UNCHANGED;
use crate::testing::tempdir;
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime};
use tempfile::TempDir;

/// The site found by the code around it, between [`BEFORE_A`] and
/// [`AFTER_A`].
const CONTEXT_SITE: usize = 8;
const BEFORE_A: &[u8; 4] = b"CTXA";
const AFTER_A: &[u8; 4] = b"ENDA";
const UNIQUE_SITE: usize = 32;
const ORIG_A: [u8; 4] = [1, 2, 3, 4];
const CURR_A: [u8; 4] = [9, 9, 9, 9];
const EARL_A: [u8; 4] = [7, 7, 7, 7];

/// A site of `__text` between `before` and `after`.
fn around(before: &[u8], after: &[u8]) -> Locator {
    Locator::Context {
        segment: "__TEXT",
        section: "__text",
        before: Pattern::exact(before),
        after: Pattern::exact(after),
    }
}

fn sites() -> Vec<Site> {
    vec![
        Site::new(
            "in context",
            around(BEFORE_A, AFTER_A),
            Pattern::exact(&ORIG_A),
            CURR_A.to_vec(),
            vec![Some(EARL_A.to_vec())],
        ),
        Site::new(
            "searched",
            Locator::Unique,
            Pattern::exact(b"ORIG"),
            b"CURR".to_vec(),
            vec![Some(b"EARL".to_vec())],
        ),
    ]
}

/// An image with `a` at the site in context and `b` at the searched one;
/// `variant` changes a byte outside both, making another build.
fn build(a: &[u8; 4], b: &[u8; 4], variant: u8, signature: &[u8]) -> Vec<u8> {
    let mut text = vec![0u8; 64];
    text[CONTEXT_SITE - 4..CONTEXT_SITE].copy_from_slice(BEFORE_A);
    text[CONTEXT_SITE..CONTEXT_SITE + 4].copy_from_slice(a);
    text[CONTEXT_SITE + 4..CONTEXT_SITE + 8].copy_from_slice(AFTER_A);
    text[UNIQUE_SITE..UNIQUE_SITE + 4].copy_from_slice(b);
    text[60] = variant;
    image(&text, signature)
}

fn original() -> Vec<u8> {
    build(&ORIG_A, b"ORIG", 0, b"vendor signature")
}

fn patched() -> Vec<u8> {
    build(&CURR_A, b"CURR", 0, b"adhoc")
}

struct Setup {
    _dir: TempDir,
    target: Target,
}

impl Setup {
    /// A binary in a bundle, signed as the bundle, with a CodeResources
    /// beside it: the D3DMetal shape.
    fn new(installed: &[u8]) -> Setup {
        Setup::make(installed, true)
    }

    /// A plain library signed on its own: the winemac.so shape.
    fn plain(installed: &[u8]) -> Setup {
        Setup::make(installed, false)
    }

    fn make(installed: &[u8], bundle: bool) -> Setup {
        let dir = tempdir();
        let root = dir.path();
        let files = |folder: &str| Files {
            binary: root.join(folder).join("lib.so"),
            companions: if bundle {
                vec![root.join(folder).join("CodeResources")]
            } else {
                vec![]
            },
        };
        let target = Target {
            label: "lib.so".into(),
            installed: files("app"),
            sign_path: if bundle {
                root.join("app")
            } else {
                root.join("app/lib.so")
            },
            layouts: vec![sites()],
            keep: files("keep"),
            legacy: vec![files("legacy")],
        };
        fs::create_dir_all(root.join("app")).unwrap();
        fs::write(&target.installed.binary, installed).unwrap();
        for companion in &target.installed.companions {
            fs::write(companion, b"vendor resources").unwrap();
        }
        Setup { _dir: dir, target }
    }

    fn installed(&self) -> Vec<u8> {
        fs::read(&self.target.installed.binary).unwrap()
    }

    fn companion(&self) -> Vec<u8> {
        fs::read(&self.target.installed.companions[0]).unwrap()
    }

    fn kept(&self) -> Option<Vec<u8>> {
        fs::read(&self.target.keep.binary).ok()
    }

    fn put_kept(&self, files: &Files, binary: &[u8]) {
        fs::create_dir_all(files.binary.parent().unwrap()).unwrap();
        fs::write(&files.binary, binary).unwrap();
        for companion in &files.companions {
            fs::write(companion, b"vendor resources").unwrap();
        }
    }
}

fn state_of(data: Vec<u8>) -> FileState {
    Inspection::of(data, &sites()).state
}

#[test]
fn original_patched_earlier_and_partial_are_told_apart() {
    assert_eq!(state_of(original()), FileState::Original);
    assert_eq!(state_of(patched()), FileState::Patched);
    assert_eq!(
        state_of(build(&EARL_A, b"EARL", 0, b"")),
        FileState::PatchedEarlierIdentity
    );
    assert_eq!(
        state_of(build(&EARL_A, b"CURR", 0, b"")),
        FileState::PatchedEarlierIdentity
    );
    assert_eq!(
        state_of(build(&CURR_A, b"ORIG", 0, b"")),
        FileState::PartlyPatched
    );
}

#[test]
fn unknown_bytes_at_a_site_are_unrecognised() {
    assert!(matches!(
        state_of(build(&[1, 2, 3, 5], b"ORIG", 0, b"")),
        FileState::Unrecognised { .. }
    ));
}

#[test]
fn unknown_bytes_at_a_site_name_the_site() {
    let FileState::Unrecognised { reason, site } = state_of(build(&[1, 2, 3, 5], b"ORIG", 0, b""))
    else {
        panic!("judged unknown bytes at a site");
    };
    assert!(reason.starts_with("in context: "), "{reason}");
    assert_eq!(site.as_deref(), Some("in context"));
}

#[test]
fn a_file_unknown_before_any_site_is_looked_for_names_none() {
    assert_eq!(
        state_of(b"not a mach-o file".to_vec()),
        FileState::Unrecognised {
            reason: match state_of(b"not a mach-o file".to_vec()) {
                FileState::Unrecognised { reason, .. } => reason,
                other => panic!("judged a file that is not Mach-O: {other:?}"),
            },
            site: None,
        }
    );
}

#[test]
fn a_file_that_is_not_mach_o_is_unrecognised() {
    assert!(matches!(
        state_of(b"not a mach-o file".to_vec()),
        FileState::Unrecognised { .. }
    ));
}

#[test]
fn a_searched_site_found_twice_is_unrecognised() {
    let mut data = original();
    data[TEXT_OFFSET + 40..TEXT_OFFSET + 44].copy_from_slice(b"CURR");
    let FileState::Unrecognised { reason, .. } = state_of(data) else {
        panic!("accepted a site found twice");
    };
    assert!(reason.contains("found 2 times"), "{reason}");
}

#[test]
fn a_searched_site_absent_is_unrecognised() {
    assert!(matches!(
        state_of(build(&ORIG_A, b"XXXX", 0, b"")),
        FileState::Unrecognised { .. }
    ));
}

#[test]
fn earlier_entry_equal_to_the_original_counts_as_earlier_beside_patched_sites() {
    // An earlier tool that left a site alone: its entry there is the original.
    let sites = vec![
        Site::new(
            "changed",
            around(BEFORE_A, AFTER_A),
            Pattern::exact(&ORIG_A),
            CURR_A.to_vec(),
            vec![Some(EARL_A.to_vec())],
        ),
        Site::new(
            "left alone",
            Locator::Unique,
            Pattern::exact(b"ORIG"),
            b"CURR".to_vec(),
            vec![None],
        ),
    ];
    let state = |a, b| Inspection::of(build(a, b, 0, b""), &sites).state;
    assert_eq!(state(&EARL_A, b"ORIG"), FileState::PatchedEarlierIdentity);
    assert_eq!(state(&ORIG_A, b"ORIG"), FileState::Original);
    assert_eq!(state(&CURR_A, b"ORIG"), FileState::PartlyPatched);
}

#[test]
fn apply_patches_keeps_the_original_and_signs() {
    let s = Setup::new(&original());
    let signer = FakeSigner::default();
    let report = apply(&s.target, &signer);
    assert_eq!(report.before, FileState::Original);
    assert_eq!(report.outcome, Outcome::Patched);
    assert_eq!(report.after, FileState::Patched);
    assert_eq!(signer.signed.load(Ordering::SeqCst), 1);
    assert_eq!(s.kept(), Some(original()));
    assert_eq!(
        fs::read(&s.target.keep.companions[0]).unwrap(),
        b"vendor resources"
    );
}

#[test]
fn second_apply_redoes_the_patch_and_says_nothing_differs() {
    for s in [Setup::new(&original()), Setup::plain(&original())] {
        let signer = FakeSigner::default();
        apply(&s.target, &signer);
        let before = s.installed();
        let report = apply(&s.target, &signer);
        assert_eq!(report.before, FileState::Patched);
        assert_eq!(report.outcome, Outcome::Unchanged);
        assert_eq!(report.after, FileState::Patched);
        assert_eq!(report.note.as_deref(), Some(WRITTEN_AGAIN_UNCHANGED));
        assert_eq!(s.installed(), before);
        // Done again all the same: written and signed a second time.
        assert_eq!(signer.signed.load(Ordering::SeqCst), 2);
        assert_eq!(s.kept(), Some(original()));
    }
}

/// A signer that already signed `patched()`, so it reads as Patched rather
/// than unsigned.
fn signed_patched() -> FakeSigner {
    let signer = FakeSigner::default();
    signer.contents.lock().unwrap().push(patched());
    signer
}

#[test]
fn a_patched_file_is_redone_from_its_kept_original() {
    let s = Setup::new(&patched());
    s.put_kept(&s.target.keep, &original());
    let signer = signed_patched();
    let report = apply(&s.target, &signer);
    assert_eq!(report.before, FileState::Patched);
    assert_eq!(report.outcome, Outcome::Patched);
    assert_eq!(report.after, FileState::Patched);
    assert_eq!(report.note, None);
    assert_eq!(s.installed(), build(&CURR_A, b"CURR", 0, VENDOR));
    assert_eq!(s.companion(), b"rewritten by signing");
    assert_eq!(signer.signed.load(Ordering::SeqCst), 1);
    assert_eq!(s.kept(), Some(original()));
}

#[test]
fn a_patched_file_is_redone_from_an_original_an_earlier_version_kept() {
    let s = Setup::new(&patched());
    s.put_kept(&s.target.legacy[0], &original());
    let report = apply(&s.target, &signed_patched());
    assert_eq!(report.outcome, Outcome::Patched);
    assert_eq!(report.note, None);
    assert_eq!(s.installed(), build(&CURR_A, b"CURR", 0, VENDOR));
}

#[test]
fn a_patched_file_without_a_kept_original_is_redone_from_itself() {
    for s in [Setup::new(&patched()), Setup::plain(&patched())] {
        let signer = signed_patched();
        let report = apply(&s.target, &signer);
        assert_eq!(report.before, FileState::Patched);
        assert_eq!(report.outcome, Outcome::Unchanged);
        assert_eq!(report.after, FileState::Patched);
        assert_eq!(report.note.as_deref(), Some(WRITTEN_AGAIN_UNCHANGED));
        assert_eq!(s.installed(), patched());
        assert_eq!(signer.signed.load(Ordering::SeqCst), 1);
        assert_eq!(s.kept(), None);
    }
}

#[test]
fn a_redo_from_itself_that_signs_differently_says_where_it_came_from() {
    let s = Setup::plain(&patched());
    let signer = FakeSigner {
        restamps: true,
        ..signed_patched()
    };
    let report = apply(&s.target, &signer);
    assert_eq!(report.outcome, Outcome::Patched);
    assert_eq!(report.note.as_deref(), Some(REDONE_FROM_INSTALLED));
    assert_ne!(s.installed(), patched());
}

#[test]
fn a_kept_original_of_another_build_is_not_used_to_redo_a_patch() {
    let other = build(&ORIG_A, b"ORIG", 1, VENDOR);
    let s = Setup::new(&patched());
    s.put_kept(&s.target.keep, &other);
    let report = apply(&s.target, &signed_patched());
    // Redone from the installed file, so it ends as it was.
    assert_eq!(report.outcome, Outcome::Unchanged);
    assert_eq!(s.installed(), patched());
    assert_eq!(s.kept(), Some(other));
}

#[test]
fn a_redo_that_cannot_be_signed_leaves_the_file_as_it_was() {
    for kept in [true, false] {
        for s in [Setup::new(&patched()), Setup::plain(&patched())] {
            if kept {
                s.put_kept(&s.target.keep, &original());
            }
            let signer = FakeSigner {
                fail: true,
                ..signed_patched()
            };
            let report = apply(&s.target, &signer);
            assert!(
                matches!(report.outcome, Outcome::Failed { .. }),
                "{report:?}"
            );
            assert_eq!(report.note, None);
            assert_eq!(report.after, FileState::Patched);
            assert_eq!(s.installed(), patched());
        }
    }
}

#[test]
fn an_original_kept_already_is_not_written_again() {
    let s = Setup::new(&original());
    s.put_kept(&s.target.keep, &original());
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
    fs::File::options()
        .write(true)
        .open(&s.target.keep.binary)
        .unwrap()
        .set_modified(old)
        .unwrap();
    apply(&s.target, &FakeSigner::default());
    let modified = fs::metadata(&s.target.keep.binary)
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(modified, old);
}

#[test]
fn a_kept_original_of_another_build_is_never_overwritten() {
    let other = build(&ORIG_A, b"ORIG", 1, VENDOR);
    let s = Setup::new(&original());
    s.put_kept(&s.target.keep, &other);
    let report = apply(&s.target, &FakeSigner::default());
    let Outcome::Refused { reason } = report.outcome else {
        panic!("patched without keeping its original: {report:?}");
    };
    assert!(reason.contains("another build"), "{reason}");
    assert_eq!(s.kept(), Some(other));
    assert_eq!(s.installed(), original());
}

#[test]
fn a_kept_file_holding_patched_bytes_is_replaced() {
    let partly = build(&CURR_A, b"ORIG", 0, b"adhoc");
    let earlier = build(&EARL_A, b"EARL", 0, b"adhoc");
    for kept in [patched(), partly, earlier] {
        let s = Setup::new(&original());
        s.put_kept(&s.target.keep, &kept);
        let report = apply(&s.target, &FakeSigner::default());
        assert_eq!(report.outcome, Outcome::Patched, "{:?}", state_of(kept));
        assert_eq!(s.kept(), Some(original()), "{:?}", state_of(kept));
    }
}

#[test]
fn a_kept_file_the_engine_does_not_recognise_is_never_overwritten() {
    let unknown = build(&ORIG_A, b"NONE", 0, VENDOR);
    assert!(matches!(
        state_of(unknown.clone()),
        FileState::Unrecognised { .. }
    ));
    let s = Setup::new(&original());
    s.put_kept(&s.target.keep, &unknown);
    let kept_companion = &s.target.keep.companions[0];
    fs::write(kept_companion, b"its own resources").unwrap();
    let report = apply(&s.target, &FakeSigner::default());
    let Outcome::Refused { reason } = report.outcome else {
        panic!("patched over a kept file it does not know: {report:?}");
    };
    assert!(
        reason.starts_with(&s.target.keep.binary.display().to_string())
            && reason.contains("may be another build's original")
            && reason.ends_with("Move it elsewhere, then try again."),
        "{reason}"
    );
    assert_eq!(s.kept(), Some(unknown));
    assert_eq!(fs::read(kept_companion).unwrap(), b"its own resources");
    assert_eq!(s.installed(), original());
}

#[test]
fn partly_patched_file_without_a_kept_original_is_not_kept() {
    let s = Setup::new(&build(&CURR_A, b"ORIG", 0, b"adhoc"));
    let report = apply(&s.target, &FakeSigner::default());
    assert_eq!(report.before, FileState::PartlyPatched);
    assert_eq!(report.outcome, Outcome::Patched);
    assert_eq!(s.kept(), None);
}

#[test]
fn patched_file_whose_signature_fails_is_told_apart() {
    let s = Setup::new(&patched());
    let report = status(&s.target, &FakeSigner::default());
    assert_eq!(report.before, FileState::PatchedUnsigned);
}

#[test]
fn apply_signs_a_patched_file_whose_signature_fails() {
    for s in [Setup::new(&patched()), Setup::plain(&patched())] {
        let signer = FakeSigner::default();
        let report = apply(&s.target, &signer);
        assert_eq!(report.before, FileState::PatchedUnsigned);
        assert_eq!(report.outcome, Outcome::Resigned);
        assert_eq!(report.after, FileState::Patched);
        assert_eq!(s.installed(), patched());
        assert_eq!(s.kept(), None);
    }
}

#[test]
fn plain_file_is_signed_as_a_copy_under_its_own_name() {
    let s = Setup::plain(&original());
    let signer = FakeSigner::default();
    let report = apply(&s.target, &signer);
    assert_eq!(report.outcome, Outcome::Patched);
    assert_eq!(report.after, FileState::Patched);
    assert_eq!(
        *signer.identifiers.lock().unwrap(),
        vec![Some("lib".to_owned())]
    );
    assert!(!crate::fsx::temp_path(&s.target.installed.binary).exists());
}

#[test]
fn plain_file_that_cannot_be_signed_is_never_replaced() {
    let s = Setup::plain(&original());
    let signer = FakeSigner {
        fail: true,
        ..FakeSigner::default()
    };
    let report = apply(&s.target, &signer);
    assert!(matches!(report.outcome, Outcome::Failed { .. }));
    assert_eq!(s.installed(), original());
    assert!(!crate::fsx::temp_path(&s.target.installed.binary).exists());
}

#[test]
fn partly_patched_file_is_completed_and_never_kept() {
    let s = Setup::new(&build(&CURR_A, b"ORIG", 0, b"adhoc"));
    s.put_kept(&s.target.keep, &original());
    let report = apply(&s.target, &FakeSigner::default());
    assert_eq!(report.before, FileState::PartlyPatched);
    assert_eq!(report.after, FileState::Patched);
    assert_eq!(s.kept(), Some(original()));
}

#[test]
fn earlier_identity_moves_to_current_and_nothing_is_kept() {
    let s = Setup::new(&build(&EARL_A, b"EARL", 0, b"adhoc"));
    let report = apply(&s.target, &FakeSigner::default());
    assert_eq!(report.before, FileState::PatchedEarlierIdentity);
    assert_eq!(report.outcome, Outcome::Patched);
    assert_eq!(report.after, FileState::Patched);
    assert_eq!(s.kept(), None);
}

#[test]
fn unrecognised_file_is_refused_and_not_written() {
    let other = build(&[0xAA; 4], b"ORIG", 0, b"");
    let s = Setup::new(&other);
    let signer = FakeSigner::default();
    let report = apply(&s.target, &signer);
    assert!(matches!(report.outcome, Outcome::Refused { .. }));
    assert_eq!(s.installed(), other);
    assert_eq!(s.kept(), None);
    assert_eq!(signer.signed.load(Ordering::SeqCst), 0);
}

#[test]
fn missing_file_is_reported_and_skipped() {
    let s = Setup::new(&original());
    fs::remove_file(&s.target.installed.binary).unwrap();
    let report = apply(&s.target, &FakeSigner::default());
    assert_eq!(report.before, FileState::Missing);
    assert_eq!(report.outcome, Outcome::Unchanged);
}

#[test]
fn failed_signing_puts_binary_and_companion_back() {
    let s = Setup::new(&original());
    let signer = FakeSigner {
        fail: true,
        ..FakeSigner::default()
    };
    let report = apply(&s.target, &signer);
    assert!(matches!(report.outcome, Outcome::Failed { .. }));
    assert_eq!(s.installed(), original());
    assert_eq!(s.companion(), b"vendor resources");
    assert_eq!(report.after, FileState::Original);
}

#[test]
fn restore_puts_the_original_and_companion_back() {
    let s = Setup::new(&original());
    let signer = FakeSigner::default();
    apply(&s.target, &signer);
    assert_eq!(s.companion(), b"rewritten by signing");
    let report = restore(&s.target, &signer);
    assert_eq!(
        report.outcome,
        Outcome::Restored {
            signature_verified: true
        }
    );
    assert_eq!(s.installed(), original());
    assert_eq!(s.companion(), b"vendor resources");
    assert_eq!(restore(&s.target, &signer).outcome, Outcome::Unchanged);
}

#[test]
fn restore_never_copies_a_kept_file_onto_another_build() {
    let installed = build(&CURR_A, b"CURR", 1, b"adhoc");
    let s = Setup::new(&installed);
    s.put_kept(&s.target.keep, &original());
    let report = restore(&s.target, &FakeSigner::default());
    let Outcome::Refused { reason } = report.outcome else {
        panic!("restored onto another build");
    };
    assert!(reason.contains("not this build's original"), "{reason}");
    assert_eq!(s.installed(), installed);
}

#[test]
fn restore_refuses_a_kept_file_that_is_not_an_original() {
    let s = Setup::new(&patched());
    s.put_kept(&s.target.keep, &patched());
    let report = restore(&s.target, &FakeSigner::default());
    let Outcome::Refused { reason } = report.outcome else {
        panic!("restored a patched kept file");
    };
    assert!(reason.contains("not an original"), "{reason}");
    assert_eq!(s.installed(), patched());
}

#[test]
fn restore_leaves_an_unknown_installed_build_alone() {
    let other = build(&[0xAA; 4], b"CURR", 0, b"");
    let s = Setup::new(&other);
    s.put_kept(&s.target.keep, &original());
    let report = restore(&s.target, &FakeSigner::default());
    assert!(matches!(report.outcome, Outcome::Refused { .. }));
    assert_eq!(s.installed(), other);
}

#[test]
fn restore_without_a_kept_original_refuses() {
    let s = Setup::new(&patched());
    let report = restore(&s.target, &FakeSigner::default());
    let Outcome::Refused { reason } = report.outcome else {
        panic!("restored from nothing");
    };
    assert!(reason.contains("no original"), "{reason}");
}

#[test]
fn restore_reads_a_legacy_kept_original_without_changing_it() {
    let s = Setup::new(&build(&EARL_A, b"EARL", 0, b"adhoc"));
    let legacy = &s.target.legacy[0];
    s.put_kept(legacy, &original());
    let report = restore(&s.target, &FakeSigner::default());
    assert!(matches!(report.outcome, Outcome::Restored { .. }));
    assert_eq!(s.installed(), original());
    assert_eq!(fs::read(&legacy.binary).unwrap(), original());
    assert_eq!(s.kept(), None);
}

#[test]
fn restore_skips_a_bad_kept_file_for_a_good_legacy_one() {
    let s = Setup::new(&patched());
    s.put_kept(&s.target.keep, &build(&ORIG_A, b"ORIG", 1, b""));
    s.put_kept(&s.target.legacy[0], &original());
    let report = restore(&s.target, &FakeSigner::default());
    assert!(matches!(report.outcome, Outcome::Restored { .. }));
    assert_eq!(s.installed(), original());
}

mod context {
    use super::*;

    const BEFORE: [u8; 4] = [0xB0, 0xB1, 0x00, 0xB3];
    const AFTER: [u8; 2] = [0xA0, 0xA1];

    fn wildcard(range: std::ops::Range<usize>) -> Vec<std::ops::Range<usize>> {
        vec![range]
    }

    fn context_site() -> Vec<Site> {
        vec![Site::new(
            "in context",
            Locator::Context {
                segment: "__TEXT",
                section: "__text",
                // The third byte stands for a displacement that changes per build.
                before: Pattern::masked(&BEFORE, &wildcard(2..3)),
                after: Pattern::exact(&AFTER),
            },
            Pattern::masked(&[0x11, 0x00, 0x13], &wildcard(1..2)),
            vec![0xEE, 0xEE, 0xEE],
            vec![],
        )]
    }

    fn text_with(places: &[usize], site: [u8; 3], displacement: u8) -> Vec<u8> {
        let mut text = vec![0u8; 96];
        for &at in places {
            text[at..at + 4].copy_from_slice(&BEFORE);
            text[at + 2] = displacement;
            text[at + 4..at + 7].copy_from_slice(&site);
            text[at + 7..at + 9].copy_from_slice(&AFTER);
        }
        image(&text, b"")
    }

    #[test]
    fn site_is_found_whatever_the_masked_bytes_hold() {
        for displacement in [0x00, 0x5C] {
            let i = Inspection::of(
                text_with(&[20], [0x11, 0x42, 0x13], displacement),
                &context_site(),
            );
            assert_eq!(i.state, FileState::Original);
            assert_eq!(i.site_ranges(), vec![TEXT_OFFSET + 24..TEXT_OFFSET + 27]);
        }
        let i = Inspection::of(text_with(&[20], [0xEE; 3], 0x5C), &context_site());
        assert_eq!(i.state, FileState::Patched);
    }

    #[test]
    fn context_found_twice_is_refused() {
        let i = Inspection::of(text_with(&[10, 50], [0x11, 0, 0x13], 0), &context_site());
        assert!(matches!(i.state, FileState::Unrecognised { .. }));
    }

    #[test]
    fn missing_context_is_refused() {
        let i = Inspection::of(text_with(&[], [0; 3], 0), &context_site());
        assert!(matches!(i.state, FileState::Unrecognised { .. }));
    }

    #[test]
    fn wrong_code_after_the_site_is_refused() {
        let mut data = text_with(&[20], [0x11, 0, 0x13], 0);
        data[TEXT_OFFSET + 27] = 0x00; // first byte of `after`
        let i = Inspection::of(data, &context_site());
        assert!(matches!(i.state, FileState::Unrecognised { .. }));
    }

    #[test]
    fn unknown_bytes_in_the_right_context_are_refused() {
        let i = Inspection::of(text_with(&[20], [0x12, 0, 0x13], 0), &context_site());
        assert!(matches!(i.state, FileState::Unrecognised { .. }));
    }
}

#[test]
fn a_companion_signing_created_is_removed_when_signing_fails() {
    let s = Setup::new(&original());
    fs::remove_file(&s.target.installed.companions[0]).unwrap();
    let signer = FakeSigner {
        fail: true,
        ..FakeSigner::default()
    };
    let report = apply(&s.target, &signer);
    assert!(matches!(report.outcome, Outcome::Failed { .. }));
    assert!(!s.target.installed.companions[0].exists());
    assert_eq!(s.installed(), original());
}

#[test]
fn a_failed_restore_without_companions_reports_nothing_changed() {
    use std::os::unix::fs::PermissionsExt;
    let s = Setup::new(&original());
    let signer = FakeSigner::default();
    apply(&s.target, &signer);
    fs::remove_file(&s.target.installed.companions[0]).unwrap();
    fs::remove_file(&s.target.keep.companions[0]).unwrap();
    let app = s.target.installed.binary.parent().unwrap().to_path_buf();
    fs::set_permissions(&app, fs::Permissions::from_mode(0o555)).unwrap();
    let report = restore(&s.target, &signer);
    fs::set_permissions(&app, fs::Permissions::from_mode(0o755)).unwrap();
    let Outcome::Failed { reason } = report.outcome else {
        panic!("restored into a read-only folder: {report:?}");
    };
    assert!(reason.ends_with("; nothing was changed"), "{reason}");
}

/// A program every Mac has, copied so signing it touches nothing else.
const SYSTEM_BINARY: &str = "/usr/bin/true";

#[test]
fn codesign_signs_with_the_identifier_and_rejects_a_changed_byte() {
    let dir = tempdir();
    let copy = dir.path().join("tool");
    fs::copy(SYSTEM_BINARY, &copy).unwrap();
    Codesign.sign(&copy, Some("cuvee.test.tool")).unwrap();
    Codesign.verify(&copy).unwrap();
    let shown = std::process::Command::new(crate::fsx::CODESIGN)
        .args(["--display", "--verbose=1"])
        .arg(&copy)
        .output()
        .unwrap();
    let shown = String::from_utf8_lossy(&shown.stderr);
    assert!(shown.contains("Identifier=cuvee.test.tool"), "{shown}");
    let mut data = fs::read(&copy).unwrap();
    let first_slice = first_slice_offset(&data);
    data[first_slice + 0x100] ^= 0xFF;
    fs::write(&copy, &data).unwrap();
    assert!(Codesign.verify(&copy).is_err());
    assert!(Codesign.sign(&dir.path().join("missing"), None).is_err());
}

/// Where the first architecture starts in a universal file, or 0 in a
/// thin one.
fn first_slice_offset(data: &[u8]) -> usize {
    let be = |at: usize| u32::from_be_bytes(data[at..at + 4].try_into().unwrap());
    if be(0) == 0xCAFE_BABE {
        be(16) as usize
    } else {
        0
    }
}

/// A second build of the made-up file: its one site sits elsewhere, in
/// other code.
const CONTEXT_SITE_B: usize = 40;
const BEFORE_B: &[u8; 4] = b"CTXB";
const AFTER_B: &[u8; 4] = b"ENDB";
const ORIG_B: [u8; 4] = [5, 6, 7, 8];
const CURR_B: [u8; 4] = [8, 8, 8, 8];

fn sites_b() -> Vec<Site> {
    vec![Site::new(
        "in context in b",
        around(BEFORE_B, AFTER_B),
        Pattern::exact(&ORIG_B),
        CURR_B.to_vec(),
        vec![],
    )]
}

/// The second build, holding `at_b` at its site.
fn build_b(at_b: &[u8; 4]) -> Vec<u8> {
    let mut text = vec![0u8; 64];
    put_b(&mut text, 0, at_b);
    image(&text, b"vendor signature")
}

/// The second build's site, holding `at_b`, with its context, in `data`
/// whose `__text` starts at `text`.
fn put_b(data: &mut [u8], text: usize, at_b: &[u8; 4]) {
    let at = text + CONTEXT_SITE_B;
    data[at - 4..at].copy_from_slice(BEFORE_B);
    data[at..at + 4].copy_from_slice(at_b);
    data[at + 4..at + 8].copy_from_slice(AFTER_B);
}

fn layouts() -> Vec<Vec<Site>> {
    vec![sites(), sites_b()]
}

/// A target that knows both builds.
fn both_builds(installed: &[u8]) -> Setup {
    let mut s = Setup::new(installed);
    s.target.layouts = layouts();
    s
}

#[test]
fn a_file_is_judged_by_the_one_layout_it_holds_forms_of() {
    let first = Inspection::of_layouts(original(), &layouts());
    assert_eq!((first.state, first.layout), (FileState::Original, 0));
    let second = Inspection::of_layouts(build_b(&ORIG_B), &layouts());
    assert_eq!((second.state, second.layout), (FileState::Original, 1));
    let patched = Inspection::of_layouts(build_b(&CURR_B), &layouts());
    assert_eq!((patched.state, patched.layout), (FileState::Patched, 1));
}

#[test]
fn layouts_that_miss_for_the_same_reason_say_it_once() {
    let unknown = build_b(&[0xAA; 4]);
    assert_eq!(
        Inspection::of_layouts(unknown.clone(), &[sites(), sites()]).state,
        Inspection::of(unknown, &sites()).state
    );
}

#[test]
fn layouts_that_all_miss_at_one_site_name_it() {
    let FileState::Unrecognised { site, .. } =
        Inspection::of_layouts(build_b(&[0xAA; 4]), &[sites(), sites()]).state
    else {
        panic!("judged a file no layout knows");
    };
    assert_eq!(site.as_deref(), Some("in context"));
}

#[test]
fn layouts_that_miss_at_different_sites_name_none() {
    let FileState::Unrecognised { site, .. } =
        Inspection::of_layouts(build_b(&[0xAA; 4]), &layouts()).state
    else {
        panic!("judged a file no layout knows");
    };
    assert_eq!(site, None);
}

#[test]
fn a_file_no_layout_knows_is_unrecognised_saying_why_for_each() {
    let FileState::Unrecognised { reason, .. } =
        Inspection::of_layouts(build_b(&[0xAA; 4]), &layouts()).state
    else {
        panic!("judged a file no layout knows");
    };
    assert!(reason.contains("in context: "), "{reason}");
    assert!(reason.contains("in context in b: "), "{reason}");
}

#[test]
fn a_file_no_layout_is_given_for_is_unrecognised() {
    let FileState::Unrecognised { reason, .. } = Inspection::of_layouts(original(), &[]).state
    else {
        panic!("a file no layout is given for is unrecognised");
    };
    assert_eq!(reason, "the engine knows no build of this file");
}

#[test]
fn a_file_two_layouts_know_is_unrecognised_rather_than_guessed() {
    let mut data = original();
    put_b(&mut data, TEXT_OFFSET, &ORIG_B);
    let FileState::Unrecognised { reason, .. } = Inspection::of_layouts(data, &layouts()).state
    else {
        panic!("picked one of two builds the file fits");
    };
    assert_eq!(reason, MORE_THAN_ONE_BUILD);
}

#[test]
fn apply_writes_the_sites_of_the_layout_the_file_holds() {
    let s = both_builds(&build_b(&ORIG_B));
    let report = apply(&s.target, &FakeSigner::default());
    assert_eq!(report.outcome, Outcome::Patched);
    assert_eq!(report.after, FileState::Patched);
    let installed = s.installed();
    let at = TEXT_OFFSET + CONTEXT_SITE_B;
    assert_eq!(installed[at..at + 4], CURR_B);
    assert_eq!(s.kept(), Some(build_b(&ORIG_B)));
}

#[test]
fn restore_never_puts_a_kept_original_of_another_layout_back() {
    let installed = build_b(&CURR_B);
    let s = both_builds(&installed);
    s.put_kept(&s.target.keep, &original());
    let report = restore(&s.target, &FakeSigner::default());
    assert!(
        matches!(report.outcome, Outcome::Refused { .. }),
        "{:?}",
        report.outcome
    );
    assert_eq!(s.installed(), installed);
}

/// 4.0b4's D3DMetal made up as Apple ships it: a universal file of an
/// x86_64 and an arm64 binary, signed, as codesign takes no made-up
/// signature to sign again.
fn universal_d3dmetal() -> Vec<u8> {
    use crate::macho::testing::{universal, unsigned};
    use crate::sites::testing::{
        D3dmetalBuild, d3dmetal_arm64_image, d3dmetal_arm64_text, d3dmetal_x86_64_image,
    };
    let dir = tempdir();
    let path = dir.path().join("D3DMetal");
    let data = universal(&[
        unsigned(&d3dmetal_x86_64_image(D3dmetalBuild::V4b4, 0, 0)),
        unsigned(&d3dmetal_arm64_image(&d3dmetal_arm64_text(0, 0), 0)),
    ]);
    fs::write(&path, data).unwrap();
    Codesign.sign(&path, None).unwrap();
    fs::read(&path).unwrap()
}

#[test]
fn a_universal_file_is_patched_signed_and_restored_slice_by_slice() {
    use crate::identity::GpuIdentity;
    use crate::macho::{CPU_TYPE_ARM64, testing::slice_of};
    let original = universal_d3dmetal();
    let s = Setup::plain(&original);
    let mut target = s.target.clone();
    let first = crate::identity::EarlierIdentity {
        identity: GpuIdentity::CROSSOVER,
        untouched: &[],
    };
    let layout = |id: &GpuIdentity| {
        vec![crate::sites::d3dmetal_4b4(id, std::slice::from_ref(&first)).unwrap()]
    };
    target.layouts = layout(&GpuIdentity::CROSSOVER);

    let report = apply(&target, &Codesign);
    assert_eq!(report.before, FileState::Original);
    assert_eq!(report.outcome, Outcome::Patched);
    assert_eq!(report.after, FileState::Patched);
    assert_eq!(s.kept(), Some(original.clone()));
    let patched = s.installed();
    // Signing grew the x86_64 slice, which moved the arm64 one.
    assert_ne!(
        slice_of(&patched, CPU_TYPE_ARM64),
        slice_of(&original, CPU_TYPE_ARM64)
    );
    Codesign.verify(&target.installed.binary).unwrap();

    // Another card is written from the kept original, onto the same build.
    let mut other = GpuIdentity::CROSSOVER;
    other.nvapi_name = "RTX 4090";
    target.layouts = layout(&other);
    let again = apply(&target, &Codesign);
    assert_eq!(again.before, FileState::PatchedEarlierIdentity, "{again:?}");
    assert_eq!(again.outcome, Outcome::Patched);
    assert_eq!(again.after, FileState::Patched);

    let restored = restore(&target, &Codesign);
    assert_eq!(
        restored.outcome,
        Outcome::Restored {
            signature_verified: true
        },
        "{restored:?}"
    );
    assert_eq!(s.installed(), original);
}

#[test]
fn a_universal_kept_original_is_refused_for_a_file_another_slice_differs_in() {
    /// A string of the made-up D3DMetal's data, in both slices.
    const AMD_PROVIDER: &[u8] = b"Advanced Micro Devices";
    use crate::identity::GpuIdentity;
    use crate::macho::{CPU_TYPE_ARM64, testing::slice_of};
    let original = universal_d3dmetal();
    let s = Setup::plain(&original);
    let mut target = s.target.clone();
    target.layouts = vec![crate::sites::d3dmetal_4b4(&GpuIdentity::CROSSOVER, &[]).unwrap()];
    assert_eq!(apply(&target, &Codesign).after, FileState::Patched);
    // A string of the arm64 slice no site or context holds: another build.
    let mut other = s.installed();
    let arm = slice_of(&other, CPU_TYPE_ARM64);
    let amd = arm.start
        + other[arm]
            .windows(AMD_PROVIDER.len())
            .position(|w| w == AMD_PROVIDER)
            .unwrap();
    other[amd] = b'a';
    fs::write(&target.installed.binary, &other).unwrap();
    let Outcome::Refused { reason } = restore(&target, &Codesign).outcome else {
        panic!("restored onto another build");
    };
    assert!(reason.contains("not this build's original"), "{reason}");
}

#[test]
fn a_universal_file_whose_sites_miss_a_slice_is_not_judged_by_the_others() {
    use crate::identity::GpuIdentity;
    use crate::macho::CPU_TYPE_X86_64;
    let intel_only: Vec<Site> = crate::sites::d3dmetal_4b4(&GpuIdentity::CROSSOVER, &[])
        .unwrap()
        .into_iter()
        .filter(|s| matches!(s.locator, Locator::InSlice { cpu, .. } if cpu == CPU_TYPE_X86_64))
        .collect();
    assert!(!intel_only.is_empty());
    assert_eq!(
        Inspection::of(universal_d3dmetal(), &intel_only).state,
        FileState::unrecognised("its arm64 slice has no sites in this build".into())
    );
}

/// Takes the signature off `path`, as `codesign --remove-signature` does.
fn remove_signature(path: &Path) {
    let status = std::process::Command::new(crate::fsx::CODESIGN)
        .arg("--remove-signature")
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success(), "codesign --remove-signature failed");
}

#[test]
fn a_patched_file_whose_signature_was_removed_is_restored() {
    let s = Setup::plain(&original());
    let signer = FakeSigner::default();
    assert_eq!(apply(&s.target, &signer).after, FileState::Patched);
    let removed = crate::macho::testing::unsigned(&s.installed());
    fs::write(&s.target.installed.binary, &removed).unwrap();
    let report = restore(&s.target, &signer);
    assert_eq!(report.before, FileState::PatchedUnsigned, "{report:?}");
    assert_eq!(
        report.outcome,
        Outcome::Restored {
            signature_verified: true
        },
        "{report:?}"
    );
    assert_eq!(s.installed(), original());
}

#[test]
fn a_universal_file_whose_signature_was_removed_is_restored() {
    use crate::identity::GpuIdentity;
    let original = universal_d3dmetal();
    let s = Setup::plain(&original);
    let mut target = s.target.clone();
    target.layouts = vec![crate::sites::d3dmetal_4b4(&GpuIdentity::CROSSOVER, &[]).unwrap()];
    assert_eq!(apply(&target, &Codesign).after, FileState::Patched);
    remove_signature(&target.installed.binary);
    let report = restore(&target, &Codesign);
    assert_eq!(report.before, FileState::PatchedUnsigned, "{report:?}");
    assert_eq!(
        report.outcome,
        Outcome::Restored {
            signature_verified: true
        },
        "{report:?}"
    );
    assert_eq!(s.installed(), original);
    Codesign.verify(&target.installed.binary).unwrap();
}

#[test]
fn a_file_whose_signature_was_removed_and_that_differs_elsewhere_is_refused() {
    let installed = crate::macho::testing::unsigned(&build(&CURR_A, b"CURR", 1, b"adhoc"));
    let s = Setup::plain(&installed);
    s.put_kept(&s.target.keep, &original());
    let Outcome::Refused { reason } = restore(&s.target, &FakeSigner::default()).outcome else {
        panic!("restored onto another build");
    };
    assert!(
        reason.contains("section __TEXT,__text differs outside the patch sites"),
        "{reason}"
    );
    assert_eq!(s.installed(), installed);
}

/// A site of a DLL's `.text` between two bytes.
fn dll_site() -> Vec<Site> {
    vec![Site::new(
        "in a DLL",
        Locator::DllContext {
            section: ".text",
            before: Pattern::exact(&[0xa1]),
            after: Pattern::exact(&[0xa2]),
        },
        Pattern::exact(&[1]),
        vec![2],
        Vec::new(),
    )]
}

#[test]
fn a_dll_s_code_is_found_in_its_section_alone() {
    use crate::pe::testing::{AMD64, dll};
    let code = [0x90, 0xa1, 1, 0xa2];
    let both = dll(AMD64, &[(".rdata", &code), (".text", &code)]);
    let found = Inspection::of(both, &dll_site());
    assert_eq!(found.state, FileState::Original);
    // The second section starts one file alignment after the first.
    let first = Inspection::of(dll(AMD64, &[(".text", &code)]), &dll_site()).site_ranges()[0].start;
    assert!(found.site_ranges()[0].start > first);
    let other = Inspection::of(dll(AMD64, &[(".rdata", &code)]), &dll_site());
    assert_eq!(
        other.state,
        FileState::Unrecognised {
            reason: "in a DLL: the file has no one .text section".into(),
            site: Some("in a DLL".into()),
        }
    );
}

#[test]
fn a_mach_o_holds_no_site_of_a_dll() {
    assert_eq!(
        Inspection::of(image(&[0xa1, 1, 0xa2], VENDOR), &dll_site()).state,
        FileState::Unrecognised {
            reason: "in a DLL: the file is not a Windows DLL".into(),
            site: Some("in a DLL".into()),
        }
    );
}

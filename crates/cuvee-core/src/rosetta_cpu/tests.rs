//! The CPU switch, on made-up files in temporary folders.

use std::fs;
use std::sync::atomic::Ordering;

use super::testing::{current, earlier, library, library_named};
use super::*;
use crate::ntdll::testing::{ntdll_with, shipped};
use crate::ntdll::{NO_ROOM, Part};
use crate::patch::testing::FakeSigner;
use crate::report::Summary;
use crate::rosetta_cpu::sites::testing::text_of;
use crate::testing::tempdir;
use tempfile::TempDir;

/// Signs as [`FakeSigner`] does, but refuses to sign under `refuse`.
struct RefusesOne<'a> {
    inner: &'a FakeSigner,
    refuse: &'static str,
}

impl Signer for RefusesOne<'_> {
    fn sign(&self, path: &Path, identifier: Option<&str>) -> Result<(), String> {
        if identifier == Some(self.refuse) {
            return Err("signing refused".into());
        }
        self.inner.sign(path, identifier)
    }

    fn verify(&self, path: &Path) -> Result<(), String> {
        self.inner.verify(path)
    }
}

struct Install {
    _dir: TempDir,
    files: Files,
    signer: FakeSigner,
}

fn put(path: &Path, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

impl Install {
    /// An install with `ntdll` as its x86_64 ntdll.so and this app's
    /// library bundled.
    fn with(ntdll: &[u8]) -> Install {
        let dir = tempdir();
        let installed = dir.path().join("app/x86_64-unix/ntdll.so");
        let files = Files {
            library: library_beside(&installed),
            ntdll: Ntdll {
                label: "ntdll.so (x86_64)".into(),
                installed,
                keep: dir.path().join("keep/ntdll.so"),
            },
            bundled: Some(dir.path().join("Cuvee.app/Contents/Frameworks/cuvee.dylib")),
        };
        put(&files.ntdll.installed, ntdll);
        put(files.bundled.as_ref().unwrap(), &current());
        Install {
            _dir: dir,
            files,
            signer: FakeSigner::default(),
        }
    }

    fn new() -> Install {
        Install::with(&shipped())
    }

    fn set(&self, on: bool) -> Report {
        set(&self.files, on, &self.signer)
    }

    fn status(&self) -> Report {
        status(&self.files, &self.signer)
    }

    fn snapshot(&self) -> Vec<Option<Vec<u8>>> {
        let (existing, created) = self.files.paths();
        existing
            .iter()
            .chain(&created)
            .map(|p| fs::read(p).ok())
            .collect()
    }
}

#[test]
fn a_shipped_runner_has_neither_edit_nor_library() {
    let install = Install::new();
    let report = install.status();
    assert_eq!(report.summary, Summary::Original);
    assert_eq!(
        report
            .files
            .iter()
            .map(|f| f.label.as_str())
            .collect::<Vec<_>>(),
        ["ntdll.so (x86_64)", "cuvee.dylib"]
    );
}

#[test]
fn turning_on_installs_the_library_first_then_edits_ntdll() {
    let install = Install::new();
    let report = install.set(true);
    assert_eq!(report.summary, Summary::Patched, "{report:#?}");
    assert_eq!(report.files[1].outcome, Outcome::Patched);
    assert_eq!(fs::read(&install.files.library).unwrap(), current());
    assert_eq!(
        *install.signer.identifiers.lock().unwrap(),
        [Some("cuvee".to_owned()), Some("ntdll".to_owned())]
    );
    assert_eq!(install.status().summary, Summary::Patched);
}

#[test]
fn turning_off_puts_ntdll_back_then_removes_the_library() {
    let install = Install::new();
    install.set(true);
    let report = install.set(false);
    assert_eq!(report.summary, Summary::Original, "{report:#?}");
    assert_eq!(report.files[1].outcome, Outcome::Removed);
    assert!(!install.files.library.exists());
    assert_eq!(fs::read(&install.files.ntdll.installed).unwrap(), shipped());
}

#[test]
fn turning_off_keeps_wineloader_hidden() {
    let install = Install::new();
    install
        .files
        .ntdll
        .set(Part::Wineloader, true, &install.signer);
    install.set(true);
    install.set(false);
    let n = &install.files.ntdll;
    assert_eq!(
        n.status(Part::Wineloader, &install.signer).after,
        FileState::Patched
    );
    assert!(!install.files.library.exists());
}

#[test]
fn a_build_that_cannot_take_the_edit_gets_no_library() {
    let unknown = ntdll_with(crate::wineloader::NAME, &text_of(&[vec![0x90; 32]]));
    let install = Install::with(&unknown);
    let before = install.snapshot();
    let report = install.set(true);
    assert_eq!(install.snapshot(), before);
    assert_eq!(
        report.summary,
        Summary::Unsupported {
            reason: format!("ntdll.so (x86_64): {}", crate::ntdll::UNKNOWN_CONTEXT_CODE)
        }
    );
    assert!(matches!(report.files[0].outcome, Outcome::Refused { .. }));
    assert_eq!(report.files[1].outcome, Outcome::Unchanged);
    assert!(!install.files.library.exists());
}

#[test]
fn a_library_installed_for_an_edit_that_failed_comes_out_again() {
    let install = Install::new();
    let signer = RefusesOne {
        inner: &install.signer,
        refuse: "ntdll",
    };
    let report = set(&install.files, true, &signer);
    assert!(
        matches!(report.files[0].outcome, Outcome::Failed { .. }),
        "{report:#?}"
    );
    assert!(!install.files.library.exists());
    assert_eq!(fs::read(&install.files.ntdll.installed).unwrap(), shipped());
    assert_eq!(report.summary, Summary::Original);
}

#[test]
fn a_library_that_cannot_be_signed_leaves_ntdll_alone() {
    let install = Install::new();
    let signer = RefusesOne {
        inner: &install.signer,
        refuse: "cuvee",
    };
    let before = install.snapshot();
    let report = set(&install.files, true, &signer);
    assert!(
        matches!(&report.files[1].outcome, Outcome::Failed { reason } if reason.starts_with("it could not be signed")),
        "{report:#?}"
    );
    assert_eq!(install.snapshot(), before);
}

#[test]
fn an_earlier_versions_library_is_replaced_by_this_apps() {
    let install = Install::new();
    install.set(true);
    put(&install.files.library, &earlier());
    let report = install.status();
    assert_eq!(report.files[1].after, FileState::PatchedEarlierIdentity);
    assert_eq!(report.summary, Summary::PatchedEarlierIdentity);
    let report = install.set(true);
    assert_eq!(report.files[1].outcome, Outcome::Patched, "{report:#?}");
    assert_eq!(report.summary, Summary::Patched);
    assert_eq!(fs::read(&install.files.library).unwrap(), current());
}

#[test]
fn a_file_cuvee_did_not_write_is_never_written_over_or_removed() {
    for other in [
        b"a note".to_vec(),
        library_named(&[0xc3], "@rpath/libother.dylib"),
        // An executable rather than a library, named alike.
        {
            let mut exe = library(&[0xc3]);
            exe[12..16].copy_from_slice(&2_u32.to_le_bytes());
            exe
        },
    ] {
        for (ntdll_on, on) in [(false, true), (true, false)] {
            let install = Install::new();
            if ntdll_on {
                install.set(true);
            }
            put(&install.files.library, &other);
            let before = install.snapshot();
            let report = install.set(on);
            assert_eq!(install.snapshot(), before, "{on}");
            assert_eq!(
                report.files[1].outcome,
                Outcome::Refused {
                    reason: "a file Cuvee did not write is in its place, so nothing was changed."
                        .into()
                }
            );
            assert_eq!(fs::read(&install.files.library).unwrap(), other);
        }
    }
}

#[test]
fn a_library_whose_signature_fails_is_signed_again() {
    let install = Install::new();
    install.set(true);
    let fresh = FakeSigner::default();
    fresh
        .contents
        .lock()
        .unwrap()
        .push(fs::read(&install.files.ntdll.installed).unwrap());
    assert_eq!(
        status(&install.files, &fresh).files[1].after,
        FileState::PatchedUnsigned
    );
    let report = set(&install.files, true, &fresh);
    assert_eq!(report.files[1].before, FileState::PatchedUnsigned);
    assert_eq!(report.summary, Summary::Patched, "{report:#?}");
    assert_eq!(fresh.signed.load(Ordering::SeqCst), 1);
}

#[test]
fn an_app_without_its_library_changes_nothing() {
    let mut install = Install::new();
    install.files.bundled = None;
    let before = install.snapshot();
    let report = install.set(true);
    assert_eq!(install.snapshot(), before);
    assert_eq!(
        report.files[1].outcome,
        Outcome::Refused {
            reason: NOT_IN_APP.into()
        }
    );
    // A library already installed cannot be judged without the app's.
    install.files.bundled = Some(install._dir.path().join("nowhere/cuvee.dylib"));
    put(&install.files.library, &current());
    assert!(matches!(
        install.status().files[1].after,
        FileState::Unrecognised { .. }
    ));
}

#[test]
fn an_edit_without_its_library_is_partly_on_and_turning_on_completes_it() {
    let install = Install::new();
    install.set(true);
    fs::remove_file(&install.files.library).unwrap();
    assert_eq!(install.status().summary, Summary::PartlyPatched);
    let report = install.set(true);
    assert_eq!(report.summary, Summary::Patched, "{report:#?}");
}

#[test]
fn a_library_left_without_its_edit_is_removed_by_turning_off() {
    let install = Install::new();
    put(&install.files.library, &current());
    install.signer.contents.lock().unwrap().push(current());
    assert_eq!(install.status().summary, Summary::PartlyPatched);
    let report = install.set(false);
    assert_eq!(report.files[1].outcome, Outcome::Removed);
    assert!(!install.files.library.exists());
}

#[test]
fn a_runner_without_room_reads_as_unsupported_with_the_reason_as_a_clause() {
    let install = Install::new();
    // Keep only 8 bytes of room: a filler command takes the rest.
    let mut data = shipped();
    let size = u32::from_le_bytes(data[20..24].try_into().unwrap()) as usize;
    let end = HEADER_LEN + size;
    let first = macho::Image::parse(&data).unwrap().sections[0].offset as usize;
    let filler = first - end - 8;
    data[end..end + filler].copy_from_slice(&crate::macho::testing::other(0x99, filler as u32));
    let count = u32::from_le_bytes(data[16..20].try_into().unwrap());
    data[16..20].copy_from_slice(&(count + 1).to_le_bytes());
    data[20..24].copy_from_slice(&((size + filler) as u32).to_le_bytes());
    put(&install.files.ntdll.installed, &data);
    let report = install.status();
    assert_eq!(
        report.summary,
        Summary::Unsupported {
            reason: format!("ntdll.so (x86_64): {NO_ROOM}")
        }
    );
    assert_eq!(
        report.files[0].note.as_deref(),
        Some("the command needs 56 bytes after the load commands, and there are 8")
    );
}

#[test]
fn a_missing_ntdll_changes_nothing() {
    let install = Install::new();
    fs::remove_file(&install.files.ntdll.installed).unwrap();
    assert_eq!(install.status().summary, Summary::Missing);
    let report = install.set(true);
    assert!(
        matches!(&report.files[0].outcome, Outcome::Refused { reason } if reason.contains("was not found")),
        "{report:#?}"
    );
    assert!(!install.files.library.exists());
}

/// `data`, a library built here, as codesign leaves it signed under
/// `identifier`: a signature blob of its own length ending the file, and
/// __LINKEDIT and the signature command grown to hold it.
fn signed_as(data: &[u8], identifier: &str) -> Vec<u8> {
    let read = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
    let blob = [b"made-up signature for ".as_slice(), identifier.as_bytes()].concat();
    let mut out = data.to_vec();
    let mut at = HEADER_LEN;
    for _ in 0..read(16) {
        let (cmd, size) = (read(at), read(at + 4) as usize);
        if cmd == 0x19 && &data[at + 8..at + 18] == b"__LINKEDIT" {
            for field in [at + 32, at + 48] {
                out[field..field + 8].copy_from_slice(&(blob.len() as u64).to_le_bytes());
            }
        }
        if cmd == crate::macho::LC_CODE_SIGNATURE {
            out[at + 12..at + 16].copy_from_slice(&(blob.len() as u32).to_le_bytes());
        }
        at += size;
    }
    out.extend(&blob);
    out
}

#[test]
fn a_library_signed_under_another_identifier_than_the_apps_is_the_same_build() {
    let install = Install::new();
    let bundled = install.files.bundled.clone().unwrap();
    // The app signs its copy as "cuvee-<hash>"; the engine signs the
    // installed one as "cuvee", so the two signatures differ in length.
    put(&bundled, &signed_as(&current(), "cuvee-0123456789abcdef"));
    let installed = signed_as(&current(), "cuvee");
    put(&install.files.library, &installed);
    install.signer.contents.lock().unwrap().push(installed);
    assert_eq!(
        install.files.library_state(&install.signer),
        FileState::Patched
    );
    // A library whose code differs is another build, signed alike or not.
    let mut other = signed_as(&current(), "cuvee");
    let code = macho::Image::parse(&other).unwrap().sections[0].offset as usize;
    other[code] ^= 1;
    put(&install.files.library, &other);
    assert_eq!(
        install.files.library_state(&install.signer),
        FileState::PatchedEarlierIdentity
    );
}

#[test]
fn a_library_for_another_processor_is_not_cuvees() {
    let install = Install::new();
    let mut arm = current();
    arm[4..8].copy_from_slice(&crate::macho::CPU_TYPE_ARM64.to_le_bytes());
    put(&install.files.library, &arm);
    assert_eq!(
        install.files.library_state(&install.signer),
        FileState::Unrecognised {
            reason: NOT_OURS.into()
        }
    );
}

#[test]
fn a_library_still_loaded_stays_when_ntdll_cannot_be_put_back() {
    let install = Install::new();
    install
        .files
        .ntdll
        .set(Part::Wineloader, true, &install.signer);
    install.set(true);
    // With WINELOADER still hidden, ntdll.so is written and signed again.
    let signer = RefusesOne {
        inner: &install.signer,
        refuse: "ntdll",
    };
    let report = set(&install.files, false, &signer);
    assert!(
        matches!(report.files[0].outcome, Outcome::Failed { .. }),
        "{report:#?}"
    );
    assert_eq!(report.files[1].outcome, Outcome::Unchanged);
    assert_eq!(fs::read(&install.files.library).unwrap(), current());
}

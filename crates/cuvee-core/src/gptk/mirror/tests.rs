//! Mirrors into made-up bottles in a temporary folder; never a real one.
//! DLLs are byte-built and signed with throwaway chains.

use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::digest;
use crate::gptk::install::testing::signed_dll;
use crate::runner::Arch;
use crate::signing::testing::{foreign_identity, identity};
use crate::testing::tempdir;

const NVAPI: &str = "nvapi64.dll";
const NVNGX: &str = "nvngx.dll";

struct Bottle {
    dir: tempfile::TempDir,
    mirror: Mirror,
}

impl Bottle {
    /// A bottle with a `system32`, and GPTK's DLLs beside it.
    fn new() -> Bottle {
        let dir = tempdir();
        let bottle = dir.path().join("bottle");
        fs::create_dir_all(bottle.join(SYSTEM32)).unwrap();
        let mirror = Mirror::new(&bottle, &dir.path().join("keep"));
        Bottle { dir, mirror }
    }

    fn gptk(&self) -> PathBuf {
        self.dir.path().join("apple_gptk")
    }

    /// Puts `data` in GPTK's folder as `dll`, returning its path.
    fn source(&self, dll: &str, data: &[u8]) -> PathBuf {
        let path = source(&self.gptk(), dll, Arch::Intel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, data).unwrap();
        path
    }

    fn file(&self, dll: &str) -> PathBuf {
        self.mirror.system32.join(dll)
    }

    fn put(&self, dll: &str, data: &[u8]) {
        fs::write(self.file(dll), data).unwrap();
    }

    fn read(&self, dll: &str) -> Option<Vec<u8>> {
        fs::read(self.file(dll)).ok()
    }

    fn kept(&self, dll: &str) -> Option<Vec<u8>> {
        fs::read(self.mirror.kept.join(dll)).ok()
    }

    fn record(&self) -> Option<String> {
        fs::read_to_string(&self.mirror.record).ok()
    }

    fn mirror(&self, dll: &str, source: &Path) -> FileReport {
        self.mirror_by(dll, source, Copier::Gptk)
    }

    fn mirror_by(&self, dll: &str, source: &Path, copier: Copier) -> FileReport {
        self.mirror.mirror(dll, source, root(), copier)
    }

    fn write_record(&self, text: &str) {
        fs::create_dir_all(self.mirror.record.parent().unwrap()).unwrap();
        fs::write(&self.mirror.record, text).unwrap();
    }
}

fn root() -> &'static Certificate {
    identity().root()
}

/// GPTK's DLL as Cuvee signed it; `release` tells releases apart.
fn ours(release: u8) -> Vec<u8> {
    signed_dll(Some(identity()), release)
}

/// What CrossOver leaves in system32.
fn placeholder(variant: u8) -> Vec<u8> {
    signed_dll(None, variant)
}

fn outcome(report: &FileReport) -> (FileState, FileState, Outcome) {
    (
        report.before.clone(),
        report.after.clone(),
        report.outcome.clone(),
    )
}

#[test]
fn a_signed_dll_goes_in_and_the_file_it_replaces_is_kept() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    let source = bottle.source(NVAPI, &ours(1));
    let report = bottle.mirror(NVAPI, &source);
    assert_eq!(report.label, NVAPI);
    assert_eq!(report.path, bottle.file(NVAPI));
    assert_eq!(
        outcome(&report),
        (FileState::Original, FileState::Patched, Outcome::Patched)
    );
    assert_eq!(bottle.read(NVAPI), Some(ours(1)));
    assert_eq!(bottle.kept(NVAPI), Some(placeholder(1)));
    assert_eq!(
        bottle.record(),
        Some(format!("{NVAPI} {} gptk\n", digest::sha256_hex(&ours(1))))
    );
}

#[test]
fn a_dll_mirrored_again_with_the_same_bytes_says_nothing_differs() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    let source = bottle.source(NVAPI, &ours(1));
    bottle.mirror(NVAPI, &source);
    let record = bottle.record();
    let report = bottle.mirror(NVAPI, &source);
    assert_eq!(
        outcome(&report),
        (FileState::Patched, FileState::Patched, Outcome::Unchanged)
    );
    assert_eq!(
        report.note.as_deref(),
        Some(crate::report::WRITTEN_AGAIN_UNCHANGED)
    );
    assert_eq!(bottle.read(NVAPI), Some(ours(1)));
    assert_eq!(bottle.record(), record);
    assert_eq!(bottle.kept(NVAPI), Some(placeholder(1)));
}

#[test]
fn a_dll_someone_else_signed_goes_in() {
    // nvngx.dll as Apple ships it.
    let bottle = Bottle::new();
    let apple = signed_dll(Some(foreign_identity()), 1);
    let source = bottle.source(NVNGX, &apple);
    assert_eq!(bottle.mirror(NVNGX, &source).outcome, Outcome::Patched);
    assert_eq!(bottle.read(NVNGX), Some(apple));
}

#[test]
fn a_dll_whose_signature_does_not_hold_is_refused() {
    let mut broken = ours(1);
    let middle = broken.len() / 2;
    broken[middle] ^= 1;
    let not_a_dll = b"not a DLL".to_vec();
    for (data, says) in [
        (placeholder(1), "is not signed"),
        (broken, "has a broken signature"),
        (not_a_dll, "could not be read"),
    ] {
        let bottle = Bottle::new();
        bottle.put(NVAPI, &placeholder(2));
        let source = bottle.source(NVAPI, &data);
        let report = bottle.mirror(NVAPI, &source);
        assert!(
            matches!(&report.outcome, Outcome::Refused { reason } if reason.contains(says)),
            "{says}: {:?}",
            report.outcome
        );
        assert_eq!(report.after, FileState::Original);
        assert_eq!(bottle.read(NVAPI), Some(placeholder(2)));
        assert_eq!((bottle.kept(NVAPI), bottle.record()), (None, None));
    }
}

#[test]
fn a_dll_gptk_does_not_have_is_refused() {
    let bottle = Bottle::new();
    let report = bottle.mirror(NVAPI, &source(&bottle.gptk(), NVAPI, Arch::Intel));
    assert_eq!(
        report.outcome,
        Outcome::Refused {
            reason: format!("GPTK has no {NVAPI}")
        }
    );
    assert_eq!(bottle.record(), None);
}

#[test]
fn a_source_that_cannot_be_read_fails() {
    let bottle = Bottle::new();
    // A folder where the DLL should be.
    let source = source(&bottle.gptk(), NVAPI, Arch::Intel);
    fs::create_dir_all(&source).unwrap();
    let report = bottle.mirror(NVAPI, &source);
    assert!(
        matches!(report.outcome, Outcome::Failed { .. }),
        "{report:?}"
    );
    assert_eq!(bottle.record(), None);
}

#[test]
fn a_bottle_without_system32_is_refused_and_given_nothing() {
    let bottle = Bottle::new();
    fs::remove_dir_all(&bottle.mirror.system32).unwrap();
    let source = bottle.source(NVAPI, &ours(1));
    let report = bottle.mirror(NVAPI, &source);
    assert_eq!(
        outcome(&report),
        (
            FileState::Missing,
            FileState::Missing,
            Outcome::Refused {
                reason: format!("{} does not exist", bottle.mirror.system32.display())
            }
        )
    );
    assert!(!bottle.mirror.system32.exists());
    assert_eq!(bottle.record(), None);
}

#[test]
fn a_dll_replaced_since_reads_as_reverted_and_goes_back_in() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    let source = bottle.source(NVAPI, &ours(1));
    bottle.mirror(NVAPI, &source);
    // Wine's prefix update puts a fake DLL of its own back.
    bottle.put(NVAPI, &placeholder(2));
    assert_eq!(bottle.mirror.state(NVAPI), FileState::Reverted);
    let report = bottle.mirror(NVAPI, &source);
    assert_eq!(
        outcome(&report),
        (FileState::Reverted, FileState::Patched, Outcome::Patched)
    );
    assert_eq!(bottle.read(NVAPI), Some(ours(1)));
    assert_eq!(bottle.kept(NVAPI), Some(placeholder(1)), "kept once");
}

#[test]
fn a_deleted_dll_reads_as_reverted() {
    let bottle = Bottle::new();
    let source = bottle.source(NVAPI, &ours(1));
    bottle.mirror(NVAPI, &source);
    fs::remove_file(bottle.file(NVAPI)).unwrap();
    assert_eq!(bottle.mirror.state(NVAPI), FileState::Reverted);
}

#[test]
fn a_newer_release_replaces_an_earlier_copy_without_keeping_it() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(1)));
    let report = bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(2)));
    assert_eq!(
        outcome(&report),
        (FileState::Patched, FileState::Patched, Outcome::Patched)
    );
    assert_eq!(bottle.read(NVAPI), Some(ours(2)));
    assert_eq!(bottle.kept(NVAPI), Some(placeholder(1)));
}

#[test]
fn a_copy_cuvee_signed_is_never_kept_as_an_original() {
    // Cuvee's record is gone, but its copy of an earlier release is there.
    let bottle = Bottle::new();
    bottle.put(NVAPI, &ours(1));
    let report = bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(2)));
    assert_eq!(report.outcome, Outcome::Patched);
    assert_eq!(bottle.kept(NVAPI), None);
    assert_eq!(
        bottle.mirror.restore(NVAPI, Copier::Gptk).outcome,
        Outcome::Removed
    );
    assert_eq!(bottle.read(NVAPI), None);
}

#[test]
fn a_damaged_copy_cuvee_signed_is_never_kept_either() {
    let bottle = Bottle::new();
    let mut damaged = ours(1);
    let middle = damaged.len() / 2;
    damaged[middle] ^= 1;
    bottle.put(NVAPI, &damaged);
    bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(2)));
    assert_eq!(bottle.kept(NVAPI), None);
}

#[test]
fn the_same_bytes_there_already_are_recorded_not_kept() {
    let bottle = Bottle::new();
    let apple = signed_dll(Some(foreign_identity()), 1);
    bottle.put(NVNGX, &apple);
    let report = bottle.mirror(NVNGX, &bottle.source(NVNGX, &apple));
    assert_eq!(
        outcome(&report),
        (FileState::Original, FileState::Patched, Outcome::Patched)
    );
    assert_eq!(bottle.kept(NVNGX), None);
    assert_eq!(
        bottle.record(),
        Some(format!("{NVNGX} {} gptk\n", digest::sha256_hex(&apple)))
    );
}

#[test]
fn a_write_that_fails_leaves_the_file_and_the_record_as_they_were() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    let source = bottle.source(NVAPI, &ours(1));
    let system32 = &bottle.mirror.system32;
    fs::set_permissions(system32, fs::Permissions::from_mode(0o555)).unwrap();
    let report = bottle.mirror(NVAPI, &source);
    fs::set_permissions(system32, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        matches!(report.outcome, Outcome::Failed { .. }),
        "{report:?}"
    );
    assert_eq!(report.after, FileState::Original);
    assert_eq!(bottle.read(NVAPI), Some(placeholder(1)));
    assert_eq!(bottle.record(), None);
}

#[test]
fn a_write_after_another_dll_puts_back_the_record_it_had() {
    let bottle = Bottle::new();
    bottle.mirror(NVNGX, &bottle.source(NVNGX, &ours(1)));
    let record = bottle.record();
    let source = bottle.source(NVAPI, &ours(1));
    let system32 = &bottle.mirror.system32;
    fs::set_permissions(system32, fs::Permissions::from_mode(0o555)).unwrap();
    let report = bottle.mirror(NVAPI, &source);
    fs::set_permissions(system32, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        matches!(report.outcome, Outcome::Failed { .. }),
        "{report:?}"
    );
    assert_eq!(bottle.record(), record);
}

#[test]
fn restore_puts_the_kept_file_back_and_forgets_it() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(1)));
    let report = bottle.mirror.restore(NVAPI, Copier::Gptk);
    assert_eq!(
        outcome(&report),
        (
            FileState::Patched,
            FileState::Original,
            Outcome::Restored {
                signature_verified: true
            }
        )
    );
    assert_eq!(bottle.read(NVAPI), Some(placeholder(1)));
    assert_eq!((bottle.kept(NVAPI), bottle.record()), (None, None));
    assert_eq!(
        bottle.mirror.restore(NVAPI, Copier::Gptk).outcome,
        Outcome::Unchanged
    );
}

#[test]
fn restore_removes_a_dll_that_was_not_there_before() {
    let bottle = Bottle::new();
    bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(1)));
    let report = bottle.mirror.restore(NVAPI, Copier::Gptk);
    assert_eq!(
        outcome(&report),
        (FileState::Patched, FileState::Original, Outcome::Removed)
    );
    assert_eq!(bottle.read(NVAPI), None);
}

#[test]
fn restore_leaves_a_dll_replaced_since_and_says_so() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(1)));
    bottle.put(NVAPI, &placeholder(2));
    let report = bottle.mirror.restore(NVAPI, Copier::Gptk);
    assert_eq!(
        outcome(&report),
        (
            FileState::Reverted,
            FileState::Reverted,
            Outcome::Refused {
                reason: format!(
                    "{NVAPI} was replaced after Cuvee put it there, so it was left as it is"
                )
            }
        )
    );
    assert_eq!(bottle.read(NVAPI), Some(placeholder(2)));
    assert_eq!(bottle.kept(NVAPI), Some(placeholder(1)));
}

#[test]
fn restore_of_a_dll_that_is_the_kept_one_again_only_forgets() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(1)));
    bottle.put(NVAPI, &placeholder(1));
    let report = bottle.mirror.restore(NVAPI, Copier::Gptk);
    assert_eq!(
        outcome(&report),
        (FileState::Reverted, FileState::Original, Outcome::Unchanged)
    );
    assert_eq!(bottle.read(NVAPI), Some(placeholder(1)));
    assert_eq!((bottle.kept(NVAPI), bottle.record()), (None, None));
}

#[test]
fn restore_drops_a_file_kept_by_a_run_that_stopped_before_recording() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    fs::create_dir_all(&bottle.mirror.kept).unwrap();
    fs::write(bottle.mirror.kept.join(NVAPI), placeholder(1)).unwrap();
    assert_eq!(
        bottle.mirror.restore(NVAPI, Copier::Gptk).outcome,
        Outcome::Unchanged
    );
    assert_eq!(bottle.kept(NVAPI), None);
    assert_eq!(bottle.read(NVAPI), Some(placeholder(1)));
}

#[test]
fn restoring_one_dll_keeps_the_other_s_record() {
    let bottle = Bottle::new();
    bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(1)));
    bottle.mirror(NVNGX, &bottle.source(NVNGX, &ours(2)));
    bottle.mirror.restore(NVAPI, Copier::Gptk);
    assert_eq!(
        bottle.record(),
        Some(format!("{NVNGX} {} gptk\n", digest::sha256_hex(&ours(2))))
    );
    assert_eq!(bottle.mirror.state(NVNGX), FileState::Patched);
}

#[test]
fn a_record_cuvee_did_not_write_stops_everything() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    fs::create_dir_all(bottle.mirror.record.parent().unwrap()).unwrap();
    fs::write(&bottle.mirror.record, "nonsense").unwrap();
    let reason = format!(
        "{} is not a record Cuvee wrote",
        bottle.mirror.record.display()
    );
    let unrecognised = FileState::Unrecognised {
        reason: reason.clone(),
    };
    assert_eq!(bottle.mirror.state(NVAPI), unrecognised);
    let report = bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(1)));
    assert_eq!(
        report.outcome,
        Outcome::Refused {
            reason: reason.clone()
        }
    );
    assert_eq!(
        bottle.mirror.restore(NVAPI, Copier::Gptk).outcome,
        Outcome::Failed { reason }
    );
    assert_eq!(bottle.read(NVAPI), Some(placeholder(1)));
}

#[test]
fn a_record_that_cannot_be_read_stops_everything() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    // A folder where the record should be.
    fs::create_dir_all(&bottle.mirror.record).unwrap();
    let state = bottle.mirror.state(NVAPI);
    assert!(
        matches!(&state, FileState::Unrecognised { reason } if reason.contains("could not be read")),
        "{state:?}"
    );
    let report = bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(1)));
    assert!(
        matches!(report.outcome, Outcome::Refused { .. }),
        "{report:?}"
    );
    assert_eq!(bottle.read(NVAPI), Some(placeholder(1)));
}

#[test]
fn status_reports_without_changing_anything() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    let report = bottle.mirror.status(NVAPI);
    assert_eq!(
        outcome(&report),
        (FileState::Original, FileState::Original, Outcome::Unchanged)
    );
    assert_eq!(bottle.record(), None);
}

#[test]
fn what_a_mirror_writes_is_named_for_the_writability_check() {
    let bottle = Bottle::new();
    let (existing, created) = bottle.mirror.written();
    for dll in MIRRORED {
        assert!(existing.contains(&bottle.file(dll)));
        assert!(created.contains(&bottle.mirror.kept.join(dll)));
    }
    assert!(existing.contains(&bottle.mirror.record));
    assert!(created.contains(&bottle.mirror.record));
}

#[test]
fn a_dll_dxmt_does_not_have_is_refused_in_dxmt_s_name() {
    let bottle = Bottle::new();
    let report = bottle.mirror_by(NVNGX, &bottle.gptk().join(NVNGX), Copier::Dxmt);
    assert_eq!(
        report.outcome,
        Outcome::Refused {
            reason: format!("DXMT has no {NVNGX}")
        }
    );
}

#[test]
fn replacing_the_other_mirror_s_copy_says_so_and_keeps_the_original() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(1)));
    let report = bottle.mirror_by(NVAPI, &bottle.source(NVAPI, &ours(2)), Copier::Dxmt);
    assert_eq!(
        outcome(&report),
        (FileState::Patched, FileState::Patched, Outcome::Patched)
    );
    assert_eq!(report.note.as_deref(), Some("Replaced GPTK's copy."));
    assert_eq!(bottle.kept(NVAPI), Some(placeholder(1)));
    assert_eq!(
        bottle.record(),
        Some(format!("{NVAPI} {} dxmt\n", digest::sha256_hex(&ours(2))))
    );
    bottle.mirror.restore(NVAPI, Copier::Dxmt);
    assert_eq!(bottle.read(NVAPI), Some(placeholder(1)));
}

#[test]
fn gptk_replacing_dxmt_s_copy_says_so() {
    let bottle = Bottle::new();
    bottle.mirror_by(NVAPI, &bottle.source(NVAPI, &ours(1)), Copier::Dxmt);
    let report = bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(2)));
    assert_eq!(report.note.as_deref(), Some("Replaced DXMT's copy."));
}

#[test]
fn the_other_mirror_s_copy_with_the_same_bytes_is_still_replaced() {
    let bottle = Bottle::new();
    let source = bottle.source(NVAPI, &ours(1));
    bottle.mirror_by(NVAPI, &source, Copier::Dxmt);
    let report = bottle.mirror(NVAPI, &source);
    assert_eq!(report.outcome, Outcome::Patched);
    assert_eq!(report.note.as_deref(), Some("Replaced DXMT's copy."));
}

#[test]
fn a_dll_that_already_has_the_bytes_but_is_not_mirrored_yet_is_a_change() {
    // The same bytes, put there by hand: the mirror keeps the file and
    // records its copy, so the bottle changes.
    let bottle = Bottle::new();
    bottle.put(NVAPI, &ours(1));
    let report = bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(1)));
    assert_eq!(
        outcome(&report),
        (FileState::Original, FileState::Patched, Outcome::Patched)
    );
    assert_eq!(report.note, None);
}

#[test]
fn the_same_mirror_again_says_nothing() {
    let bottle = Bottle::new();
    bottle.mirror_by(NVAPI, &bottle.source(NVAPI, &ours(1)), Copier::Dxmt);
    let report = bottle.mirror_by(NVAPI, &bottle.source(NVAPI, &ours(2)), Copier::Dxmt);
    assert_eq!(report.outcome, Outcome::Patched);
    assert_eq!(report.note, None);
}

#[test]
fn a_copy_replaced_since_is_not_called_the_other_mirror_s() {
    let bottle = Bottle::new();
    bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(1)));
    bottle.put(NVAPI, &placeholder(2));
    let report = bottle.mirror_by(NVAPI, &bottle.source(NVAPI, &ours(2)), Copier::Dxmt);
    assert_eq!(report.outcome, Outcome::Patched);
    assert_eq!(report.note, None);
}

#[test]
fn a_copy_the_other_mirror_wrote_is_never_kept_as_an_original() {
    // No file before GPTK's, and GPTK's copy is signed by Apple, not Cuvee.
    let bottle = Bottle::new();
    let apple = signed_dll(Some(foreign_identity()), 1);
    bottle.mirror(NVNGX, &bottle.source(NVNGX, &apple));
    let report = bottle.mirror_by(NVNGX, &bottle.source(NVNGX, &ours(2)), Copier::Dxmt);
    assert_eq!(report.outcome, Outcome::Patched);
    assert_eq!(bottle.kept(NVNGX), None);
    assert_eq!(
        bottle.mirror.restore(NVNGX, Copier::Dxmt).outcome,
        Outcome::Removed
    );
    assert_eq!(bottle.read(NVNGX), None);
}

#[test]
fn a_record_line_without_a_copier_is_gptk_s() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &ours(1));
    bottle.write_record(&format!("{NVAPI} {}\n", digest::sha256_hex(&ours(1))));
    assert_eq!(bottle.mirror.state(NVAPI), FileState::Patched);
    let report = bottle.mirror_by(NVAPI, &bottle.source(NVAPI, &ours(2)), Copier::Dxmt);
    assert_eq!(report.note.as_deref(), Some("Replaced GPTK's copy."));
}

#[test]
fn a_record_naming_no_known_mirror_stops_everything() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &ours(1));
    let hash = digest::sha256_hex(&ours(1));
    let reason = format!(
        "{} is not a record Cuvee wrote",
        bottle.mirror.record.display()
    );
    for text in [
        format!("{NVAPI} {hash} vkd3d\n"),
        format!("{NVAPI} {hash} gptk extra\n"),
    ] {
        bottle.write_record(&text);
        assert_eq!(
            bottle.mirror.state(NVAPI),
            FileState::Unrecognised {
                reason: reason.clone()
            },
            "{text}"
        );
    }
}

#[test]
fn restore_leaves_the_other_mirror_s_copy_for_its_own() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(1)));
    let report = bottle.mirror.restore(NVAPI, Copier::Dxmt);
    assert_eq!(
        outcome(&report),
        (FileState::Patched, FileState::Patched, Outcome::Unchanged)
    );
    assert_eq!(
        report.note.as_deref(),
        Some("This is GPTK's copy, so GPTK's Restore puts it back.")
    );
    assert_eq!(bottle.read(NVAPI), Some(ours(1)));
    assert_eq!(bottle.kept(NVAPI), Some(placeholder(1)));
    assert_eq!(
        bottle.mirror.restore(NVAPI, Copier::Gptk).outcome,
        Outcome::Restored {
            signature_verified: true
        }
    );
    assert_eq!(bottle.read(NVAPI), Some(placeholder(1)));
}

#[test]
fn restore_puts_back_what_came_before_either_copy() {
    // GPTK's copy replaced the original, DXMT's replaced GPTK's.
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(1)));
    bottle.mirror_by(NVAPI, &bottle.source(NVAPI, &ours(2)), Copier::Dxmt);
    assert_eq!(
        bottle.mirror.restore(NVAPI, Copier::Gptk).outcome,
        Outcome::Unchanged
    );
    bottle.mirror.restore(NVAPI, Copier::Dxmt);
    assert_eq!(bottle.read(NVAPI), Some(placeholder(1)));
    assert_eq!(bottle.record(), None);
}

#[test]
fn a_view_says_whose_copy_each_dll_is() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    let copier = |dll| bottle.mirror.view(dll).copier;
    assert_eq!((copier(NVAPI), copier(NVNGX)), (None, None));
    bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(1)));
    bottle.mirror_by(NVNGX, &bottle.source(NVNGX, &ours(2)), Copier::Dxmt);
    assert_eq!(
        (copier(NVAPI), copier(NVNGX)),
        (Some(Copier::Gptk), Some(Copier::Dxmt))
    );
    let view = bottle.mirror.view(NVAPI);
    assert_eq!(view.file, bottle.mirror.status(NVAPI));
    // Replaced since: still GPTK's to put back.
    bottle.put(NVAPI, &placeholder(2));
    assert_eq!(copier(NVAPI), Some(Copier::Gptk));
}

#[test]
fn a_dll_replaced_since_stays_the_copy_of_the_mirror_that_wrote_it() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    bottle.put(NVNGX, &placeholder(1));
    bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(1)));
    bottle.mirror_by(NVNGX, &bottle.source(NVNGX, &ours(2)), Copier::Dxmt);
    bottle.put(NVAPI, &placeholder(2));
    fs::remove_file(bottle.file(NVNGX)).unwrap();
    let seen = |dll| {
        let view = bottle.mirror.view(dll);
        (view.file.after, view.copier)
    };
    assert_eq!(seen(NVAPI), (FileState::Reverted, Some(Copier::Gptk)));
    assert_eq!(seen(NVNGX), (FileState::Reverted, Some(Copier::Dxmt)));
}

#[test]
fn a_record_that_cannot_be_read_names_no_mirror() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    bottle.write_record(&format!(
        "{NVAPI} {} dxmt extra\n",
        digest::sha256_hex(&placeholder(1))
    ));
    let view = bottle.mirror.view(NVAPI);
    assert!(matches!(view.file.after, FileState::Unrecognised { .. }));
    assert_eq!(view.copier, None);
}

/// Whether each mirror's Restore of `bottle` has work, with the root in
/// state `trusted`: (GPTK's, DXMT's).
fn has_work(bottle: &Bottle, trusted: FileState) -> (bool, bool) {
    (
        bottle.mirror.restore_has_work(Copier::Gptk, &trusted),
        bottle.mirror.restore_has_work(Copier::Dxmt, &trusted),
    )
}

#[test]
fn restore_has_work_where_its_own_copy_is_there_and_not_the_other_s() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    bottle.mirror_by(NVAPI, &bottle.source(NVAPI, &ours(1)), Copier::Dxmt);
    assert_eq!(has_work(&bottle, FileState::Original), (false, true));
}

#[test]
fn restore_has_work_where_its_copy_was_put_back_by_hand() {
    // Restore only forgets the record, which turns the row original.
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    bottle.mirror_by(NVAPI, &bottle.source(NVAPI, &ours(1)), Copier::Dxmt);
    bottle.put(NVAPI, &placeholder(1));
    assert_eq!(has_work(&bottle, FileState::Original), (false, true));
}

#[test]
fn restore_has_no_work_where_its_copy_was_replaced_by_something_else() {
    // Restore refuses the DLL and leaves it as it is.
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    bottle.mirror_by(NVAPI, &bottle.source(NVAPI, &ours(1)), Copier::Dxmt);
    bottle.put(NVAPI, &placeholder(2));
    assert_eq!(has_work(&bottle, FileState::Original), (false, false));
}

#[test]
fn restore_has_no_work_on_a_bottle_neither_mirror_wrote_to() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    assert_eq!(has_work(&bottle, FileState::Original), (false, false));
}

#[test]
fn restore_has_work_where_the_root_is_trusted_and_no_copy_needs_it() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    assert_eq!(has_work(&bottle, FileState::Patched), (true, true));
}

#[test]
fn the_root_the_other_mirror_s_copy_needs_gives_restore_no_work() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(1)));
    assert_eq!(has_work(&bottle, FileState::Patched), (true, false));
}

#[test]
fn a_copy_replaced_since_needs_no_root() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(1)));
    bottle.put(NVAPI, &placeholder(2));
    assert_eq!(has_work(&bottle, FileState::Patched), (true, true));
}

#[test]
fn restore_has_no_work_on_a_record_that_cannot_be_read() {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    bottle.write_record("not a record\n");
    assert_eq!(has_work(&bottle, FileState::Original), (false, false));
}

// MARK: CrossOver's placeholders put back over a copy

/// The placeholder Wine writes into system32 when it updates a prefix,
/// with its mark where Wine puts it.
fn wine_placeholder(variant: u8) -> Vec<u8> {
    let mut data = placeholder(variant);
    data[PLACEHOLDER_AT..PLACEHOLDER_AT + PLACEHOLDER_MARK.len()].copy_from_slice(PLACEHOLDER_MARK);
    data
}

/// A bottle with GPTK's copy of nvapi64.dll over CrossOver's placeholder.
fn mirrored() -> Bottle {
    let bottle = Bottle::new();
    bottle.put(NVAPI, &placeholder(1));
    bottle.mirror(NVAPI, &bottle.source(NVAPI, &ours(1)));
    bottle
}

#[test]
fn a_copy_crossover_put_its_placeholder_over_is_named_so() {
    let bottle = mirrored();
    bottle.put(NVAPI, &wine_placeholder(2));
    let view = bottle.mirror.view(NVAPI);
    assert_eq!(view.file.after, FileState::Reverted);
    assert_eq!(view.copier, Some(Copier::Gptk));
    assert!(view.crossover_put_back);
}

#[test]
fn a_copy_still_there_or_replaced_by_another_file_is_not_crossover_s_doing() {
    let bottle = mirrored();
    assert!(!bottle.mirror.view(NVAPI).crossover_put_back);
    bottle.put(NVAPI, &placeholder(2));
    let view = bottle.mirror.view(NVAPI);
    assert_eq!(view.file.after, FileState::Reverted);
    assert!(!view.crossover_put_back);
}

#[test]
fn restore_forgets_a_copy_crossover_put_its_placeholder_over() {
    let bottle = mirrored();
    bottle.put(NVAPI, &wine_placeholder(2));
    let report = bottle.mirror.restore(NVAPI, Copier::Gptk);
    assert_eq!(report.outcome, Outcome::Unchanged, "{report:?}");
    assert_eq!(bottle.read(NVAPI), Some(wine_placeholder(2)));
    assert_eq!(bottle.record(), None);
}

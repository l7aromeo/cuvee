//! Reading and writing ntdll.so with every switch that edits it, on
//! made-up files in temporary folders.

use std::fs;
use std::sync::atomic::Ordering;

use super::testing::{
    copies_26_call, layout_27, ntdll_with, shipped, shipped_26, shipped_26_with_teb, shipped_arm,
    undone, with_room,
};
use super::*;
use crate::library::harness::RefusesOne;
use crate::patch::testing::FakeSigner;
use crate::rosetta_cpu::sites::testing::{text, text_of};
use crate::testing::tempdir;
use tempfile::TempDir;

thread_local! {
    /// The test's signer: what it signed verifies for the rest of the test.
    static SIGNER: FakeSigner = FakeSigner::default();
}

/// Takes `data` as signed, as the WINELOADER switch would have left it.
fn signed(data: &[u8]) -> Vec<u8> {
    SIGNER.with(|s| s.contents.lock().unwrap().push(data.to_vec()));
    data.to_vec()
}

fn ntdll(dir: &TempDir) -> Ntdll {
    Ntdll {
        arch: Arch::Intel,
        label: "ntdll.so (x86_64)".into(),
        installed: dir.path().join("app/ntdll.so"),
        keep: dir.path().join("keep/ntdll.so"),
    }
}

fn put(path: &Path, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

/// A folder with `data` installed.
fn with(data: &[u8]) -> (TempDir, Ntdll) {
    let dir = tempdir();
    let n = ntdll(&dir);
    put(&n.installed, data);
    (dir, n)
}

fn state(n: &Ntdll, part: Part) -> FileState {
    SIGNER.with(|s| n.status(part, s).after)
}

fn reason(state: FileState) -> String {
    match state {
        FileState::Unrecognised { reason, .. } => reason,
        other => panic!("expected an unsupported build, got {other:?}"),
    }
}

/// What the file holds with each of the WINELOADER and CPU switches on or
/// off, from `original`.
fn expected(original: &[u8], wineloader: bool, cpu: bool) -> Vec<u8> {
    let edits = Edits {
        wineloader,
        library: cpu,
        cpu,
    };
    let reading = Reading::of(original.to_vec(), Arch::Intel).unwrap();
    reading.render(original, edits).unwrap()
}

/// What turning `part` on or off asks for: the CPU part with the library
/// it needs, as the CPU switch does with the shader switch off.
fn changes(part: Part, on: bool) -> Vec<Change> {
    match part {
        Part::CpuFeatures => vec![(Part::Library, on), (part, on)],
        part => vec![(part, on)],
    }
}

fn set_with(n: &Ntdll, part: Part, on: bool, signer: &FakeSigner) -> FileReport {
    n.set(part, &changes(part, on), signer)
}

fn set(n: &Ntdll, part: Part, on: bool) -> FileReport {
    SIGNER.with(|s| set_with(n, part, on, s))
}

/// Where `data`'s load commands end.
fn commands_end(data: &[u8]) -> usize {
    HEADER_LEN + counts(data).1 as usize
}

#[test]
fn a_shipped_file_holds_neither_part() {
    let (_dir, n) = with(&shipped());
    assert_eq!(state(&n, Part::Wineloader), FileState::Original);
    assert_eq!(state(&n, Part::CpuFeatures), FileState::Original);
}

/// The tests on real files, which skip where there are none, start from
/// what `undone` gives.
#[test]
fn every_edit_undone_is_the_shipped_file() {
    let edited = expected(&shipped(), true, true);
    assert_ne!(edited, shipped());
    assert_eq!(undone(edited, Arch::Intel), shipped());
}

#[test]
fn cpu_features_add_a_weak_load_last_and_rewrite_both_sites() {
    let (_dir, n) = with(&shipped());
    let signer = FakeSigner::default();
    let report = set_with(&n, Part::CpuFeatures, true, &signer);
    assert_eq!(report.outcome, Outcome::Patched, "{report:?}");
    assert_eq!(report.after, FileState::Patched);
    assert_eq!(signer.signed.load(Ordering::SeqCst), 1);
    assert_eq!(
        *signer.identifiers.lock().unwrap(),
        [Some("ntdll".to_owned())]
    );
    let data = fs::read(&n.installed).unwrap();
    let before = shipped();
    let (count, size) = counts(&before);
    assert_eq!(counts(&data), (count + 1, size + 56));
    let at = commands_end(&before);
    let mut command = Vec::new();
    for value in [0x8000_0018_u32, 56, 24, 2, 0, 0] {
        command.extend(value.to_le_bytes());
    }
    command.extend(b"@loader_path/cuvee.dylib");
    command.resize(56, 0);
    assert_eq!(data[at..at + 56], command);
    let text_at = Image::parse(&data).unwrap().sections[0].offset as usize;
    let found = layout_27().find(&data[text_at..], text_at).unwrap();
    assert!(found.iter().all(|f| f.patched));
    assert_eq!(fs::read(&n.keep).unwrap(), before);
    assert_eq!(state(&n, Part::Wineloader), FileState::Original);
}

/// Every order of turning both switches on and off: each step leaves the
/// other part as it was, the kept original is the shipped file throughout,
/// and the last step puts the shipped file back byte for byte.
#[test]
fn both_switches_compose_in_every_order() {
    use Part::{CpuFeatures as C, Wineloader as W};
    let orders: [[(Part, bool); 4]; 4] = [
        [(W, true), (C, true), (W, false), (C, false)],
        [(W, true), (C, true), (C, false), (W, false)],
        [(C, true), (W, true), (W, false), (C, false)],
        [(C, true), (W, true), (C, false), (W, false)],
    ];
    let original = shipped();
    for order in orders {
        let (_dir, n) = with(&original);
        let (mut w, mut c) = (false, false);
        for (part, on) in order {
            let report = set(&n, part, on);
            match part {
                W => w = on,
                C => c = on,
                Part::Library => unreachable!("not a switch"),
            }
            let want = if on {
                Outcome::Patched
            } else {
                // The edit left is signed ad hoc again; with none left the
                // shipped file is back with its own signature, which the
                // made-up files do not carry.
                Outcome::Restored {
                    signature_verified: w || c,
                }
            };
            assert_eq!(report.outcome, want, "{order:?} {part:?} {on}");
            assert_eq!(
                fs::read(&n.installed).unwrap(),
                expected(&original, w, c),
                "{order:?} after {part:?} {on}"
            );
            let held = |on| {
                if on {
                    FileState::Patched
                } else {
                    FileState::Original
                }
            };
            assert_eq!(state(&n, W), held(w), "{order:?} after {part:?} {on}");
            assert_eq!(state(&n, C), held(c), "{order:?} after {part:?} {on}");
            assert_eq!(fs::read(&n.keep).unwrap(), original, "{order:?}");
        }
        assert_eq!(fs::read(&n.installed).unwrap(), original, "{order:?}");
    }
}

#[test]
fn turning_a_part_on_twice_or_off_twice_writes_nothing() {
    let (_dir, n) = with(&shipped());
    set(&n, Part::CpuFeatures, true);
    let signer = FakeSigner::default();
    signer
        .contents
        .lock()
        .unwrap()
        .push(fs::read(&n.installed).unwrap());
    let again = set_with(&n, Part::CpuFeatures, true, &signer);
    assert_eq!(again.outcome, Outcome::Unchanged);
    assert_eq!(signer.signed.load(Ordering::SeqCst), 0);
    let off = set_with(&n, Part::Wineloader, false, &signer);
    assert_eq!(off.outcome, Outcome::Unchanged);
    assert_eq!(signer.signed.load(Ordering::SeqCst), 0);
}

#[test]
fn a_file_hidden_before_both_switches_shared_it_takes_the_cpu_part_too() {
    // As the WINELOADER switch left it: the entry renamed, the shipped
    // file kept where both switches keep it.
    let original = shipped();
    let hidden = signed(&expected(&original, true, false));
    let (_dir, n) = with(&hidden);
    put(&n.keep, &original);
    assert_eq!(state(&n, Part::Wineloader), FileState::Patched);
    let on = set(&n, Part::CpuFeatures, true);
    assert_eq!(on.outcome, Outcome::Patched, "{on:?}");
    assert_eq!(on.note, None);
    assert_eq!(
        fs::read(&n.installed).unwrap(),
        expected(&original, true, true)
    );
    set(&n, Part::CpuFeatures, false);
    assert_eq!(fs::read(&n.installed).unwrap(), hidden);
    set(&n, Part::Wineloader, false);
    assert_eq!(fs::read(&n.installed).unwrap(), original);
}

#[test]
fn a_file_edited_with_no_original_kept_takes_no_further_edit() {
    // Changed some other way than by Cuvee, which keeps the original first:
    // a switch turned on here could never be turned off.
    let original = shipped();
    for (data, part) in [
        (signed(&expected(&original, true, false)), Part::CpuFeatures),
        (signed(&expected(&original, false, true)), Part::Wineloader),
    ] {
        let (_dir, n) = with(&data);
        assert_eq!(reason(state(&n, part)), NOT_KEPT, "{part:?}");
        let report = set(&n, part, true);
        assert_eq!(
            report.outcome,
            Outcome::Refused {
                reason: format!(
                    "{NOT_KEPT}. This build is not supported, so it was left untouched."
                )
            },
            "{part:?}"
        );
        assert_eq!(fs::read(&n.installed).unwrap(), data);
        assert!(!n.keep.exists(), "an edited file is never kept");
        // The edit there reads as it is and cannot be undone either.
        let other = match part {
            Part::CpuFeatures => Part::Wineloader,
            Part::Wineloader | Part::Library => Part::CpuFeatures,
        };
        assert_eq!(state(&n, other), FileState::Patched);
        let off = set(&n, other, false);
        let Outcome::Refused { reason } = off.outcome else {
            panic!("{off:?}")
        };
        assert!(
            reason.starts_with("No original of this file was kept"),
            "{reason}"
        );
        assert_eq!(fs::read(&n.installed).unwrap(), data);
    }
}

#[test]
fn an_unsigned_edit_with_no_original_kept_is_signed_again() {
    let original = shipped();
    let data = expected(&original, true, false);
    let (_dir, n) = with(&data);
    assert_eq!(state(&n, Part::Wineloader), FileState::PatchedUnsigned);
    let report = set(&n, Part::Wineloader, true);
    assert_eq!(report.outcome, Outcome::Patched, "{report:?}");
    assert_eq!(report.note.as_deref(), Some(REDONE_FROM_INSTALLED));
    assert_eq!(fs::read(&n.installed).unwrap(), data);
    assert!(!n.keep.exists(), "an edited file is never kept");
}

#[test]
fn an_edit_that_could_not_be_signed_again_does_not_say_it_was_redone() {
    let data = expected(&shipped(), true, false);
    let (_dir, n) = with(&data);
    let signer = RefusesOne {
        inner: &FakeSigner::default(),
        refuse: "ntdll",
    };
    let report = n.set(Part::Wineloader, &[(Part::Wineloader, true)], &signer);
    assert!(
        matches!(report.outcome, Outcome::Failed { .. }),
        "{report:?}"
    );
    assert_eq!(report.note, None);
    assert_eq!(fs::read(&n.installed).unwrap(), data);
}

/// Cuvee knows nothing here to take out, so turning a part off is done.
#[test]
fn turning_off_a_part_that_has_no_place_here_does_nothing() {
    let other = ntdll_with(crate::wineloader::NAME, &text_of(&[vec![0x90; 8]]));
    let (_dir, n) = with(&other);
    let report = set(&n, Part::CpuFeatures, false);
    assert_eq!(report.outcome, Outcome::Unchanged, "{report:?}");
    assert_eq!(fs::read(&n.installed).unwrap(), other);
}

#[test]
fn a_kept_file_of_another_build_is_never_replaced() {
    let (_dir, n) = with(&shipped());
    let other_build = ntdll_with(crate::wineloader::NAME, &text_of(&[vec![0x90; 8]]));
    put(&n.keep, &other_build);
    let report = set(&n, Part::CpuFeatures, true);
    let Outcome::Refused { reason } = report.outcome else {
        panic!("{report:?}")
    };
    assert!(
        reason.contains("holds the original of another build"),
        "{reason}"
    );
    assert_eq!(fs::read(&n.keep).unwrap(), other_build);
    assert_eq!(fs::read(&n.installed).unwrap(), shipped());
    assert_eq!(
        n.refusal(&changes(Part::CpuFeatures, true), &FakeSigner::default()),
        Some(reason)
    );
}

#[test]
fn a_kept_file_no_build_cuvee_knows_is_never_replaced() {
    let (_dir, n) = with(&shipped());
    put(&n.keep, b"not a binary");
    let report = set(&n, Part::Wineloader, true);
    let Outcome::Refused { reason } = report.outcome else {
        panic!("{report:?}")
    };
    assert!(reason.contains("is no build Cuvee knows"), "{reason}");
    assert_eq!(fs::read(&n.keep).unwrap(), b"not a binary");
}

#[test]
fn a_kept_file_holding_edits_gives_way_to_this_builds_original() {
    let original = shipped();
    let (_dir, n) = with(&original);
    put(&n.keep, &expected(&original, true, false));
    let report = set(&n, Part::CpuFeatures, true);
    assert_eq!(report.outcome, Outcome::Patched, "{report:?}");
    assert_eq!(fs::read(&n.keep).unwrap(), original);
}

#[test]
fn a_build_without_room_for_the_load_command_cannot_take_the_cpu_part() {
    for room in [0, 48, 55] {
        let original = with_room(&shipped(), room);
        let (_dir, n) = with(&original);
        let status = n.status(Part::CpuFeatures, &FakeSigner::default());
        assert_eq!(reason(status.after.clone()), NO_ROOM, "{room}");
        assert_eq!(
            status.note,
            Some(format!(
                "the command needs 56 bytes after the load commands, and there are {room}"
            ))
        );
        let report = set(&n, Part::CpuFeatures, true);
        assert_eq!(
            report.outcome,
            Outcome::Refused {
                reason: format!(
                    "{NO_ROOM}. This build is not supported, so it was left untouched."
                )
            }
        );
        assert_eq!(fs::read(&n.installed).unwrap(), original);
        // WINELOADER still goes both ways on it.
        assert_eq!(set(&n, Part::Wineloader, true).outcome, Outcome::Patched);
        set(&n, Part::Wineloader, false);
        assert_eq!(fs::read(&n.installed).unwrap(), original);
    }
    let (_dir, n) = with(&with_room(&shipped(), 56));
    assert_eq!(set(&n, Part::CpuFeatures, true).outcome, Outcome::Patched);
}

#[test]
fn room_that_is_not_zero_is_no_room() {
    let mut original = shipped();
    let end = commands_end(&original);
    original[end + 60] = 1;
    let (_dir, n) = with(&original);
    let status = n.status(Part::CpuFeatures, &FakeSigner::default());
    assert_eq!(reason(status.after), NO_ROOM);
    assert!(status.note.unwrap().ends_with("are not all zero"));
}

#[test]
fn a_file_without_a_signature_cannot_take_the_cpu_part() {
    let original = crate::macho::testing::unsigned(&shipped());
    let (_dir, n) = with(&original);
    assert_eq!(reason(state(&n, Part::CpuFeatures)), NOT_SIGNED);
}

#[test]
fn an_unknown_get_context_thread_leaves_wineloader_working() {
    let original = ntdll_with(crate::wineloader::NAME, &text_of(&[vec![0x90; 32]]));
    let (_dir, n) = with(&original);
    let status = n.status(Part::CpuFeatures, &FakeSigner::default());
    assert_eq!(reason(status.after), UNKNOWN_CONTEXT_CODE);
    let note = status.note.unwrap();
    assert!(
        note.contains("CrossOver 27: the thread's own registers was not found"),
        "{note}"
    );
    assert!(note.contains("CrossOver 26:"), "{note}");
    assert_eq!(set(&n, Part::Wineloader, true).outcome, Outcome::Patched);
    assert_eq!(set(&n, Part::Wineloader, false).after, FileState::Original);
    assert_eq!(fs::read(&n.installed).unwrap(), original);
}

#[test]
fn an_unknown_wineloader_entry_leaves_the_cpu_part_working() {
    let original = ntdll_with(b"WINELOADERX", &text(&layout_27()));
    let (_dir, n) = with(&original);
    reason(state(&n, Part::Wineloader));
    assert_eq!(set(&n, Part::CpuFeatures, true).outcome, Outcome::Patched);
    set(&n, Part::CpuFeatures, false);
    assert_eq!(fs::read(&n.installed).unwrap(), original);
}

#[test]
fn an_unknown_wineloader_entry_names_its_site() {
    let original = ntdll_with(b"WINELOADERX", &text(&layout_27()));
    let (_dir, n) = with(&original);
    let FileState::Unrecognised { site, .. } = state(&n, Part::Wineloader) else {
        panic!("judged an unknown WINELOADER entry");
    };
    assert_eq!(site.as_deref(), Some("WINELOADER"));
}

#[test]
fn unknown_cpu_code_names_no_site() {
    let original = ntdll_with(crate::wineloader::NAME, &text_of(&[vec![0x90; 32]]));
    let (_dir, n) = with(&original);
    assert_eq!(
        state(&n, Part::CpuFeatures),
        FileState::Unrecognised {
            reason: UNKNOWN_CONTEXT_CODE.into(),
            site: None,
        }
    );
}

#[test]
fn crossover_26s_shape_goes_both_ways_too() {
    let original = shipped_26();
    let (_dir, n) = with(&original);
    assert_eq!(set(&n, Part::CpuFeatures, true).outcome, Outcome::Patched);
    assert_eq!(set(&n, Part::Wineloader, true).outcome, Outcome::Patched);
    assert_eq!(
        fs::read(&n.installed).unwrap(),
        expected(&original, true, true)
    );
    set(&n, Part::CpuFeatures, false);
    set(&n, Part::Wineloader, false);
    assert_eq!(fs::read(&n.installed).unwrap(), original);
}

/// `data`, with the first CPU site alone put back as shipped.
fn one_site_of(full: &[u8], original: &[u8]) -> Vec<u8> {
    let text_at = Image::parse(original).unwrap().sections[0].offset as usize;
    let layout = layout_27();
    let found = layout.find(&original[text_at..], text_at).unwrap();
    let mut out = full.to_vec();
    let range = found[0].offset..found[0].offset + layout.sites[0].len();
    out[range.clone()].copy_from_slice(&original[range]);
    out
}

#[test]
fn one_cpu_site_without_the_other_stops_the_other_switches_until_it_is_set() {
    let original = shipped();
    let full = expected(&original, false, true);
    let partly = one_site_of(&full, &original);
    for on in [true, false] {
        let (_dir, n) = with(&partly);
        put(&n.keep, &original);
        assert_eq!(state(&n, Part::CpuFeatures), FileState::PartlyPatched);
        assert!(n.look(Part::CpuFeatures, &FakeSigner::default()).cpu_sites);
        for part in [Part::Wineloader, Part::Library] {
            let Outcome::Refused { reason } = set(&n, part, part == Part::Wineloader).outcome
            else {
                panic!("{part:?} was set")
            };
            assert!(
                reason.contains("holds only part of filling in CPU features"),
                "{reason}"
            );
        }
        assert_eq!(fs::read(&n.installed).unwrap(), partly);
        set(&n, Part::CpuFeatures, on);
        let want = if on { &full } else { &original };
        assert_eq!(&fs::read(&n.installed).unwrap(), want, "{on}");
    }
}

#[test]
fn cpu_sites_without_the_library_are_partly_patched_and_kept_by_the_other_switches() {
    let original = shipped();
    let full = expected(&original, false, true);
    let end = commands_end(&original);
    let mut sites_only = full.clone();
    sites_only[..HEADER_LEN].copy_from_slice(&original[..HEADER_LEN]);
    sites_only[end..end + 56].fill(0);
    let (_dir, n) = with(&sites_only);
    put(&n.keep, &original);
    assert_eq!(state(&n, Part::CpuFeatures), FileState::PartlyPatched);
    let look = n.look(Part::CpuFeatures, &FakeSigner::default());
    assert!(look.cpu_sites && !look.loads);
    set(&n, Part::Wineloader, true);
    set(&n, Part::Wineloader, false);
    assert_eq!(fs::read(&n.installed).unwrap(), sites_only);
    set(&n, Part::Library, true);
    assert_eq!(fs::read(&n.installed).unwrap(), full);
    assert_eq!(state(&n, Part::CpuFeatures), FileState::Patched);
}

#[test]
fn the_library_without_the_cpu_sites_leaves_the_cpu_part_off() {
    let original = shipped();
    let (_dir, n) = with(&original);
    assert_eq!(set(&n, Part::Library, true).outcome, Outcome::Patched);
    let look = n.look(Part::CpuFeatures, &FakeSigner::default());
    assert!(look.loads && !look.cpu_sites);
    assert_eq!(state(&n, Part::Library), FileState::Patched);
    assert_eq!(state(&n, Part::CpuFeatures), FileState::Original);
    let end = commands_end(&original);
    let mut want = expected(&original, false, true)[..end + 56].to_vec();
    want.extend(&original[end + 56..]);
    assert_eq!(fs::read(&n.installed).unwrap(), want);
}

#[test]
fn an_arm64_file_takes_the_short_name_and_no_cpu_part() {
    // The room CrossOver 27.0.0.41428 leaves in its arm64 ntdll.so.
    let original = with_room(&shipped_arm(), 40);
    let (_dir, mut n) = with(&original);
    n.arch = Arch::Arm;
    assert_eq!(reason(state(&n, Part::CpuFeatures)), NOT_UNDER_ROSETTA);
    let refused = set(&n, Part::CpuFeatures, true);
    assert!(
        matches!(refused.outcome, Outcome::Refused { .. }),
        "{refused:?}"
    );
    assert_eq!(set(&n, Part::Library, true).outcome, Outcome::Patched);
    let data = fs::read(&n.installed).unwrap();
    let at = commands_end(&original);
    let mut command = Vec::new();
    for value in [0x8000_0018_u32, 40, 24, 2, 0, 0] {
        command.extend(value.to_le_bytes());
    }
    command.extend(b"@loader_path/cv\0");
    assert_eq!(data[at..at + 40], command);
    assert_eq!(set(&n, Part::Wineloader, true).outcome, Outcome::Patched);
    set(&n, Part::Library, false);
    set(&n, Part::Wineloader, false);
    assert_eq!(fs::read(&n.installed).unwrap(), original);
    // One byte less, and it does not fit.
    let (_dir, mut n) = with(&with_room(&shipped_arm(), 39));
    n.arch = Arch::Arm;
    assert_eq!(reason(state(&n, Part::Library)), NO_ROOM);
}

#[test]
fn a_file_for_the_other_processor_is_unknown() {
    for (data, arch, why) in [
        (shipped(), Arch::Arm, "it is not an arm64 binary"),
        (shipped_arm(), Arch::Intel, "it is not an x86_64 binary"),
    ] {
        let (_dir, mut n) = with(&data);
        n.arch = arch;
        for part in [Part::Wineloader, Part::Library, Part::CpuFeatures] {
            assert_eq!(reason(state(&n, part)), why);
        }
    }
}

#[test]
fn a_load_of_the_library_cuvee_never_writes_makes_the_file_unknown() {
    let original = shipped();
    let full = expected(&original, false, true);
    let end = commands_end(&original);
    // A strong load where Cuvee writes a weak one.
    let mut strong = full.clone();
    strong[end..end + 4].copy_from_slice(&LC_LOAD_DYLIB.to_le_bytes());
    // Cuvee's load, with another command after it.
    let not_last = with_room(&full, 0);
    // Cuvee's load with other versions asked of the library.
    let mut versioned = full.clone();
    versioned[end + 16] = 1;
    for data in [strong, not_last, versioned] {
        let (_dir, n) = with(&data);
        for part in [Part::Wineloader, Part::CpuFeatures] {
            assert_eq!(
                reason(state(&n, part)),
                "it loads Cuvee's library in a way Cuvee never writes"
            );
        }
        let report = set(&n, Part::Wineloader, true);
        assert!(
            matches!(report.outcome, Outcome::Refused { .. }),
            "{report:?}"
        );
        assert_eq!(fs::read(&n.installed).unwrap(), data);
    }
}

#[test]
fn a_failed_signature_leaves_the_file_as_it_was() {
    let (dir, n) = with(&shipped());
    let signer = FakeSigner {
        fail: true,
        ..FakeSigner::default()
    };
    let report = set_with(&n, Part::CpuFeatures, true, &signer);
    let Outcome::Failed { reason } = report.outcome else {
        panic!("{report:?}")
    };
    assert!(
        reason.starts_with("it could not be signed (signing refused)"),
        "{reason}"
    );
    assert_eq!(fs::read(&n.installed).unwrap(), shipped());
    let left = fs::read_dir(dir.path().join("app")).unwrap().count();
    assert_eq!(left, 1, "no copy is left beside it");
}

#[test]
fn edits_whose_signature_fails_read_as_unsigned_and_are_signed_again() {
    let original = shipped();
    let (_dir, n) = with(&expected(&original, false, true));
    put(&n.keep, &original);
    assert_eq!(state(&n, Part::CpuFeatures), FileState::PatchedUnsigned);
    let report = set(&n, Part::CpuFeatures, true);
    assert_eq!(report.before, FileState::PatchedUnsigned);
    assert_eq!(report.after, FileState::Patched, "{report:?}");
}

#[test]
fn a_missing_file_is_missing_and_left_alone() {
    let dir = tempdir();
    let n = ntdll(&dir);
    assert_eq!(state(&n, Part::CpuFeatures), FileState::Missing);
    assert_eq!(set(&n, Part::CpuFeatures, true).outcome, Outcome::Unchanged);
    assert!(!n.installed.exists());
}

#[test]
fn crossover_26s_copies_must_call_nt_current_teb() {
    let without = ntdll_with(crate::wineloader::NAME, &text(&super::testing::layout_26()));
    for (data, why) in [
        (
            shipped_26_with_teb(copies_26_call() + 16),
            "the debug register copies calls something other than NtCurrentTeb",
        ),
        (
            shipped_26_with_teb(copies_26_call() - 1),
            "the debug register copies calls something other than NtCurrentTeb",
        ),
        (
            without,
            "the file defines no NtCurrentTeb for its calls to reach",
        ),
    ] {
        let (_dir, n) = with(&data);
        let status = n.status(Part::CpuFeatures, &FakeSigner::default());
        assert_eq!(reason(status.after), UNKNOWN_CONTEXT_CODE);
        let note = status.note.unwrap();
        assert!(note.contains(&format!("CrossOver 26: {why}")), "{note}");
        assert!(matches!(
            set(&n, Part::CpuFeatures, true).outcome,
            Outcome::Refused { .. }
        ));
        assert_eq!(fs::read(&n.installed).unwrap(), data);
    }
}

#[test]
fn crossover_26s_patched_call_still_reaches_nt_current_teb() {
    let original = shipped_26();
    let (_dir, n) = with(&original);
    set(&n, Part::CpuFeatures, true);
    // Read again from the patched bytes alone, with no kept original.
    let (_other, m) = with(&fs::read(&n.installed).unwrap());
    SIGNER.with(|s| {
        s.contents
            .lock()
            .unwrap()
            .push(fs::read(&m.installed).unwrap())
    });
    assert_eq!(state(&m, Part::CpuFeatures), FileState::Patched);
}

/// Restore Originals turns each switch off: from every state the two parts
/// can be in, the shipped file comes back byte for byte.
#[test]
fn turning_both_off_from_every_state_puts_the_shipped_file_back() {
    let original = shipped();
    let partly = {
        let mut out = expected(&original, false, true);
        let end = commands_end(&original);
        out[..HEADER_LEN].copy_from_slice(&original[..HEADER_LEN]);
        out[end..end + 56].fill(0);
        out
    };
    let states: [(&str, Vec<u8>); 5] = [
        (
            "WINELOADER hidden",
            signed(&expected(&original, true, false)),
        ),
        ("CPU features on", signed(&expected(&original, false, true))),
        ("both on", signed(&expected(&original, true, true))),
        ("both on, unsigned", expected(&original, true, true)),
        ("CPU features partly on", partly),
    ];
    for (name, data) in states {
        for order in [
            [Part::CpuFeatures, Part::Wineloader],
            [Part::Wineloader, Part::CpuFeatures],
        ] {
            let (_dir, n) = with(&data);
            put(&n.keep, &original);
            for part in order {
                let report = set(&n, part, false);
                assert!(
                    !matches!(
                        report.outcome,
                        Outcome::Refused { .. } | Outcome::Failed { .. }
                    ),
                    "{name}, {order:?}: {report:?}"
                );
            }
            assert_eq!(
                fs::read(&n.installed).unwrap(),
                original,
                "{name}, {order:?}"
            );
        }
    }
}

#[test]
fn loads_of_other_libraries_are_left_to_the_vendor() {
    // Wine's own loads, as a real ntdll.so has them, the last one weak.
    let original = shipped();
    let mut data = original.clone();
    for (cmd, name) in [
        (LC_LOAD_DYLIB, "/usr/lib/libSystem.B.dylib"),
        (LC_LOAD_WEAK_DYLIB, "@rpath/libother.dylib"),
    ] {
        let command = dylib_command(cmd, name);
        let (count, size) = counts(&data);
        let end = HEADER_LEN + size as usize;
        data[end..end + command.len()].copy_from_slice(&command);
        set_counts(&mut data, count + 1, size + command.len() as u32);
    }
    let (_dir, n) = with(&data);
    assert_eq!(state(&n, Part::Wineloader), FileState::Original);
    assert_eq!(state(&n, Part::CpuFeatures), FileState::Original);
    assert_eq!(set(&n, Part::CpuFeatures, true).outcome, Outcome::Patched);
    set(&n, Part::CpuFeatures, false);
    assert_eq!(fs::read(&n.installed).unwrap(), data);
}

#[test]
fn an_edit_whose_signature_was_removed_goes_back_to_the_kept_original() {
    // As `codesign --remove-signature` leaves a file: no signature command.
    let original = shipped();
    let removed = |data: &[u8]| crate::macho::testing::unsigned(data);
    for (name, data, held) in [
        (
            "CPU features on",
            removed(&expected(&original, false, true)),
            [Part::CpuFeatures].as_slice(),
        ),
        (
            "both on",
            removed(&expected(&original, true, true)),
            [Part::Wineloader, Part::CpuFeatures].as_slice(),
        ),
    ] {
        let (_dir, n) = with(&data);
        put(&n.keep, &original);
        for part in [Part::Wineloader, Part::CpuFeatures] {
            let want = if held.contains(&part) {
                FileState::PatchedUnsigned
            } else {
                FileState::Original
            };
            assert_eq!(state(&n, part), want, "{name}, {part:?}");
        }
        let report = set(&n, Part::CpuFeatures, true);
        assert_eq!(report.after, FileState::Patched, "{name}: {report:?}");
        for part in [Part::CpuFeatures, Part::Wineloader] {
            let report = set(&n, part, false);
            assert_eq!(
                report.after,
                FileState::Original,
                "{name}, {part:?}: {report:?}"
            );
        }
        assert_eq!(fs::read(&n.installed).unwrap(), original, "{name}");
    }
}

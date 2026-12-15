//! Fixing black in-game videos, on made-up winegstreamer.dll builds in
//! temporary folders.

use std::fs;
use std::path::Path;

use super::sites::{Block, Build, I386_26, I386_27, SECTION, X86_64_26, X86_64_27};
use super::testing::{code, i386, signed, unknown, x86_64, x86_64_changed_in_place};
use super::*;
use crate::authenticode;
use crate::patch::testing::FakeSigner;
use crate::patch::{Files as Binary, Inspection, Site};
use crate::pe::testing::{AMD64, ARM64, I386, dll};
use crate::report::Summary;
use crate::testing::tempdir;

/// Every build the engine knows, with its processor and its layouts.
fn builds() -> [(&'static str, Build, u16, Vec<Vec<Site>>); 4] {
    [
        ("27 x86_64", X86_64_27, AMD64, sites::x86_64()),
        ("26.3 x86_64", X86_64_26, AMD64, sites::x86_64()),
        ("27 i386", I386_27, I386, sites::i386()),
        ("26.3 i386", I386_26, I386, sites::i386()),
    ]
}

fn target(dir: &Path, name: &str, layouts: Vec<Vec<Site>>) -> Target {
    let binary = dir.join("app").join(name).join(DLL);
    Target {
        label: format!("{DLL} ({name})"),
        installed: Binary {
            binary: binary.clone(),
            companions: vec![],
        },
        sign_path: binary,
        layouts,
        keep: Binary {
            binary: dir.join("keep").join(name).join(DLL),
            companions: vec![],
        },
        legacy: vec![],
    }
}

fn put(path: &Path, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

/// CrossOver 27's three builds under `dir`, the given bytes in each.
fn files(dir: &Path, x86_64: &[u8], i386: &[u8], arm64: &[u8]) -> Files {
    let files = Files {
        x86_64: target(dir, "x86_64", sites::x86_64()),
        others: vec![
            target(dir, "i386", sites::i386()),
            target(dir, "arm64", vec![]),
        ],
    };
    for (target, data) in files.targets().zip([x86_64, i386, arm64]) {
        put(&target.installed.binary, data);
    }
    files
}

fn shipped(dir: &Path) -> Files {
    files(dir, &x86_64(), &i386(), &unknown(ARM64))
}

fn installed(files: &Files) -> Vec<Vec<u8>> {
    files
        .targets()
        .map(|t| fs::read(&t.installed.binary).unwrap())
        .collect()
}

fn outcomes(report: &Report) -> Vec<Outcome> {
    report.files.iter().map(|f| f.outcome.clone()).collect()
}

fn refused(outcome: &Outcome) -> &str {
    match outcome {
        Outcome::Refused { reason } => reason,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn unrecognised(state: &FileState) -> &str {
    match state {
        FileState::Unrecognised { reason } => reason,
        other => panic!("expected an unknown build, got {other:?}"),
    }
}

/// The code of one block.
fn block(block: &Block) -> Vec<u8> {
    block
        .code
        .iter()
        .map(|&b| u8::try_from(b).unwrap_or(0x5a))
        .collect()
}

/// The state of a DLL for `machine` holding `code`.
fn state(machine: u16, code: &[u8], layouts: &[Vec<Site>]) -> FileState {
    Inspection::of_layouts(dll(machine, &[(SECTION, code)]), layouts).state
}

#[test]
fn every_build_is_known_by_its_code_whatever_its_displacements_hold() {
    for (name, build, machine, layouts) in builds() {
        for free in [0x00, 0x01, 0x75, 0xff] {
            assert_eq!(
                state(machine, &code(&build, free), &layouts),
                FileState::Original,
                "{name}, {free:#x}"
            );
        }
    }
}

/// Checks that every mix of changed and shipped sites of the DLL for
/// `machine` holding `code` is read as that mix, its sites where they were.
fn every_mix_is_found(name: &str, machine: u16, code: &[u8], layouts: &[Vec<Site>]) {
    let shipped = dll(machine, &[(SECTION, code)]);
    let found = Inspection::of_layouts(shipped.clone(), layouts);
    let sites = &layouts[found.layout];
    let ranges = found.site_ranges();
    assert_eq!(ranges.len(), 4, "{name}");
    for mix in 0u8..1 << ranges.len() {
        let mut data = shipped.clone();
        for (i, (range, site)) in ranges.iter().zip(sites).enumerate() {
            if mix & (1 << i) != 0 {
                data[range.clone()].copy_from_slice(&site.current);
            }
        }
        let expected = match mix {
            0 => FileState::Original,
            0b1111 => FileState::Patched,
            _ => FileState::PartlyPatched,
        };
        let now = Inspection::of_layouts(data, layouts);
        assert_eq!(now.state, expected, "{name}, mix {mix:04b}");
        assert_eq!(now.site_ranges(), ranges, "{name}, mix {mix:04b}");
    }
}

#[test]
fn every_mix_of_changed_and_shipped_sites_is_still_found_once() {
    for (name, build, machine, layouts) in builds() {
        every_mix_is_found(name, machine, &code(&build, 0x5a), &layouts);
    }
}

/// The i386 builds set four attributes with the same code, the first and
/// the last to 0. The code is written out here, not taken from the block,
/// so a block too short to tell the four apart fails.
#[test]
fn an_attribute_the_vendor_sets_to_0_is_not_taken_for_a_changed_one() {
    let js = [0x0f, 0x88, 9, 9, 9, 9];
    let setters = |make: Vec<u8>, setter: &dyn Fn(u8) -> Vec<u8>| {
        [make, [0, 1, 1, 0].into_iter().flat_map(setter).collect()].concat()
    };
    let of_27 = setters(
        [&[0x6a, 0x10, 0x53, 0xe8, 9, 9, 9, 9, 0x85, 0xc0], &js[..]].concat(),
        &|value| {
            [
                &[0x8b, 0x03, 0x8b, 0x08, 0x6a, value, 0x68, 9, 9, 9, 9],
                &[0x50, 0xff, 0x51, 0x54, 0x85, 0xc0][..],
                &js,
            ]
            .concat()
        },
    );
    let check = [0x85, 0xc0, 0x89, 0xc6];
    let of_26 = setters(
        [&[0xe8, 9, 9, 9, 9, 0x83, 0xec, 0x08], &check[..], &js].concat(),
        &|value| {
            [
                &[0x8b, 0x43, 0x1c, 0x8b, 0x08][..],
                &[0xc7, 0x44, 0x24, 0x08, value, 0, 0, 0],
                &[0xc7, 0x44, 0x24, 0x04, 9, 9, 9, 9],
                &[0x89, 0x04, 0x24, 0xff, 0x51, 0x54, 0x83, 0xec, 0x0c],
                &check,
                &js,
            ]
            .concat()
        },
    );
    for (name, build, attributes) in [("27", I386_27, of_27), ("26.3", I386_26, of_26)] {
        let [nv12, manager, _] = build;
        let mut code: Vec<u8> = [nv12, manager].iter().flat_map(block).collect();
        code.extend(attributes);
        every_mix_is_found(name, I386, &code, &sites::i386());
    }
}

/// `jmp`, `mov eax, E_NOTIMPL` and `nop`s, and two zeros, in order.
#[test]
fn each_site_takes_the_same_length_of_the_code_meant_for_it() {
    for (name, _, _, layouts) in builds() {
        for sites in layouts {
            let [nv12, manager, d3d9, d3d11] = sites.as_slice() else {
                panic!("{name}: {} sites", sites.len());
            };
            assert_eq!(nv12.current, [0xeb], "{name}");
            assert_eq!(nv12.original, crate::pattern::Pattern::exact(&[0x75]));
            let (answer, rest) = manager.current.split_at(5);
            assert_eq!(answer, [0xb8, 0x01, 0x40, 0x00, 0x80], "{name}");
            assert!(!rest.is_empty() && rest.iter().all(|&b| b == 0x90));
            for attribute in [d3d9, d3d11] {
                assert_eq!(attribute.current, [0], "{name}");
                assert_eq!(attribute.original, crate::pattern::Pattern::exact(&[1]));
            }
        }
    }
}

#[test]
fn a_dll_without_one_of_the_blocks_or_with_it_twice_is_not_supported() {
    for (name, build, machine, layouts) in builds() {
        for left_out in 0..build.len() {
            let without: Vec<u8> = build
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != left_out)
                .flat_map(|(_, b)| block(b))
                .collect();
            let reason = state(machine, &without, &layouts);
            assert!(
                unrecognised(&reason).contains("the code around it was not found"),
                "{name}, block {left_out}: {reason:?}"
            );
            let twice = [code(&build, 0x5a), block(&build[left_out])].concat();
            let reason = state(machine, &twice, &layouts);
            assert!(
                unrecognised(&reason).contains("found 2 times"),
                "{name}, block {left_out}: {reason:?}"
            );
        }
    }
}

#[test]
fn a_site_holding_bytes_the_engine_does_not_know_is_not_supported() {
    for (name, build, machine, layouts) in builds() {
        let shipped = dll(machine, &[(SECTION, &code(&build, 0x5a))]);
        for range in Inspection::of_layouts(shipped.clone(), &layouts).site_ranges() {
            let mut data = shipped.clone();
            data[range.start] = 0x7f;
            let state = Inspection::of_layouts(data, &layouts).state;
            assert!(
                unrecognised(&state).contains("neither the original nor a known patch"),
                "{name}, {range:?}: {state:?}"
            );
        }
    }
}

#[test]
fn turning_it_on_changes_each_known_build_and_off_gives_the_shipped_files_back() {
    let dir = tempdir();
    let files = shipped(dir.path());
    let before = installed(&files);
    let signer = FakeSigner::default();
    assert_eq!(status(&files, &signer).summary, Summary::Original);

    let on = set(&files, true, &signer);
    assert_eq!(
        outcomes(&on),
        [Outcome::Patched, Outcome::Patched, Outcome::Unchanged],
        "{on:#?}"
    );
    assert_eq!(on.summary, Summary::Patched);
    assert_eq!(status(&files, &signer).summary, Summary::Patched);
    let now = installed(&files);
    for i in 0..2 {
        assert_ne!(now[i], before[i]);
        assert!(authenticode::is_signed(&before[i]));
        assert!(!authenticode::is_signed(&now[i]));
    }
    assert_eq!(now[2], before[2]);
    let kept: Vec<_> = files.targets().map(|t| &t.keep.binary).collect();
    assert_eq!(fs::read(kept[0]).unwrap(), before[0]);
    assert_eq!(fs::read(kept[1]).unwrap(), before[1]);
    assert!(!kept[2].exists());

    let off = set(&files, false, &signer);
    let restored = Outcome::Restored {
        signature_verified: true,
    };
    assert_eq!(
        outcomes(&off),
        [restored.clone(), restored, Outcome::Unchanged],
        "{off:#?}"
    );
    assert_eq!(off.summary, Summary::Original);
    assert_eq!(installed(&files), before);
}

#[test]
fn a_build_not_known_beside_the_x86_64_one_is_left_alone_and_says_so() {
    let dir = tempdir();
    let files = files(dir.path(), &x86_64(), &unknown(I386), &unknown(ARM64));
    let before = installed(&files);
    let signer = FakeSigner::default();
    let on = set(&files, true, &signer);
    for report in [&on, &status(&files, &signer)] {
        assert_eq!(report.summary, Summary::Patched);
        let notes: Vec<_> = report.files.iter().map(|f| f.note.as_deref()).collect();
        let left = Some("Not supported yet, left as shipped.");
        assert_eq!(notes, [None, left, left]);
        let reason = unrecognised(&report.files[1].after);
        assert!(
            reason.contains("the code around it was not found"),
            "{reason}"
        );
        assert_eq!(
            unrecognised(&report.files[2].after),
            "the engine knows no build of this file"
        );
    }
    assert_eq!(
        outcomes(&on),
        [Outcome::Patched, Outcome::Unchanged, Outcome::Unchanged]
    );
    assert_eq!(installed(&files)[1..], before[1..]);
    let off = set(&files, false, &signer);
    assert_eq!(off.summary, Summary::Original);
    assert_eq!(installed(&files), before);
}

#[test]
fn an_x86_64_dll_not_known_stops_the_switch_and_nothing_is_changed() {
    let dir = tempdir();
    let files = files(dir.path(), &unknown(AMD64), &i386(), &unknown(ARM64));
    let before = installed(&files);
    let signer = FakeSigner::default();
    let Summary::Unsupported { reason } = status(&files, &signer).summary else {
        panic!("an unknown build reads as supported");
    };
    assert!(
        reason.starts_with("winegstreamer.dll (x86_64): "),
        "{reason}"
    );
    for on in [true, false] {
        let report = set(&files, on, &signer);
        let outcomes = outcomes(&report);
        let reason = refused(&outcomes[0]);
        assert!(
            reason.ends_with("This build is not supported, so nothing was changed."),
            "{reason}"
        );
        assert_eq!(outcomes[1..], [Outcome::Unchanged, Outcome::Unchanged]);
        assert_eq!(installed(&files), before);
    }
}

#[test]
fn without_the_x86_64_dll_nothing_is_changed() {
    let dir = tempdir();
    let files = shipped(dir.path());
    fs::remove_file(&files.x86_64.installed.binary).unwrap();
    let report = set(&files, true, &FakeSigner::default());
    let outcomes = outcomes(&report);
    assert_eq!(
        refused(&outcomes[0]),
        format!(
            "it was not found at {}, so nothing was changed.",
            files.x86_64.installed.binary.display()
        )
    );
    assert_eq!(outcomes[1], Outcome::Unchanged);
    assert_eq!(fs::read(&files.others[0].installed.binary).unwrap(), i386());
}

#[test]
fn nothing_is_changed_when_one_original_cannot_be_kept() {
    let dir = tempdir();
    let files = shipped(dir.path());
    let before = installed(&files);
    // Another build's original, which must not be lost, is in the way.
    let other = signed(I386, &code(&I386_26, 0x5a));
    put(&files.others[0].keep.binary, &other);
    let report = set(&files, true, &FakeSigner::default());
    let outcomes = outcomes(&report);
    assert_eq!(outcomes[0], Outcome::Unchanged);
    let reason = refused(&outcomes[1]);
    assert!(
        reason.contains("holds the original of another build"),
        "{reason}"
    );
    assert!(reason.ends_with("Nothing was changed."), "{reason}");
    assert_eq!(report.summary, Summary::Original);
    assert_eq!(installed(&files), before);
    assert_eq!(fs::read(&files.others[0].keep.binary).unwrap(), other);
    assert!(!files.x86_64.keep.binary.exists());
}

#[test]
fn nothing_is_put_back_when_one_original_is_gone() {
    let dir = tempdir();
    let files = shipped(dir.path());
    let signer = FakeSigner::default();
    set(&files, true, &signer);
    let changed = installed(&files);
    fs::remove_file(&files.others[0].keep.binary).unwrap();
    let report = set(&files, false, &signer);
    let outcomes = outcomes(&report);
    assert_eq!(outcomes[0], Outcome::Unchanged);
    let reason = refused(&outcomes[1]);
    assert!(reason.starts_with("no original of this file was kept"));
    assert!(reason.ends_with("Nothing was changed."), "{reason}");
    assert_eq!(report.summary, Summary::Patched);
    assert_eq!(installed(&files), changed);
}

/// As a DLL changed by hand is: the changes, under the vendor's signature,
/// and no original kept.
#[test]
fn a_dll_changed_by_other_hands_is_never_kept_as_the_original() {
    let dir = tempdir();
    let files = shipped(dir.path());
    let signer = FakeSigner::default();
    let target = &files.x86_64;
    let data = x86_64_changed_in_place();
    put(&target.installed.binary, &data);
    assert_eq!(status(&files, &signer).summary, Summary::PatchedUnsigned);
    let off = set(&files, false, &signer);
    assert!(refused(&off.files[0].outcome).starts_with("no original of this file was kept"));
    assert_eq!(fs::read(&target.installed.binary).unwrap(), data);

    let on = set(&files, true, &signer);
    assert_eq!(on.files[0].outcome, Outcome::Resigned);
    assert_eq!(on.summary, Summary::Patched);
    assert!(!authenticode::is_signed(
        &fs::read(&target.installed.binary).unwrap()
    ));
    assert!(!target.keep.binary.exists());
}

#[test]
fn a_build_that_turns_unknown_once_changed_is_not_summed_up_as_left_alone() {
    let file = |before: FileState, after: FileState| FileReport {
        label: DLL.into(),
        path: DLL.into(),
        before,
        after,
        outcome: Outcome::Patched,
        note: None,
    };
    let odd = FileState::Unrecognised {
        reason: "odd".into(),
    };
    let x86_64 = file(FileState::Original, FileState::Patched);
    assert_eq!(
        report(vec![x86_64.clone(), file(FileState::Original, odd.clone())]).summary,
        Summary::Unsupported {
            reason: format!("{DLL}: odd")
        }
    );
    assert_eq!(
        report(vec![x86_64, file(odd.clone(), odd)]).summary,
        Summary::Patched
    );
}

#[test]
fn only_builds_with_a_layout_are_checked_for_being_writable() {
    let dir = tempdir();
    let files = shipped(dir.path());
    let (existing, created) = files.paths();
    let known = [&files.x86_64, &files.others[0]];
    assert_eq!(existing, known.map(|t| t.installed.binary.clone()));
    assert_eq!(created, known.map(|t| t.keep.binary.clone()));
}

/// The folder earlier tools kept originals in names no processor, so one
/// file there could be taken for any build's.
#[test]
fn an_install_gives_the_x86_64_dll_first_then_those_present_and_no_earlier_originals() {
    let dir = tempdir();
    let app = crate::testing::crossover_bundle(dir.path(), "CrossOver", "27.0.0.41428");
    let paths = crate::Paths::under_home(&dir.path().join("home"));
    assert!(!paths.legacy_keep_roots.is_empty());
    let install = crate::crossover::inspect(&app).unwrap();
    let labels =
        |files: &Files| -> Vec<String> { files.targets().map(|t| t.label.clone()).collect() };
    assert_eq!(
        labels(&install.video_decoder_files(&paths)),
        ["winegstreamer.dll (x86_64)"]
    );
    super::testing::put_in(&app, true);
    let files = install.video_decoder_files(&paths);
    assert_eq!(
        labels(&files),
        [
            "winegstreamer.dll (x86_64)",
            "winegstreamer.dll (i386)",
            "winegstreamer.dll (arm64)"
        ]
    );
    assert!(files.targets().all(|t| t.legacy.is_empty()));
    let kept: std::collections::BTreeSet<_> = files.targets().map(|t| &t.keep.binary).collect();
    assert_eq!(kept.len(), 3);
}

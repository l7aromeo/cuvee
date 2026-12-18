//! Fixing in-game videos, on made-up winegstreamer.dll builds in
//! temporary folders.

use std::fs;
use std::path::Path;

use super::sites::{ARM64_27, Arm64Build, Build, I386_26, I386_27, X86_64_26, X86_64_27};
use super::testing::{
    arm64, arm64_block, code, i386, image, signed, unknown, x86_64, x86_64_changed_in_place,
};
use super::*;
use crate::authenticode;
use crate::gst_plugin::testing::launcher;
use crate::patch::testing::FakeSigner;
use crate::patch::{Files as Binary, Inspection, Site};
use crate::pattern::Pattern;
use crate::pe::testing::{AMD64, ARM64, I386};
use crate::report::Summary;
use crate::script::{self, Checker, EDITS, GST_PLUGIN_EDIT_INDEX, PerlCheck};
use crate::testing::tempdir;

/// Whether another CrossOver holds the plugin's line: none does.
fn none_hold() -> Result<bool, String> {
    Ok(false)
}

/// Turns the switch on or off as the engine does, no other runner using
/// the plugin.
fn switch(files: &Files, on: bool, signer: &FakeSigner) -> Report {
    set(files, on, signer, &PerlCheck, &none_hold)
}

/// The blocks of a made-up build, each byte or bit a build may change
/// holding the given value.
type Blocks = fn(u8) -> Vec<Vec<u8>>;

/// Every build the engine knows, with its processor, its layouts and its
/// blocks.
fn builds() -> [(&'static str, u16, Vec<Vec<Site>>, Blocks); 5] {
    [
        ("27 x86_64", AMD64, sites::x86_64(), |f| x86(&X86_64_27, f)),
        ("26.3 x86_64", AMD64, sites::x86_64(), |f| {
            x86(&X86_64_26, f)
        }),
        ("27 i386", I386, sites::i386(), |f| x86(&I386_27, f)),
        ("26.3 i386", I386, sites::i386(), |f| x86(&I386_26, f)),
        ("27 arm64", ARM64, sites::arm64(), |f| arm(&ARM64_27, f)),
    ]
}

/// The blocks of an x86 build, each free byte `free`.
fn x86(build: &Build, free: u8) -> Vec<Vec<u8>> {
    let byte = |&b: &u16| u8::try_from(b).unwrap_or(free);
    build
        .iter()
        .map(|b| b.code.iter().map(byte).collect())
        .collect()
}

/// The blocks of an arm64 build, each free bit of `free`.
fn arm(build: &Arm64Build, free: u8) -> Vec<Vec<u8>> {
    build.iter().map(|b| arm64_block(b, free)).collect()
}

/// `blocks` one after another, with filler between them as compilers
/// leave.
fn joined(blocks: &[Vec<u8>]) -> Vec<u8> {
    blocks
        .iter()
        .flat_map(|b| [&b[..], &[0xcc; 16]].concat())
        .collect()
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

/// CrossOver 27's three builds under `dir`, the given bytes in each, its
/// launcher, and the plugin with the app's copy of it.
fn files(dir: &Path, x86_64: &[u8], i386: &[u8], arm64: &[u8]) -> Files {
    let wine = dir.join("app/bin/wine");
    put(&wine, launcher().as_bytes());
    let bundled = dir.join("Cuvee.app").join(crate::gst_plugin::FILE);
    put(&bundled, &crate::gst_plugin::testing::current());
    let files = Files {
        x86_64: target(dir, "x86_64", sites::x86_64()),
        others: vec![
            OtherDll {
                kind: Arch::Intel,
                target: target(dir, "i386", sites::i386()),
            },
            OtherDll {
                kind: Arch::Arm,
                target: target(dir, "arm64", sites::arm64()),
            },
        ],
        script: Script {
            installed: wine,
            keep: dir.join("keep/bin/wine"),
        },
        plugin: Plugin::under(&dir.join("home"), Some(bundled)),
        wines: vec![Arch::Intel, Arch::Arm],
    };
    for (target, data) in files.targets().zip([x86_64, i386, arm64]) {
        put(&target.installed.binary, data);
    }
    files
}

fn shipped(dir: &Path) -> Files {
    files(dir, &x86_64(), &i386(), &arm64())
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

/// The state of a DLL for `machine` holding `code`.
fn state(machine: u16, code: &[u8], layouts: &[Vec<Site>]) -> FileState {
    Inspection::of_layouts(image(machine, code), layouts).state
}

#[test]
fn every_build_is_known_by_its_code_whatever_its_displacements_hold() {
    for (name, machine, layouts, blocks) in builds() {
        for free in [0x00, 0x01, 0x75, 0xff] {
            assert_eq!(
                state(machine, &joined(&blocks(free)), &layouts),
                FileState::Original,
                "{name}, {free:#x}"
            );
        }
    }
}

/// Checks that every mix of changed and shipped sites of the DLL for
/// `machine` holding `code` is read as that mix, its sites where they were.
fn every_mix_is_found(name: &str, machine: u16, code: &[u8], layouts: &[Vec<Site>]) {
    let shipped = image(machine, code);
    let found = Inspection::of_layouts(shipped.clone(), layouts);
    let sites = &layouts[found.layout];
    let ranges = found.site_ranges();
    // Four in each copy of the code: two in the arm64 build.
    let copies = if machine == ARM64 { 2 } else { 1 };
    assert_eq!(ranges.len(), 4 * copies, "{name}");
    let all = (1u16 << ranges.len()) - 1;
    for mix in 0..=all {
        let mut data = shipped.clone();
        for (i, (range, site)) in ranges.iter().zip(sites).enumerate() {
            if mix & (1 << i) != 0 {
                data[range.clone()].copy_from_slice(&site.current);
            }
        }
        let expected = match mix {
            0 => FileState::Original,
            _ if mix == all => FileState::Patched,
            _ => FileState::PartlyPatched,
        };
        let now = Inspection::of_layouts(data, layouts);
        assert_eq!(now.state, expected, "{name}, mix {mix:b}");
        assert_eq!(now.site_ranges(), ranges, "{name}, mix {mix:b}");
    }
}

#[test]
fn every_mix_of_changed_and_shipped_sites_is_still_found_once() {
    for (name, machine, layouts, blocks) in builds() {
        every_mix_is_found(name, machine, &joined(&blocks(0x5a)), &layouts);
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
        let [nv12, manager, _] = x86(&build, 0x5a).try_into().unwrap();
        let code = [nv12, manager, attributes].concat();
        every_mix_is_found(name, I386, &code, &sites::i386());
    }
}

/// `jmp`, `mov eax, E_NOTIMPL` and `nop`s, and two zeros, in order.
#[test]
fn each_site_takes_the_same_length_of_the_code_meant_for_it() {
    for (name, layouts) in [("x86_64", sites::x86_64()), ("i386", sites::i386())] {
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

/// Each arm64 word keeps every bit but those a build chooses: the page an
/// `adrp` names, an offset into such a page, and a branch's offset. Each
/// word's kind is read from its own bits here, not from the table.
#[test]
fn each_arm64_word_keeps_the_bits_its_kind_fixes() {
    const ADRP: u32 = 0x9f00_001f;
    const OFFSET_IN_PAGE: u32 = 0xffc0_03ff;
    const BRANCH: u32 = 0xfc00_0000;
    const CONDITIONAL: u32 = 0xff00_001f;
    const BIT_TEST: u32 = 0xfff8_001f;
    let fixed = |word: u32| -> &'static [u32] {
        match word {
            _ if word & 0x9f00_0000 == 0x9000_0000 => &[ADRP],
            // b, bl
            _ if word & 0x7c00_0000 == 0x1400_0000 => &[BRANCH],
            // b.cond, then cbz and cbnz
            _ if word & 0xff00_0010 == 0x5400_0000 => &[CONDITIONAL],
            _ if word & 0x7e00_0000 == 0x3400_0000 => &[CONDITIONAL],
            // tbz, tbnz
            _ if word & 0x7e00_0000 == 0x3600_0000 => &[BIT_TEST],
            // add and ldr with an offset, into a page or not
            _ if word & 0xff80_0000 == 0x9100_0000 => &[u32::MAX, OFFSET_IN_PAGE],
            _ if word & 0xffc0_0000 == 0xf940_0000 => &[u32::MAX, OFFSET_IN_PAGE],
            _ => &[u32::MAX],
        }
    };
    let mut kinds = std::collections::BTreeSet::new();
    for (b, block) in ARM64_27.iter().enumerate() {
        for (i, &(word, keep)) in block.code.iter().enumerate() {
            assert!(
                fixed(word).contains(&keep),
                "block {b}, word {i}: {word:#010x} keeps {keep:#010x}"
            );
            kinds.insert(keep);
        }
    }
    // Every kind is in the table, so each is checked.
    assert_eq!(kinds.len(), 6);
}

/// In each copy of the arm64 code: `mov w0, #1` for the call that compares
/// with "Darwin", `E_NOTIMPL` in w0 for the two words that call the
/// manager, and `mov w2, wzr` for each attribute, in order.
#[test]
fn each_arm64_site_takes_the_words_meant_for_it() {
    let bytes = |words: &[u32]| -> Vec<u8> { words.iter().flat_map(|w| w.to_le_bytes()).collect() };
    let exact =
        |words: &[u32]| Pattern::arm64(&words.iter().map(|&w| (w, u32::MAX)).collect::<Vec<_>>());
    let blr_x8 = 0xd63f_0100;
    // `ldr x8, [x8, #0x18]`, then the call; the ARM64EC code checks the
    // call first and passes the manager in x1 just before it.
    let manager_calls = [[0xf940_0d08, blr_x8], [0xaa14_03e1, 0xd63f_0160]];
    let [layout] = sites::arm64().try_into().unwrap();
    for (copy, (sites, manager_call)) in layout.chunks(4).zip(manager_calls).enumerate() {
        let [nv12, manager, d3d9, d3d11] = sites else {
            panic!("copy {copy}: {} sites", sites.len());
        };
        assert_eq!(nv12.current, bytes(&[0x5280_0020]), "copy {copy}");
        assert_eq!(nv12.original, exact(&[blr_x8]), "copy {copy}");
        assert_eq!(
            manager.current,
            bytes(&[0x5288_0020, 0x72b0_0000]),
            "copy {copy}"
        );
        assert_eq!(manager.original, exact(&manager_call), "copy {copy}");
        for attribute in [d3d9, d3d11] {
            assert_eq!(attribute.current, bytes(&[0x2a1f_03e2]), "copy {copy}");
            assert_eq!(attribute.original, exact(&[0x5280_0022]), "copy {copy}");
        }
    }
}

#[test]
fn a_dll_without_one_of_the_blocks_or_with_it_twice_is_not_supported() {
    for (name, machine, layouts, blocks) in builds() {
        let blocks = blocks(0x5a);
        for left_out in 0..blocks.len() {
            let mut without = blocks.clone();
            without.remove(left_out);
            let reason = state(machine, &joined(&without), &layouts);
            assert!(
                unrecognised(&reason).contains("the code around it was not found"),
                "{name}, block {left_out}: {reason:?}"
            );
            let mut twice = blocks.clone();
            twice.push(blocks[left_out].clone());
            let reason = state(machine, &joined(&twice), &layouts);
            assert!(
                unrecognised(&reason).contains("found 2 times"),
                "{name}, block {left_out}: {reason:?}"
            );
        }
    }
}

#[test]
fn a_site_holding_bytes_the_engine_does_not_know_is_not_supported() {
    for (name, machine, layouts, blocks) in builds() {
        let shipped = image(machine, &joined(&blocks(0x5a)));
        let ranges = Inspection::of_layouts(shipped.clone(), &layouts).site_ranges();
        assert!(!ranges.is_empty(), "{name}");
        for range in ranges {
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

/// An arm64 DLL holding one copy of the code and not the other is left as
/// shipped as a whole, never half changed.
#[test]
fn an_arm64_dll_with_one_copy_of_the_code_is_left_as_shipped() {
    let blocks = arm(&ARM64_27, 0x5a);
    for (copy, held) in [("arm64", &blocks[..3]), ("ARM64EC", &blocks[3..])] {
        let dir = tempdir();
        let arm64 = signed(ARM64, &joined(held));
        let files = files(dir.path(), &x86_64(), &i386(), &arm64);
        let on = switch(&files, true, &FakeSigner::default());
        assert_eq!(on.summary, Summary::Patched, "{copy}");
        assert_eq!(on.files[2].outcome, Outcome::Unchanged, "{copy}");
        let reason = unrecognised(&on.files[2].after);
        assert!(
            reason.contains("the code around it was not found"),
            "{copy}: {reason}"
        );
        assert_eq!(installed(&files)[2], arm64, "{copy}");
    }
}

#[test]
fn turning_it_on_changes_each_known_build_and_off_gives_the_shipped_files_back() {
    let dir = tempdir();
    let files = shipped(dir.path());
    let before = installed(&files);
    assert!(crate::pe::Image::parse(&before[2]).unwrap().is_arm64x());
    let signer = FakeSigner::default();
    assert_eq!(status(&files, &signer).summary, Summary::Original);

    let on = switch(&files, true, &signer);
    assert_eq!(outcomes(&on), vec![Outcome::Patched; 5], "{on:#?}");
    assert_eq!(
        fs::read(&files.plugin.installed).unwrap(),
        crate::gst_plugin::testing::current()
    );
    assert!(crate::gst_plugin::holds_line(&files.script).unwrap());
    assert_eq!(on.summary, Summary::Patched);
    assert_eq!(status(&files, &signer).summary, Summary::Patched);
    let now = installed(&files);
    for (i, target) in files.targets().enumerate() {
        assert_ne!(now[i], before[i], "{}", target.label);
        assert!(authenticode::is_signed(&before[i]));
        assert!(!authenticode::is_signed(&now[i]));
        assert_eq!(fs::read(&target.keep.binary).unwrap(), before[i]);
    }

    let off = switch(&files, false, &signer);
    let restored = Outcome::Restored {
        signature_verified: true,
    };
    assert_eq!(
        outcomes(&off),
        [
            restored.clone(),
            restored.clone(),
            restored,
            Outcome::Removed,
            Outcome::Removed
        ],
        "{off:#?}"
    );
    assert_eq!(off.summary, Summary::Original);
    assert_eq!(installed(&files), before);
    assert!(!files.plugin.installed.exists());
    assert_eq!(
        fs::read_to_string(&files.script.installed).unwrap(),
        launcher()
    );
}

#[test]
fn a_build_not_known_beside_the_x86_64_one_is_left_alone_and_says_so() {
    let dir = tempdir();
    let files = files(dir.path(), &x86_64(), &unknown(I386), &unknown(ARM64));
    let before = installed(&files);
    let signer = FakeSigner::default();
    let on = switch(&files, true, &signer);
    for report in [&on, &status(&files, &signer)] {
        assert_eq!(report.summary, Summary::Patched);
        let notes: Vec<_> = report.files.iter().map(|f| f.note.as_deref()).collect();
        let left = Some("Not supported yet, left as shipped.");
        assert_eq!(notes, [None, left, left, None, None]);
        let reason = unrecognised(&report.files[1].after);
        assert!(
            reason.contains("the code around it was not found"),
            "{reason}"
        );
        let reason = unrecognised(&report.files[2].after);
        assert!(
            reason.contains("the code around it was not found"),
            "{reason}"
        );
    }
    assert_eq!(
        outcomes(&on),
        [
            Outcome::Patched,
            Outcome::Unchanged,
            Outcome::Unchanged,
            Outcome::Patched,
            Outcome::Patched
        ]
    );
    assert_eq!(installed(&files)[1..], before[1..]);
    let off = switch(&files, false, &signer);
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
        let report = switch(&files, on, &signer);
        let outcomes = outcomes(&report);
        let reason = refused(&outcomes[0]);
        assert!(
            reason.ends_with("This build is not supported, so nothing was changed."),
            "{reason}"
        );
        assert_eq!(outcomes[1..], vec![Outcome::Unchanged; 4]);
        assert!(!files.plugin.installed.exists());
        assert_eq!(
            fs::read_to_string(&files.script.installed).unwrap(),
            launcher()
        );
        assert_eq!(installed(&files), before);
    }
}

#[test]
fn without_the_x86_64_dll_nothing_is_changed() {
    let dir = tempdir();
    let files = shipped(dir.path());
    fs::remove_file(&files.x86_64.installed.binary).unwrap();
    let report = switch(&files, true, &FakeSigner::default());
    let outcomes = outcomes(&report);
    assert_eq!(
        refused(&outcomes[0]),
        format!(
            "it was not found at {}, so nothing was changed.",
            files.x86_64.installed.binary.display()
        )
    );
    assert_eq!(outcomes[1], Outcome::Unchanged);
    assert_eq!(
        fs::read(&files.others[0].target.installed.binary).unwrap(),
        i386()
    );
}

#[test]
fn nothing_is_changed_when_one_original_cannot_be_kept() {
    let dir = tempdir();
    let files = shipped(dir.path());
    let before = installed(&files);
    // Another build's original, which must not be lost, is in the way.
    let other = signed(I386, &code(&I386_26, 0x5a));
    put(&files.others[0].target.keep.binary, &other);
    let report = switch(&files, true, &FakeSigner::default());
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
    assert_eq!(
        fs::read(&files.others[0].target.keep.binary).unwrap(),
        other
    );
    assert!(!files.x86_64.keep.binary.exists());
}

#[test]
fn nothing_is_put_back_when_one_original_is_gone() {
    let dir = tempdir();
    let files = shipped(dir.path());
    let signer = FakeSigner::default();
    switch(&files, true, &signer);
    let changed = installed(&files);
    fs::remove_file(&files.others[0].target.keep.binary).unwrap();
    let report = switch(&files, false, &signer);
    let outcomes = outcomes(&report);
    assert_eq!(outcomes[0], Outcome::Unchanged);
    let reason = refused(&outcomes[1]);
    assert!(reason.starts_with("no original of this file was kept"));
    assert!(reason.ends_with("Nothing was changed."), "{reason}");
    assert_eq!(report.summary, Summary::Patched);
    assert_eq!(installed(&files), changed);
}

#[test]
fn nothing_is_changed_when_the_launchers_kept_file_is_another_builds() {
    let dir = tempdir();
    let files = shipped(dir.path());
    let before = installed(&files);
    let other = b"#!/usr/bin/perl\n# another build's launcher\n";
    put(&files.script.keep, other);
    let report = switch(&files, true, &FakeSigner::default());
    let outcomes = outcomes(&report);
    let reason = refused(&outcomes[4]);
    assert!(reason.ends_with("Nothing was changed."), "{reason}");
    assert!(outcomes[..4].iter().all(|o| *o == Outcome::Unchanged));
    assert_eq!(report.summary, Summary::Original);
    assert_eq!(installed(&files), before);
    assert!(!files.plugin.installed.exists());
    assert_eq!(fs::read(&files.script.keep).unwrap(), other);
}

#[test]
fn nothing_is_put_back_when_the_launchers_original_is_gone() {
    let dir = tempdir();
    let files = shipped(dir.path());
    let signer = FakeSigner::default();
    switch(&files, true, &signer);
    let changed = installed(&files);
    let launcher = fs::read(&files.script.installed).unwrap();
    fs::remove_file(&files.script.keep).unwrap();
    let report = switch(&files, false, &signer);
    let outcomes = outcomes(&report);
    let reason = refused(&outcomes[4]);
    assert!(reason.starts_with("no original of it was kept"), "{reason}");
    assert!(reason.ends_with("Nothing was changed."), "{reason}");
    assert_eq!(report.summary, Summary::Patched);
    assert_eq!(installed(&files), changed);
    assert_eq!(fs::read(&files.script.installed).unwrap(), launcher);
    assert!(files.plugin.installed.exists());
}

/// A CrossOver without its launcher still has its DLLs changed; the
/// plugin, which nothing would load, is not added.
#[test]
fn a_missing_launcher_leaves_the_plugin_part_alone_and_says_where_it_was_looked_for() {
    let dir = tempdir();
    let files = shipped(dir.path());
    fs::remove_file(&files.script.installed).unwrap();
    let signer = FakeSigner::default();
    let before = status(&files, &signer);
    assert_eq!(before.summary, Summary::Original);
    assert_eq!(
        notes(&before)[3..],
        [
            None,
            Some(
                format!(
                    "Left as it is, as it was not found at {}.",
                    files.script.installed.display()
                )
                .as_str()
            )
        ]
    );
    let on = switch(&files, true, &signer);
    assert_eq!(on.summary, Summary::Patched, "{on:#?}");
    let on_outcomes = outcomes(&on);
    let reason = refused(&on_outcomes[4]);
    assert!(reason.ends_with("It was left as it is."), "{reason}");
    assert!(!files.plugin.installed.exists());
    assert!(!files.script.installed.exists());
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
    let off = switch(&files, false, &signer);
    assert!(refused(&off.files[0].outcome).starts_with("no original of this file was kept"));
    assert_eq!(fs::read(&target.installed.binary).unwrap(), data);

    let on = switch(&files, true, &signer);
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
    // The plugin left out, so the DLLs alone decide.
    let part = PluginPart {
        line: FileState::Original,
        file: FileState::Original,
        script_alone: Some("no place for its line".into()),
        file_alone: None,
    };
    let rows = || {
        [
            file(FileState::Original, FileState::Original),
            file(FileState::Original, FileState::Original),
        ]
    };
    assert_eq!(
        report(
            vec![x86_64.clone(), file(FileState::Original, odd.clone())],
            rows(),
            &part
        )
        .summary,
        Summary::Unsupported {
            reason: format!("{DLL}: odd")
        }
    );
    assert_eq!(
        report(vec![x86_64, file(odd.clone(), odd)], rows(), &part).summary,
        Summary::Patched
    );
}

#[test]
fn only_builds_with_a_layout_and_the_plugin_part_are_checked_for_being_writable() {
    let dir = tempdir();
    let mut files = shipped(dir.path());
    files.others[1].target.layouts = Vec::new();
    let (existing, created) = files.paths();
    let known = [&files.x86_64, &files.others[0].target];
    let mut written: Vec<_> = known.iter().map(|t| t.installed.binary.clone()).collect();
    written.push(files.script.installed.clone());
    let mut new: Vec<_> = known.iter().map(|t| t.keep.binary.clone()).collect();
    new.extend([files.script.keep.clone(), files.plugin.installed.clone()]);
    assert_eq!(existing, written);
    assert_eq!(created, new);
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
        labels(&install.video_decoder_files(&paths, None)),
        ["winegstreamer.dll (x86_64)"]
    );
    super::testing::put_in(&app, true);
    let files = install.video_decoder_files(&paths, None);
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

fn notes(report: &Report) -> Vec<Option<&str>> {
    report.files.iter().map(|f| f.note.as_deref()).collect()
}

/// A checker that turns every script down, as `perl -c` does a broken one.
struct RejectScript;

impl Checker for RejectScript {
    fn check(&self, _: &Path) -> Result<(), String> {
        Err("syntax error".into())
    }
}

#[test]
fn changed_dlls_without_the_plugin_part_read_as_an_earlier_version_until_turned_on() {
    let dir = tempdir();
    let files = shipped(dir.path());
    let signer = FakeSigner::default();
    switch(&files, true, &signer);
    // What an earlier Cuvee, which had no plugin, leaves.
    fs::write(&files.script.installed, launcher()).unwrap();
    fs::remove_file(&files.plugin.installed).unwrap();
    assert_eq!(
        status(&files, &signer).summary,
        Summary::PatchedEarlierIdentity
    );

    let on = switch(&files, true, &signer);
    assert_eq!(on.summary, Summary::Patched, "{on:#?}");
    assert_eq!(outcomes(&on)[3..], [Outcome::Patched, Outcome::Patched]);
}

#[test]
fn a_plugin_taken_away_under_its_line_reads_as_an_earlier_version_and_comes_back() {
    let dir = tempdir();
    let files = shipped(dir.path());
    let signer = FakeSigner::default();
    switch(&files, true, &signer);
    fs::remove_file(&files.plugin.installed).unwrap();
    assert_eq!(
        status(&files, &signer).summary,
        Summary::PatchedEarlierIdentity
    );
    let on = switch(&files, true, &signer);
    assert_eq!(on.summary, Summary::Patched, "{on:#?}");
    assert_eq!(outcomes(&on)[3..], [Outcome::Patched, Outcome::Unchanged]);
}

#[test]
fn a_plugin_another_runner_installed_counts_for_nothing_here_without_the_line() {
    let dir = tempdir();
    let files = shipped(dir.path());
    let signer = FakeSigner::default();
    files.plugin.install(&signer);
    let report = status(&files, &signer);
    assert_eq!(report.summary, Summary::Original);
    assert_eq!(report.files[3].after, FileState::Original);
    assert_eq!(notes(&report)[3..], [None, None]);
}

#[test]
fn a_launcher_with_no_place_for_the_line_leaves_the_plugin_part_alone_and_says_so() {
    let dir = tempdir();
    let files = shipped(dir.path());
    let shipped_launcher = crate::launcher_env::testing::LAUNCHER;
    fs::write(&files.script.installed, shipped_launcher).unwrap();
    let signer = FakeSigner::default();
    let before = status(&files, &signer);
    assert_eq!(before.summary, Summary::Original);
    // The launcher is in the way, so its row alone says so.
    assert_eq!(notes(&before)[3], None);
    let note = notes(&before)[4].unwrap();
    assert_eq!(
        note,
        "Left as it is, as the line that sets GStreamer's own plugin folder was not found."
    );

    let on = switch(&files, true, &signer);
    assert_eq!(on.summary, Summary::Patched, "{on:#?}");
    assert_eq!(outcomes(&on)[3], Outcome::Unchanged);
    let on_outcomes = outcomes(&on);
    let reason = refused(&on_outcomes[4]);
    assert!(reason.ends_with("It was left as it is."), "{reason}");
    assert_eq!(notes(&on)[4], None);
    assert!(!files.plugin.installed.exists());
    assert_eq!(
        fs::read_to_string(&files.script.installed).unwrap(),
        shipped_launcher
    );

    let off = switch(&files, false, &signer);
    assert_eq!(off.summary, Summary::Original, "{off:#?}");
    assert_eq!(
        outcomes(&off)[3..],
        [Outcome::Unchanged, Outcome::Unchanged]
    );
    // The status says why under the switch; the run does not say it again.
    assert_eq!(notes(&off)[3..], [None, None]);
}

/// Another version's lines anywhere in the launcher leave the plugin part
/// alone, saying whose they are, and are never written.
#[test]
fn a_launcher_holding_another_versions_edit_leaves_the_plugin_part_alone_and_says_so() {
    let dir = tempdir();
    let files = shipped(dir.path());
    let edit = &crate::launcher_env::LAUNCHER_EDIT;
    let anchor = format!("{}\n", edit.anchor);
    let block = edit.lines[..edit.lines.len() - 1].join("\n");
    let other = launcher().replace(&anchor, &format!("{anchor}{block}\n"));
    assert_ne!(other, launcher());
    fs::write(&files.script.installed, &other).unwrap();
    let signer = FakeSigner::default();
    let before = status(&files, &signer);
    assert!(
        matches!(before.files[4].after, FileState::AnotherVersion { .. }),
        "{before:#?}"
    );
    let note = notes(&before)[4].unwrap();
    assert!(
        note.starts_with(
            "Left as it is, as it holds lines another version of Cuvee wrote for the launcher variables"
        ),
        "{note}"
    );

    let on = switch(&files, true, &signer);
    assert!(!files.plugin.installed.exists());
    assert_eq!(fs::read_to_string(&files.script.installed).unwrap(), other);
    assert_eq!(outcomes(&on)[3], Outcome::Unchanged);
}

#[test]
fn a_plugin_cuvee_did_not_write_is_never_replaced_or_removed() {
    let dir = tempdir();
    let files = shipped(dir.path());
    let signer = FakeSigner::default();
    fs::create_dir_all(files.plugin.folder()).unwrap();
    fs::write(
        &files.plugin.installed,
        crate::gst_plugin::testing::foreign(),
    )
    .unwrap();
    let read = status(&files, &signer);
    let note = format!("Left as it is, as {}.", crate::gst_plugin::NOT_OURS);
    assert_eq!(notes(&read)[3..], [Some(note.as_str()), None]);

    let on = switch(&files, true, &signer);
    assert_eq!(on.summary, Summary::Patched, "{on:#?}");
    assert_eq!(
        refused(&outcomes(&on)[3]),
        format!("{}. It was left as it is.", crate::gst_plugin::NOT_OURS)
    );
    assert_eq!(outcomes(&on)[4], Outcome::Unchanged);
    assert!(!crate::gst_plugin::holds_line(&files.script).unwrap());

    // A line an earlier run wrote comes out; the file stays.
    script::set(
        &files.script,
        EDITS,
        GST_PLUGIN_EDIT_INDEX,
        true,
        &PerlCheck,
    );
    let off = switch(&files, false, &signer);
    assert_eq!(
        outcomes(&off)[3..],
        [Outcome::Unchanged, Outcome::Removed],
        "{off:#?}"
    );
    assert_eq!(off.summary, Summary::Original);
    assert_eq!(
        fs::read(&files.plugin.installed).unwrap(),
        crate::gst_plugin::testing::foreign()
    );
}

#[test]
fn an_app_without_its_plugin_changes_the_dlls_alone_and_says_so() {
    let dir = tempdir();
    let mut files = shipped(dir.path());
    files.plugin = Plugin::under(&dir.path().join("home"), None);
    let signer = FakeSigner::default();
    let on = switch(&files, true, &signer);
    assert_eq!(on.summary, Summary::Patched, "{on:#?}");
    assert!(refused(&outcomes(&on)[3]).starts_with(crate::gst_plugin::NOT_IN_APP));
    assert!(!files.plugin.installed.exists());
    assert!(!crate::gst_plugin::holds_line(&files.script).unwrap());
}

#[test]
fn a_launcher_perl_turns_down_is_left_as_it_was() {
    let dir = tempdir();
    let files = shipped(dir.path());
    let signer = FakeSigner::default();
    let on = set(&files, true, &signer, &RejectScript, &none_hold);
    assert!(
        matches!(outcomes(&on)[4], Outcome::Failed { .. }),
        "{on:#?}"
    );
    assert_eq!(
        fs::read_to_string(&files.script.installed).unwrap(),
        launcher()
    );
}

#[test]
fn turning_off_keeps_the_plugin_while_another_runner_uses_it_or_may() {
    for (others, note) in [
        (Ok(true), KEPT_FOR_OTHERS.to_owned()),
        (
            Err("another CrossOver could not be read".to_owned()),
            "Kept, as another CrossOver could not be read.".to_owned(),
        ),
    ] {
        let dir = tempdir();
        let files = shipped(dir.path());
        let signer = FakeSigner::default();
        switch(&files, true, &signer);
        let off = set(&files, false, &signer, &PerlCheck, &|| others.clone());
        assert_eq!(outcomes(&off)[3..], [Outcome::Unchanged, Outcome::Removed]);
        assert_eq!(notes(&off)[3], Some(note.as_str()));
        assert!(files.plugin.installed.exists());
        assert_eq!(off.summary, Summary::Original, "{off:#?}");
    }
}

#[test]
fn whether_others_use_the_plugin_is_asked_only_when_it_would_go() {
    let dir = tempdir();
    let files = shipped(dir.path());
    let signer = FakeSigner::default();
    let asked = std::cell::Cell::new(0);
    let count = || {
        asked.set(asked.get() + 1);
        Ok(false)
    };
    set(&files, true, &signer, &PerlCheck, &count);
    set(&files, false, &signer, &PerlCheck, &count);
    assert_eq!(asked.get(), 1);
}

/// What `files` reaches, as `(intel, arm)`; the switch names no layer.
fn reached(files: &Files) -> (bool, bool) {
    let (_, reach) = view(files, &FakeSigner::default());
    assert_eq!(reach.layer, None);
    (reach.intel, reach.arm)
}

/// `files` with an arm64 DLL the engine does not know.
fn arm64_unknown(dir: &Path) -> Files {
    files(dir, &x86_64(), &i386(), &unknown(ARM64))
}

#[test]
fn the_plugin_reaches_arm_bottles_while_the_arm64_dll_is_left_as_shipped() {
    let dir = tempdir();
    let files = arm64_unknown(dir.path());
    assert!(notes(&status(&files, &FakeSigner::default()))[2].is_some());
    assert_eq!(reached(&files), (true, true));
}

/// Puts something in the plugin part's way, in a CrossOver's files under a
/// folder.
type InTheWay = fn(&mut Files, &Path);

/// Ways the switch leaves the plugin part as it is.
fn plugin_left_alone() -> [(&'static str, InTheWay); 3] {
    let no_place: InTheWay = |files, _| {
        let shipped_launcher = crate::launcher_env::testing::LAUNCHER;
        fs::write(&files.script.installed, shipped_launcher).unwrap();
    };
    let foreign: InTheWay = |files, _| {
        fs::create_dir_all(files.plugin.folder()).unwrap();
        let plugin = crate::gst_plugin::testing::foreign();
        fs::write(&files.plugin.installed, plugin).unwrap();
    };
    let not_in_app: InTheWay = |files, dir| {
        files.plugin = Plugin::under(&dir.join("home"), None);
    };
    [
        ("no place for the line", no_place),
        ("a plugin Cuvee did not write", foreign),
        ("no plugin in the app", not_in_app),
    ]
}

/// The arm64 DLL left as shipped reaches no Arm bottle, and neither does a
/// plugin part the switch leaves as it is, whatever is in its way.
#[test]
fn a_plugin_part_left_alone_reaches_no_arm_bottle() {
    for (case, leave) in plugin_left_alone() {
        let dir = tempdir();
        let mut files = arm64_unknown(dir.path());
        leave(&mut files, dir.path());
        assert_eq!(reached(&files), (true, false), "{case}");
    }
}

/// The arm64 DLL the switch changes reaches Arm bottles by itself, so
/// they count while the plugin part is left as it is.
#[test]
fn the_arm64_dll_reaches_arm_bottles_while_the_plugin_part_is_left_alone() {
    for (case, leave) in plugin_left_alone() {
        let dir = tempdir();
        let mut files = shipped(dir.path());
        leave(&mut files, dir.path());
        assert_eq!(reached(&files), (true, true), "{case}");
    }
}

#[test]
fn the_plugin_reaches_no_kind_of_bottle_the_runner_has_no_wine_for() {
    let dir = tempdir();
    let mut files = arm64_unknown(dir.path());
    files.wines = vec![Arch::Intel];
    assert_eq!(reached(&files), (true, false));
}

//! NVAPI's places found, checked and patched in DLLs written byte by byte.

use super::testing::{
    ABSOLUTE, ARCH_AT, ARCH_INFO, BRANCH_AT, CODE, CONSTANT_AT, DIR64, DISCARDABLE, Dll, FULL_NAME,
    IMAGE_BASE, LOAD_AT, LOAD_END, LOADED_ARCH_INFO, MOVDQA, NAME_AT, RDATA, READ_ONLY, STORE_AT,
    TEXT, rip, rva,
};

use super::*;

const ID: GpuIdentity = GpuIdentity::CROSSOVER;
const SHIPPED_ARCH: [u8; 8] = [0x90, 0x01, 0, 0, 0x02, 0, 0, 0];
const CUVEE_ARCH: [u8; 8] = [0xb0, 0x01, 0, 0, 0x02, 0, 0, 0];

fn unrecognised(dll: &Dll) -> String {
    match inspect(&dll.bytes(), &ID) {
        NvapiState::Unrecognised { why } => why,
        other => panic!("expected an unrecognised file, got {other:?}"),
    }
}

/// `dll` with Cuvee's bytes at every place.
fn patched(mut dll: Dll) -> Dll {
    dll.put(TEXT, NAME_AT, b"RTX 5090");
    dll.put(TEXT, ARCH_AT, &CUVEE_ARCH);
    dll.put(RDATA, BRANCH_AT, b"r999_99\0");
    dll
}

#[test]
fn a_file_as_dxmt_ships_it_is_original() {
    assert_eq!(inspect(&Dll::shipped().bytes(), &ID), NvapiState::Original);
}

#[test]
fn patching_changes_the_three_places_only_and_reads_as_patched() {
    let dll = Dll::shipped();
    let before = dll.bytes();
    let after = patch(&before, &ID).unwrap();
    assert_eq!(after, patched(Dll::shipped()).bytes());
    let changed: Vec<usize> = (0..before.len())
        .filter(|&at| before[at] != after[at])
        .collect();
    let name = dll.offset(TEXT, NAME_AT);
    let arch = dll.offset(TEXT, ARCH_AT);
    let branch = dll.offset(RDATA, BRANCH_AT);
    // "RTX 4090" to "RTX 5090", 0x190 to 0x1B0, "{}_000" to "999_99".
    let expected: Vec<usize> = [arch, name + 4]
        .into_iter()
        .chain(branch + 1..branch + 7)
        .collect();
    assert_eq!(changed, expected);
    assert_eq!(inspect(&after, &ID), NvapiState::Patched);
}

#[test]
fn a_patched_file_is_not_patched_again() {
    let dll = patched(Dll::shipped());
    assert_eq!(
        patch(&dll.bytes(), &ID).unwrap_err(),
        "it is already patched"
    );
}

#[test]
fn a_file_patched_at_some_places_only_is_left_alone() {
    let mut dll = Dll::shipped();
    dll.put(TEXT, NAME_AT, b"RTX 5090");
    assert_eq!(inspect(&dll.bytes(), &ID), NvapiState::PartlyPatched);
    assert_eq!(
        patch(&dll.bytes(), &ID).unwrap_err(),
        "it is partly patched"
    );
}

#[test]
fn each_place_holding_neither_dxmt_s_bytes_nor_cuvee_s_is_not_there() {
    for (section, at, bytes, what) in [
        (TEXT, NAME_AT, &b"RTX 3090"[..], "card name"),
        (
            TEXT,
            ARCH_AT,
            &[0xa0, 0x01, 0, 0, 0x02, 0, 0, 0],
            "architecture",
        ),
        (RDATA, BRANCH_AT, b"r{}_001\0", "branch"),
    ] {
        let mut dll = Dll::shipped();
        dll.put(section, at, bytes);
        assert_eq!(unrecognised(&dll), format!("its {what} is not there"));
    }
}

#[test]
fn a_branch_without_its_terminator_is_not_dxmt_s() {
    let mut dll = Dll::shipped();
    dll.put(RDATA, BRANCH_AT + 7, b"0");
    assert_eq!(unrecognised(&dll), "its branch is not there");
}

#[test]
fn each_place_found_twice_is_refused() {
    for (bytes, what) in [
        (&b"RTX 4090"[..], "card name"),
        (b"RTX 5090", "card name"),
        (b"r{}_000\0", "branch"),
        (b"r999_99\0", "branch"),
    ] {
        let mut dll = Dll::shipped();
        dll.put(RDATA, 32, bytes);
        assert_eq!(
            unrecognised(&dll),
            format!("its {what} is found 2 times"),
            "{bytes:?}"
        );
    }
}

#[test]
fn the_architecture_found_twice_in_get_arch_info_is_refused() {
    let mut dll = Dll::shipped();
    dll.put(TEXT, ARCH_INFO.start - 8, &CUVEE_ARCH);
    dll.functions[0].1.start -= 8;
    assert_eq!(unrecognised(&dll), "its architecture is found 2 times");
}

#[test]
fn the_architecture_outside_get_arch_info_does_not_count() {
    // DXMT's own file holds Cuvee's pair twice elsewhere.
    let mut dll = Dll::shipped();
    dll.put(RDATA, 32, &CUVEE_ARCH);
    dll.put(TEXT, FULL_NAME.end, &SHIPPED_ARCH);
    assert_eq!(inspect(&dll.bytes(), &ID), NvapiState::Original);
}

#[test]
fn the_architecture_in_a_function_checking_one_version_only_is_not_there() {
    for version in [0x0001_0010u32, 0x0002_0010] {
        let mut dll = Dll::shipped();
        let at = dll.sections[TEXT].data[ARCH_INFO.start as usize..]
            .windows(4)
            .position(|bytes| bytes == version.to_le_bytes())
            .unwrap();
        dll.put(TEXT, ARCH_INFO.start + at as u32, &[0; 4]);
        assert_eq!(unrecognised(&dll), "its architecture is not there");
    }
}

/// GetArchInfo starting at `start`, with the pair first and both
/// versions after it.
fn pair_first(start: u32) -> Dll {
    let mut dll = Dll::shipped();
    dll.put(TEXT, ARCH_INFO.end, &0x0001_0010u32.to_le_bytes());
    dll.put(TEXT, ARCH_INFO.end + 4, &0x0002_0010u32.to_le_bytes());
    dll.functions[0].1 = start..ARCH_INFO.end + 8;
    dll
}

#[test]
fn the_architecture_at_either_end_of_get_arch_info_is_found() {
    let mut dll = Dll::shipped();
    dll.functions[0].1.end = ARCH_AT + 8;
    assert_eq!(inspect(&dll.bytes(), &ID), NvapiState::Original);
    assert_eq!(
        inspect(&pair_first(ARCH_AT).bytes(), &ID),
        NvapiState::Original
    );
}

#[test]
fn the_architecture_reaching_out_of_get_arch_info_is_not_there() {
    let mut dll = Dll::shipped();
    dll.functions[0].1.end = ARCH_AT + 7;
    assert_eq!(unrecognised(&dll), "its architecture is not there");
    assert_eq!(
        unrecognised(&pair_first(ARCH_AT + 1)),
        "its architecture is not there"
    );
}

#[test]
fn a_file_without_a_function_table_has_its_architecture_in_uncovered_code() {
    let mut dll = Dll::shipped();
    dll.functions.clear();
    assert_eq!(inspect(&dll.bytes(), &ID), NvapiState::Original);
}

/// DXMT's file with GetArchInfo a leaf function, as DXMT f0f9000's build
/// has it: `.pdata` lists no function there.
fn leaf_arch_info() -> Dll {
    let mut dll = Dll::shipped();
    dll.functions.retain(|(_, range)| *range != ARCH_INFO);
    dll
}

#[test]
fn a_leaf_get_arch_info_is_found_and_patched() {
    let dll = leaf_arch_info();
    assert_eq!(inspect(&dll.bytes(), &ID), NvapiState::Original);
    let after = patch(&dll.bytes(), &ID).unwrap();
    assert_eq!(after, patched(leaf_arch_info()).bytes());
    assert_eq!(inspect(&after, &ID), NvapiState::Patched);
}

#[test]
fn an_uncovered_stretch_checking_one_version_only_has_no_architecture() {
    for version in [0x0001_0010u32, 0x0002_0010] {
        let mut dll = leaf_arch_info();
        let at = dll.sections[TEXT].data[ARCH_INFO.start as usize..]
            .windows(4)
            .position(|bytes| bytes == version.to_le_bytes())
            .unwrap();
        dll.put(TEXT, ARCH_INFO.start + at as u32, &[0; 4]);
        assert_eq!(unrecognised(&dll), "its architecture is not there");
    }
}

#[test]
fn the_architecture_twice_in_an_uncovered_stretch_is_refused() {
    let mut dll = leaf_arch_info();
    dll.put(TEXT, 4, &SHIPPED_ARCH);
    assert_eq!(unrecognised(&dll), "its architecture is found 2 times");
}

#[test]
fn get_arch_info_s_bytes_outside_code_are_not_there() {
    let mut dll = leaf_arch_info();
    let code = dll.sections[TEXT].data[ARCH_INFO.start as usize..ARCH_INFO.end as usize].to_vec();
    dll.put(TEXT, ARCH_INFO.start, &vec![0xcc; code.len()]);
    dll.section(".data2", &code, READ_ONLY);
    assert_eq!(unrecognised(&dll), "its architecture is not there");
}

#[test]
fn a_place_in_a_discardable_section_is_refused() {
    let mut dll = Dll::shipped();
    dll.put(RDATA, BRANCH_AT, b"r{}_00X\0");
    dll.section(".debug", b"..r{}_000\0", DISCARDABLE);
    assert_eq!(
        unrecognised(&dll),
        "its branch lies in a section Windows discards"
    );
}

#[test]
fn a_place_past_what_windows_loads_is_refused() {
    let mut dll = Dll::shipped();
    dll.sections[RDATA].loaded = Some(BRANCH_AT + 7);
    assert_eq!(
        unrecognised(&dll),
        "its branch lies outside what Windows loads"
    );
}

#[test]
fn a_place_ending_where_its_section_ends_is_found() {
    let mut dll = Dll::shipped();
    dll.sections[RDATA].loaded = Some(BRANCH_AT + 8);
    assert_eq!(inspect(&dll.bytes(), &ID), NvapiState::Original);
    // And one starting where its section starts.
    let mut dll = Dll::shipped();
    dll.put(RDATA, BRANCH_AT, b"r{}_00X\0");
    dll.section(".rodata", b"r{}_000\0", READ_ONLY);
    assert_eq!(inspect(&dll.bytes(), &ID), NvapiState::Original);
}

#[test]
fn a_place_in_no_section_is_refused() {
    let mut dll = Dll::shipped();
    dll.put(RDATA, BRANCH_AT, b"r{}_00X\0");
    let mut data = dll.bytes();
    // Between the section headers and the first section.
    data[0x300..0x308].copy_from_slice(b"r{}_000\0");
    assert_eq!(
        inspect(&data, &ID),
        NvapiState::Unrecognised {
            why: "its branch lies outside what Windows loads".into()
        }
    );
}

#[test]
fn a_relocation_over_a_place_is_refused() {
    for (section, at, what) in [
        (TEXT, NAME_AT, "card name"),
        (TEXT, ARCH_AT, "architecture"),
        (RDATA, BRANCH_AT, "branch"),
    ] {
        // A relocation changes 8 bytes: one starting 7 before the place
        // reaches it, and one at its last byte.
        for start in [at - 7, at + 7] {
            let mut dll = Dll::shipped();
            dll.relocations.push((section, start, DIR64));
            assert_eq!(
                unrecognised(&dll),
                format!("a relocation changes its {what}"),
                "{start}"
            );
        }
    }
}

#[test]
fn relocations_beside_a_place_or_padding_over_it_are_harmless() {
    for (section, at) in [(TEXT, NAME_AT), (TEXT, ARCH_AT), (RDATA, BRANCH_AT)] {
        let mut dll = Dll::shipped();
        dll.relocations.push((section, at - 8, DIR64));
        dll.relocations.push((section, at + 8, DIR64));
        dll.relocations.push((section, at, ABSOLUTE));
        assert_eq!(inspect(&dll.bytes(), &ID), NvapiState::Original);
    }
}

#[test]
fn a_signed_file_is_read_but_not_patched() {
    let mut dll = Dll::shipped();
    dll.signed = true;
    assert_eq!(inspect(&dll.bytes(), &ID), NvapiState::Original);
    assert_eq!(
        patch(&dll.bytes(), &ID).unwrap_err(),
        "it is signed, and a change would break its signature"
    );
}

#[test]
fn a_file_that_is_not_a_64_bit_dll_is_refused() {
    for data in [
        b"not a DLL".to_vec(),
        crate::authenticode::testing::pe(crate::authenticode::testing::I386, 2, 0),
    ] {
        assert_eq!(
            inspect(&data, &ID),
            NvapiState::Unrecognised {
                why: "it is not a 64-bit Windows DLL".into()
            }
        );
        assert_eq!(
            patch(&data, &ID).unwrap_err(),
            "it is not a 64-bit Windows DLL"
        );
    }
}

#[test]
fn an_identity_nvapi_cannot_carry_is_refused() {
    for identity in [
        GpuIdentity {
            nvapi_name: "RTX 5090D",
            ..ID
        },
        GpuIdentity {
            branch: "r999_999",
            ..ID
        },
    ] {
        assert!(matches!(
            inspect(&Dll::shipped().bytes(), &identity),
            NvapiState::Unrecognised { .. }
        ));
        assert!(patch(&Dll::shipped().bytes(), &identity).is_err());
    }
}

#[test]
fn yaagl_s_identity_is_what_dxmt_answers_so_patching_to_it_changes_nothing() {
    let shipped = Dll::shipped().bytes();
    assert_eq!(inspect(&shipped, &GpuIdentity::YAAGL), NvapiState::Original);
    assert_eq!(patch(&shipped, &GpuIdentity::YAAGL).unwrap(), shipped);
}

#[test]
fn an_identity_sharing_some_of_dxmt_s_bytes_patches_the_rest_and_reads_as_patched() {
    let identity = GpuIdentity {
        nvapi_name: "RTX 4090",
        ..ID
    };
    let after = patch(&Dll::shipped().bytes(), &identity).unwrap();
    let mut expected = patched(Dll::shipped());
    expected.put(TEXT, NAME_AT, b"RTX 4090");
    assert_eq!(after, expected.bytes());
    assert_eq!(inspect(&after, &identity), NvapiState::Patched);
}

#[test]
fn an_identity_with_another_driver_is_refused_since_the_driver_is_not_patched() {
    let identity = GpuIdentity {
        driver: crate::identity::DriverVersion(57_218),
        ..ID
    };
    assert_eq!(
        patch(&Dll::shipped().bytes(), &identity).unwrap_err(),
        "DXMT's NVAPI answers driver 99999, and Cuvee does not change it"
    );
}

#[test]
fn a_function_starting_past_what_windows_loads_is_not_read() {
    // `.text` is loaded up to where GetArchInfo starts; the name moves to
    // `.rdata` so only the architecture depends on `.text`.
    let mut dll = Dll::shipped();
    dll.put(TEXT, NAME_AT, b"RTX 0000");
    dll.put(RDATA, 40, b"RTX 4090");
    dll.sections[TEXT].loaded = Some(ARCH_INFO.start);
    assert_eq!(unrecognised(&dll), "its architecture is not there");
}

#[test]
fn an_installed_copy_tells_the_card_it_holds_or_why_not() {
    let shipped = Dll::shipped().bytes();
    let as_shipped = |why: &str| NvapiIdentity::AsShipped { why: why.into() };
    let crossover = &crate::identity::CROSSOVER_IDENTITIES;
    let yaagl = &crate::identity::YAAGL_IDENTITIES;
    assert_eq!(
        tells(&patched(Dll::shipped()).bytes(), crossover),
        NvapiIdentity::Patched {
            card: Card::Rtx5090
        }
    );
    assert_eq!(
        tells(&shipped, yaagl),
        NvapiIdentity::Patched {
            card: Card::Rtx4090
        }
    );
    assert_eq!(
        tells(&shipped, crossover),
        as_shipped("it answers as DXMT ships it")
    );
    let mut partly = Dll::shipped();
    partly.put(TEXT, NAME_AT, b"RTX 5090");
    assert_eq!(
        tells(&partly.bytes(), crossover),
        as_shipped("it is partly patched")
    );
    assert_eq!(
        tells(b"not a DLL", crossover),
        as_shipped("it is not a 64-bit Windows DLL")
    );
}

#[test]
fn a_file_patched_at_any_place_is_changed() {
    let mut partly = Dll::shipped();
    partly.put(TEXT, NAME_AT, b"RTX 5090");
    assert!(changed(&partly.bytes(), &ID));
    assert!(changed(&patched(Dll::shipped()).bytes(), &ID));
    assert!(!changed(&Dll::shipped().bytes(), &ID));
    // Yaagl's identity is DXMT's own, so nothing is ever changed for it.
    assert!(!changed(&Dll::shipped().bytes(), &GpuIdentity::YAAGL));
    assert!(!changed(b"not a DLL", &ID));
}

/// Every identity Cuvee writes, of both runner kinds.
fn all_identities() -> Vec<GpuIdentity> {
    crate::identity::CROSSOVER_IDENTITIES
        .into_iter()
        .chain(crate::identity::YAAGL_IDENTITIES)
        .collect()
}

/// DXMT's file as shipped, with its card name in `.rdata` as well, as a
/// build that keeps the full name there has it.
fn name_twice() -> Dll {
    let mut dll = Dll::shipped();
    dll.put(RDATA, 32, SHIPPED_NAME);
    dll
}

#[test]
fn a_file_whose_name_is_found_twice_still_names_its_card_and_branch() {
    let identities = all_identities();
    assert_eq!(
        unrecognised(&name_twice()),
        "its card name is found 2 times"
    );
    let names: Vec<&str> = identities.iter().map(|i| i.nvapi_name).collect();
    assert_eq!(named(&name_twice().bytes(), &names), Some("RTX 4090"));
    assert_eq!(
        branch_held(&name_twice().bytes(), &identities),
        Some((SHIPPED_DRIVER, SHIPPED_BRANCH))
    );
}

#[test]
fn a_file_naming_two_cards_or_none_names_none() {
    let identities = all_identities();
    let names: Vec<&str> = identities.iter().map(|i| i.nvapi_name).collect();
    let mut other = name_twice();
    other.put(RDATA, 48, b"RTX 5090");
    assert_eq!(named(&other.bytes(), &names), None);
    let mut none = Dll::shipped();
    none.put(TEXT, NAME_AT, b"RTX 3090");
    assert_eq!(named(&none.bytes(), &names), None);
    // A card name found twice is still one card.
    let mut twice = Dll::shipped();
    twice.put(TEXT, NAME_AT, b"RTX 5090");
    twice.put(RDATA, 48, b"RTX 5090");
    assert_eq!(named(&twice.bytes(), &names), Some("RTX 5090"));
}

#[test]
fn the_branch_held_names_its_driver_or_none_when_two_or_none_are_held() {
    let identities = all_identities();
    let mut patched = Dll::shipped();
    patched.put(RDATA, BRANCH_AT, b"r999_99\0");
    assert_eq!(
        branch_held(&patched.bytes(), &identities),
        Some((ID.driver, ID.branch))
    );
    let mut both = Dll::shipped();
    both.put(RDATA, 32, b"r999_99\0");
    assert_eq!(branch_held(&both.bytes(), &identities), None);
    let mut neither = Dll::shipped();
    neither.put(RDATA, BRANCH_AT, b"r{}_001\0");
    assert_eq!(branch_held(&neither.bytes(), &identities), None);
}

/// Where `full_name_kept` puts the full name in `.rdata`, and where its
/// short name starts.
const FULL_NAME_KEPT_AT: u32 = 32;
const NAME_END_AT: u32 = FULL_NAME_KEPT_AT + 15;

/// DXMT's file as a build that keeps the full name in `.rdata` has it, as
/// DXMT f0f9000's does: GetFullName's immediate, and the full name's end,
/// which no code reads.
fn full_name_kept() -> Dll {
    let mut dll = Dll::shipped();
    dll.put(RDATA, FULL_NAME_KEPT_AT, b"NVIDIA GeForce RTX 4090\0");
    dll
}

#[test]
fn a_build_keeping_the_full_name_is_patched_at_both_name_places() {
    let dll = full_name_kept();
    let before = dll.bytes();
    assert_eq!(inspect(&before, &ID), NvapiState::Original);
    let after = patch(&before, &ID).unwrap();
    let changed: Vec<usize> = (0..before.len())
        .filter(|&at| before[at] != after[at])
        .collect();
    let arch = dll.offset(TEXT, ARCH_AT);
    let name = dll.offset(TEXT, NAME_AT);
    let end = dll.offset(RDATA, NAME_END_AT);
    let branch = dll.offset(RDATA, BRANCH_AT);
    let expected: Vec<usize> = [arch, name + 4]
        .into_iter()
        .chain(branch + 1..branch + 7)
        .chain([end + 4])
        .collect();
    assert_eq!(changed, expected);
    assert_eq!(inspect(&after, &ID), NvapiState::Patched);
    assert_eq!(
        tells(&after, &crate::identity::CROSSOVER_IDENTITIES),
        NvapiIdentity::Patched {
            card: Card::Rtx5090
        }
    );
}

#[test]
fn a_build_keeping_the_full_name_patched_at_one_name_place_is_partly_patched() {
    for (section, at) in [(TEXT, NAME_AT), (RDATA, NAME_END_AT)] {
        let mut dll = full_name_kept();
        dll.put(section, at, b"RTX 5090");
        assert_eq!(
            inspect(&dll.bytes(), &ID),
            NvapiState::PartlyPatched,
            "{section}"
        );
    }
}

#[test]
fn the_immediate_may_load_any_register() {
    for (rex, opcode) in [(0x48, 0xb8), (0x49, 0xbf), (0x48, 0xbc)] {
        let mut dll = full_name_kept();
        dll.put(TEXT, FULL_NAME.start, &[rex, opcode]);
        assert_eq!(
            inspect(&dll.bytes(), &ID),
            NvapiState::Original,
            "{rex:x} {opcode:x}"
        );
    }
}

/// `full_name_kept` changed by `change`: a name in a shape rule 1 does not
/// accept, found `times` times.
fn refused(change: impl Fn(&mut Dll), times: usize) {
    let mut dll = full_name_kept();
    change(&mut dll);
    assert_eq!(
        unrecognised(&dll),
        format!("its card name is found {times} times")
    );
}

#[test]
fn a_name_s_end_without_the_full_name_before_it_is_refused() {
    refused(
        |dll| dll.put(RDATA, FULL_NAME_KEPT_AT, b"NVIDIA GeForce_"),
        2,
    );
}

#[test]
fn a_name_s_end_without_its_terminator_is_refused() {
    refused(|dll| dll.put(RDATA, NAME_END_AT + 8, b"!"), 2);
}

#[test]
fn a_name_s_end_in_code_is_refused() {
    refused(
        |dll| {
            dll.put(RDATA, NAME_END_AT, b"RTX 409_");
            dll.section(".text2", b"NVIDIA GeForce RTX 4090\0", CODE);
        },
        2,
    );
}

#[test]
fn two_ends_of_the_full_name_are_refused() {
    refused(
        |dll| {
            dll.section(".rdata2", b"NVIDIA GeForce RTX 4090\0", READ_ONLY);
        },
        3,
    );
}

#[test]
fn two_immediates_are_refused() {
    refused(
        |dll| {
            dll.put(TEXT, 80, &[0x48, 0xb9]);
            dll.put(TEXT, 82, b"RTX 4090");
            dll.functions.push((TEXT, 80..91));
        },
        3,
    );
}

#[test]
fn an_immediate_of_no_mov_r64_imm64_is_refused() {
    for (rex, opcode) in [(0x40, 0xb8), (0x4a, 0xb8), (0x48, 0xb7), (0x48, 0xc0)] {
        refused(|dll| dll.put(TEXT, FULL_NAME.start, &[rex, opcode]), 2);
    }
}

#[test]
fn an_immediate_outside_a_function_is_refused() {
    refused(
        |dll| dll.functions.retain(|(_, range)| *range != FULL_NAME),
        2,
    );
    // The function must hold the whole instruction, from its prefix to
    // the immediate's last byte.
    refused(
        |dll| {
            for function in &mut dll.functions {
                if function.1 == FULL_NAME {
                    function.1.end = NAME_AT + 7;
                }
            }
        },
        2,
    );
    refused(
        |dll| {
            for function in &mut dll.functions {
                if function.1 == FULL_NAME {
                    function.1.start += 1;
                }
            }
        },
        2,
    );
}

#[test]
fn an_immediate_outside_code_is_refused() {
    refused(|dll| dll.sections[TEXT].flags = READ_ONLY, 2);
}

#[test]
fn a_name_s_end_in_a_section_windows_discards_is_refused() {
    let mut dll = full_name_kept();
    dll.put(RDATA, NAME_END_AT, b"RTX 409_");
    dll.section(".debug", b"NVIDIA GeForce RTX 4090\0", DISCARDABLE);
    assert_eq!(
        unrecognised(&dll),
        "its card name lies in a section Windows discards"
    );
}

#[test]
fn a_relocation_over_a_name_s_end_is_refused() {
    let mut dll = full_name_kept();
    dll.relocations.push((RDATA, NAME_END_AT, DIR64));
    assert_eq!(unrecognised(&dll), "a relocation changes its card name");
}

#[test]
fn a_name_s_end_whose_terminator_lies_outside_its_section_is_refused() {
    // The full name ends at `.rdata`'s last byte; the zero after it is the
    // file's padding, which Windows does not load.
    let mut dll = Dll::shipped();
    dll.put(RDATA, 41, b"NVIDIA GeForce RTX 4090");
    assert_eq!(unrecognised(&dll), "its card name is found 2 times");
}

// MARK: An NVAPI that names no card

/// As DXMT's builds before GetFullName and GetArchInfo: no code checking
/// the architecture structure, no name anywhere, the branch as shipped.
fn names_no_card() -> Dll {
    let mut dll = Dll::shipped();
    dll.put(
        TEXT,
        ARCH_INFO.start,
        &[0xcc; (ARCH_INFO.end - ARCH_INFO.start) as usize],
    );
    dll.put(
        TEXT,
        FULL_NAME.start,
        &[0xcc; (FULL_NAME.end - FULL_NAME.start) as usize],
    );
    dll
}

#[test]
fn a_file_without_name_or_architecture_tells_no_card() {
    let data = names_no_card().bytes();
    assert_eq!(inspect(&data, &ID), NvapiState::TellsNoCard);
    assert_eq!(
        tells(&data, crate::RunnerKind::CrossOver.identities()),
        NvapiIdentity::NoCard
    );
}

#[test]
fn naming_no_card_still_needs_dxmt_s_branch() {
    let mut dll = names_no_card();
    dll.put(RDATA, BRANCH_AT, b"x{}_000\0");
    assert!(matches!(
        inspect(&dll.bytes(), &ID),
        NvapiState::Unrecognised { .. }
    ));
}

#[test]
fn a_card_name_anywhere_is_not_naming_no_card() {
    for name in [&b"RTX 4090"[..], b"RTX 5090"] {
        let mut dll = names_no_card();
        dll.put(RDATA, 40, name);
        assert!(
            matches!(inspect(&dll.bytes(), &ID), NvapiState::Unrecognised { .. }),
            "{}",
            String::from_utf8_lossy(name)
        );
    }
}

#[test]
fn get_arch_info_without_a_name_is_not_naming_no_card() {
    let mut dll = Dll::shipped();
    dll.put(
        TEXT,
        FULL_NAME.start,
        &[0xcc; (FULL_NAME.end - FULL_NAME.start) as usize],
    );
    assert_eq!(unrecognised(&dll), "its card name is not there");
}

/// DXMT v0.80's release build with Cuvee's bytes for `identity` at every
/// place: the name, the constant GetArchInfo loads, and the branch.
fn release_patched(identity: &GpuIdentity) -> Dll {
    let mut dll = Dll::release();
    dll.put(TEXT, NAME_AT, &identity.nvapi_name_bytes().unwrap());
    let arch = [identity.architecture, identity.implementation].map(u32::to_le_bytes);
    dll.put(RDATA, CONSTANT_AT, &arch.concat());
    if identity.branch != SHIPPED_BRANCH {
        dll.put(RDATA, BRANCH_AT, &identity.branch_bytes().unwrap());
    }
    dll
}

#[test]
fn the_release_build_s_architecture_is_the_constant_get_arch_info_loads() {
    let dll = Dll::release();
    let before = dll.bytes();
    assert_eq!(inspect(&before, &ID), NvapiState::Original);
    let after = patch(&before, &ID).unwrap();
    assert_eq!(after, release_patched(&ID).bytes());
    let changed: Vec<usize> = (0..before.len())
        .filter(|&at| before[at] != after[at])
        .collect();
    let name = dll.offset(TEXT, NAME_AT);
    let arch = dll.offset(RDATA, CONSTANT_AT);
    let branch = dll.offset(RDATA, BRANCH_AT);
    // "RTX 4090" to "RTX 5090", "{}_000" to "999_99", 0x190 to 0x1B0.
    let expected: Vec<usize> = std::iter::once(name + 4)
        .chain(branch + 1..branch + 7)
        .chain([arch])
        .collect();
    assert_eq!(changed, expected);
    assert_eq!(inspect(&after, &ID), NvapiState::Patched);
}

#[test]
fn the_release_build_is_patched_and_read_back_for_every_card() {
    for (kind, identities) in [
        ("CrossOver", &crate::identity::CROSSOVER_IDENTITIES),
        ("Yaagl", &crate::identity::YAAGL_IDENTITIES),
    ] {
        for card in Card::ALL {
            let identity = &identities[card.index()];
            let after = patch(&Dll::release().bytes(), identity).unwrap();
            assert_eq!(after, release_patched(identity).bytes(), "{kind} {card:?}");
            assert_eq!(
                tells(&after, identities),
                NvapiIdentity::Patched { card },
                "{kind} {card:?}"
            );
        }
    }
}

#[test]
fn the_release_build_s_kept_original_is_what_restore_puts_back() {
    // What a restore writes back is the file before the patch: it reads as
    // DXMT ships it and takes the patch again.
    let original = Dll::release().bytes();
    let after = patch(&original, &ID).unwrap();
    assert_eq!(patch(&after, &ID).unwrap_err(), "it is already patched");
    assert_eq!(inspect(&original, &ID), NvapiState::Original);
    assert_eq!(patch(&original, &ID).unwrap(), after);
}

#[test]
fn the_constant_partly_patched_reads_as_partly_patched() {
    let mut dll = Dll::release();
    dll.put(RDATA, CONSTANT_AT, &CUVEE_ARCH);
    assert_eq!(inspect(&dll.bytes(), &ID), NvapiState::PartlyPatched);
    assert_eq!(patch(&dll.bytes(), &ID).unwrap_err(), PARTLY_PATCHED);
}

#[test]
fn another_reader_of_the_constant_is_refused() {
    let mut dll = Dll::release();
    // mov rcx, [rip+disp32] in the movdqa function, reading the pair.
    let load = [
        &[0x48, 0x8b, 0x0d][..],
        &rip(TEXT, MOVDQA.start + 7, RDATA, CONSTANT_AT),
    ]
    .concat();
    dll.put(TEXT, MOVDQA.start, &load);
    assert_eq!(unrecognised(&dll), "other code may read its architecture");
}

#[test]
fn a_16_byte_read_overlapping_the_constant_is_refused() {
    for at in [CONSTANT_AT - 15, CONSTANT_AT, CONSTANT_AT + 7] {
        let mut dll = Dll::release();
        dll.movdqa(at);
        assert_eq!(
            unrecognised(&dll),
            "other code may read its architecture",
            "a read at {at}"
        );
    }
    // Right before the pair, as the release build has it, and right after.
    for at in [CONSTANT_AT - 16, CONSTANT_AT + 8] {
        let mut dll = Dll::release();
        dll.movdqa(at);
        assert_eq!(inspect(&dll.bytes(), &ID), NvapiState::Original, "{at}");
    }
}

#[test]
fn a_relocated_pointer_near_the_constant_is_refused() {
    let pointer_at = CONSTANT_AT + 8;
    for (target, refused) in [
        (CONSTANT_AT - 15, true),
        (CONSTANT_AT + 7, true),
        (CONSTANT_AT - 16, false),
        (CONSTANT_AT + 8, false),
    ] {
        let mut dll = Dll::release();
        let pointer = IMAGE_BASE + u64::from(rva(RDATA, target));
        dll.put(RDATA, pointer_at, &pointer.to_le_bytes());
        dll.relocations.push((RDATA, pointer_at, DIR64));
        if refused {
            assert_eq!(
                unrecognised(&dll),
                "other code may read its architecture",
                "{target}"
            );
        } else {
            assert_eq!(inspect(&dll.bytes(), &ID), NvapiState::Original, "{target}");
        }
    }
}

#[test]
fn the_constant_twice_in_the_file_is_refused() {
    for bytes in [SHIPPED_ARCH, CUVEE_ARCH] {
        let mut dll = Dll::release();
        dll.put(RDATA, CONSTANT_AT + 8, &bytes);
        assert_eq!(unrecognised(&dll), "its architecture is found 2 times");
    }
    let mut dll = Dll::release();
    dll.put(TEXT, 8, &SHIPPED_ARCH);
    assert_eq!(unrecognised(&dll), "its architecture is found 2 times");
}

#[test]
fn the_constant_missing_is_not_there() {
    let mut dll = Dll::release();
    dll.put(RDATA, CONSTANT_AT, &[0; 8]);
    assert_eq!(unrecognised(&dll), "its architecture is not there");
}

#[test]
fn the_constant_in_a_code_section_is_not_there() {
    let mut dll = Dll::release();
    dll.sections[RDATA].flags = CODE;
    assert_eq!(unrecognised(&dll), "its architecture is not there");
}

#[test]
fn a_constant_without_get_arch_info_is_not_there() {
    let mut dll = Dll::release();
    dll.put(TEXT, LOADED_ARCH_INFO.start + 3, &[0; 4]);
    assert_eq!(unrecognised(&dll), "its architecture is not there");
}

#[test]
fn a_constant_get_arch_info_does_not_load_is_refused() {
    let not_loads: [(u32, &[u8]); 5] = [
        // No REX.W: mov eax, [rip+disp32].
        (LOAD_AT, &[0x40]),
        // Another opcode: mov [rip+disp32], rax.
        (LOAD_AT + 1, &[0x89]),
        // Not RIP-relative: mov rax, [rbp+disp32].
        (LOAD_AT + 2, &[0x85]),
        // Another place: the disp32 off by 8.
        (LOAD_AT + 3, &rip(TEXT, LOAD_END, RDATA, CONSTANT_AT + 8)),
        // Outside GetArchInfo: the function ends before the load.
        (LOAD_AT, &[0x48]),
    ];
    for (index, (at, bytes)) in not_loads.into_iter().enumerate() {
        let mut dll = Dll::release();
        dll.put(TEXT, at, bytes);
        if index == 4 {
            dll.functions[0].1.end = LOAD_AT + 6;
        }
        assert_eq!(
            unrecognised(&dll),
            "GetArchInfo does not load its architecture",
            "case {index}"
        );
    }
}

#[test]
fn the_load_may_use_any_64_bit_register() {
    // mov r9, [rip+disp32], then mov [rdx+4], r9.
    let mut dll = Dll::release();
    dll.put(TEXT, LOAD_AT, &[0x4c, 0x8b, 0x0d]);
    dll.put(TEXT, STORE_AT, &[0x4c, 0x89, 0x4a]);
    assert_eq!(inspect(&dll.bytes(), &ID), NvapiState::Original);
}

#[test]
fn the_load_may_carry_rex_b_which_its_operand_ignores() {
    // mov rax, [rip+disp32] with REX.B, which RIP-relative memory ignores.
    let mut dll = Dll::release();
    dll.put(TEXT, LOAD_AT, &[0x49]);
    assert_eq!(inspect(&dll.bytes(), &ID), NvapiState::Original);
}

#[test]
fn a_load_ending_where_get_arch_info_ends_is_found() {
    // Found, so what refuses it is the store it no longer holds.
    let mut dll = Dll::release();
    dll.functions[0].1.end = LOAD_END;
    assert_eq!(
        unrecognised(&dll),
        "GetArchInfo does not store the architecture it loads"
    );
    dll.functions[0].1.end = LOAD_END - 1;
    assert_eq!(
        unrecognised(&dll),
        "GetArchInfo does not load its architecture"
    );
}

#[test]
fn a_constant_past_what_windows_loads_is_refused() {
    let mut dll = Dll::release();
    dll.sections[RDATA].loaded = Some(CONSTANT_AT + 4);
    assert_eq!(
        unrecognised(&dll),
        "its architecture lies outside what Windows loads"
    );
}

#[test]
fn the_release_fixture_is_laid_out_as_windows_loads_it() {
    use object::LittleEndian as LE;
    use object::read::pe::PeFile64;
    let dll = Dll::release();
    let data = dll.bytes();
    let pe = PeFile64::parse(&*data).unwrap();
    let header = &pe.nt_headers().optional_header;
    let alignment = header.section_alignment.get(LE);
    let headers = header.size_of_headers.get(LE);
    for section in pe.section_table().iter() {
        let at = section.virtual_address.get(LE);
        assert!(at >= headers && at % alignment == 0, "{at:#x}");
    }
    // Its movdqa reads the 16 bytes right before the pair, as the
    // release's does.
    let disp = &dll.sections[TEXT].data[MOVDQA.start as usize + 4..MOVDQA.end as usize - 1];
    assert_eq!(disp, rip(TEXT, MOVDQA.end - 1, RDATA, CONSTANT_AT - 16));
}

#[test]
fn the_constant_loaded_twice_by_get_arch_info_is_refused() {
    // mov rcx, [rip+disp32] in place of the store to +0xc.
    let mut dll = Dll::release();
    let second = [
        &[0x48, 0x8b, 0x0d][..],
        &rip(TEXT, LOAD_END + 7, RDATA, CONSTANT_AT),
    ]
    .concat();
    dll.put(TEXT, LOAD_END, &second);
    assert_eq!(
        unrecognised(&dll),
        "GetArchInfo loads its architecture 2 times"
    );
}

#[test]
fn a_load_get_arch_info_does_not_store_is_refused() {
    let not_stores: [(u32, &[u8]); 5] = [
        // Another register: mov [rdx+4], rcx.
        (STORE_AT, &[0x48, 0x89, 0x4a]),
        // r8, not rax: mov [rdx+4], r8.
        (STORE_AT, &[0x4c, 0x89, 0x42]),
        // r8, not rdx, for a load into rdx: mov [rdx+4], r8.
        (LOAD_AT + 2, &[0x15]),
        // A 32-bit store: mov [rdx+4], eax.
        (STORE_AT, &[0x40, 0x89, 0x42]),
        // A register, not memory: mov rdx, rax.
        (STORE_AT, &[0x48, 0x89, 0xc2]),
    ];
    for (index, (at, bytes)) in not_stores.into_iter().enumerate() {
        let mut dll = Dll::release();
        dll.put(TEXT, at, bytes);
        if at == LOAD_AT + 2 {
            dll.put(TEXT, STORE_AT, &[0x4c, 0x89, 0x42]);
        }
        assert_eq!(
            unrecognised(&dll),
            "GetArchInfo does not store the architecture it loads",
            "case {index}"
        );
    }
    // A store right before the load does not count: both version checks,
    // then mov [rdx+4], rax and two nops, then the load.
    let mut dll = Dll::release();
    let before = [
        &[0x3d][..],
        &0x0001_0010u32.to_le_bytes(),
        &[0x3d],
        &0x0002_0010u32.to_le_bytes(),
        &[0x48, 0x89, 0x42, 0x04, 0x90, 0x90],
    ]
    .concat();
    dll.put(TEXT, LOADED_ARCH_INFO.start, &before);
    dll.put(TEXT, STORE_AT, &[0x48, 0x89, 0x4a]);
    assert_eq!(
        unrecognised(&dll),
        "GetArchInfo does not store the architecture it loads"
    );
}

#[test]
fn a_relocation_over_the_constant_is_refused() {
    let mut dll = Dll::release();
    dll.relocations.push((RDATA, CONSTANT_AT + 4, DIR64));
    assert_eq!(unrecognised(&dll), "a relocation changes its architecture");
}

use super::testing::{
    ARM64_ARCH_INFO, ARM64_BRANCH_AT, ARM64_FULL_NAME_AT, ARM64_NAME_AT, ARM64_PAIR,
    ARM64_SPARE_CODE, ARM64_SPARE_DATA, ARM64_VIEW_CODE, ARM64_VIEW_DATA, arm64_code,
};
use crate::runner::RunnerKind;

/// Where the arm64 pair starts in GetArchInfo.
const PAIR_AT: u32 = ARM64_PAIR as u32 * 4;

/// The arm64 pair's four instructions for an architecture and
/// implementation.
fn arm64_pair(architecture: u32, implementation: u32) -> Vec<u8> {
    arm64_code(&[
        0xD280_0008 | architecture << 5,
        0x2A1F_03E0,
        0x1280_0009,
        0xF2C0_0008 | implementation << 5,
    ])
}

/// `dll` with Cuvee's bytes at every place of the views `views`.
fn arm64_patched(mut dll: Dll, views: &[usize]) -> Dll {
    for &view in views {
        dll.put(TEXT, ARM64_VIEW_CODE[view] + PAIR_AT, &arm64_pair(0x1B0, 2));
        dll.put(RDATA, ARM64_VIEW_DATA[view] + ARM64_NAME_AT, b"RTX 5090");
        dll.put(RDATA, ARM64_VIEW_DATA[view] + ARM64_BRANCH_AT, b"r999_99\0");
    }
    dll
}

/// GetArchInfo's shape counts only in code: the same bytes at the start
/// of `.rdata`, right after `.text`, are no function.
#[test]
fn an_arm64_get_arch_info_shape_in_data_is_not_get_arch_info() {
    let mut dll = Dll::arm64(&[], &ARM64_VIEW_DATA);
    dll.put(RDATA, 0, &arm64_code(&ARM64_ARCH_INFO));
    let data = dll.bytes();
    let layout = Layout::of(&data).unwrap();
    assert!(layout.arm64);
    assert_eq!(layout.arch_info(&data), Vec::<Range<usize>>::new());
    let mut code = Dll::arm64(&[], &ARM64_VIEW_DATA);
    code.put(TEXT, 0, &arm64_code(&ARM64_ARCH_INFO));
    let data = code.bytes();
    assert_eq!(Layout::of(&data).unwrap().arch_info(&data).len(), 1);
}

/// The pair is found only where GetArchInfo holds it: the same four
/// instructions in the code just before it are another function's.
#[test]
fn an_arm64_pair_just_before_get_arch_info_is_not_its_place() {
    let shape = arm64_code(&ARM64_ARCH_INFO);
    let pair = &shape[PAIR_AT as usize..PAIR_AT as usize + 16];
    let mut dll = Dll::arm64x();
    for view in ARM64_VIEW_CODE {
        dll.put(TEXT, view - 16, pair);
    }
    assert_eq!(inspect(&dll.bytes(), &ID), NvapiState::Original);
}

/// Nor do bytes Windows does not load: `.text`'s virtual size ending
/// right after the pair, before the stores that follow it.
#[test]
fn an_arm64_get_arch_info_shape_past_the_loaded_code_is_not_get_arch_info() {
    let shape = arm64_code(&ARM64_ARCH_INFO);
    let mut dll = Dll::arm64(&[], &ARM64_VIEW_DATA);
    dll.put(TEXT, 0, &shape);
    let loaded = u32::try_from(shape.len()).unwrap();
    dll.sections[TEXT].loaded = Some(PAIR_AT + 16);
    let data = dll.bytes();
    assert_eq!(
        Layout::of(&data).unwrap().arch_info(&data),
        Vec::<Range<usize>>::new()
    );
    dll.sections[TEXT].loaded = Some(loaded);
    let data = dll.bytes();
    assert_eq!(Layout::of(&data).unwrap().arch_info(&data).len(), 1);
}

#[test]
fn an_arm64x_nvapi_as_dxmt_ships_it_is_original() {
    let data = Dll::arm64x().bytes();
    assert_eq!(inspect(&data, &ID), NvapiState::Original);
    assert_eq!(
        tells(&data, RunnerKind::CrossOver.identities()),
        NvapiIdentity::AsShipped {
            why: AS_SHIPPED.into()
        }
    );
}

#[test]
fn patching_an_arm64x_nvapi_changes_each_place_in_both_views() {
    let after = patch(&Dll::arm64x().bytes(), &ID).unwrap();
    assert_eq!(after, arm64_patched(Dll::arm64x(), &[0, 1]).bytes());
    assert_eq!(inspect(&after, &ID), NvapiState::Patched);
    assert_eq!(
        tells(&after, RunnerKind::CrossOver.identities()),
        NvapiIdentity::Patched {
            card: Card::Rtx5090
        }
    );
    assert!(changed(&after, &ID));
}

/// One place of an arm64 test DLL: its view 1 copy, bytes that are no
/// form of it, where a third copy goes and that copy.
struct Arm64Place {
    what: &'static str,
    section: usize,
    view_1: u32,
    other: Vec<u8>,
    spare: u32,
    third: Vec<u8>,
}

#[test]
fn an_arm64x_nvapi_place_found_once_or_three_times_is_refused() {
    let third_name = ARM64_SPARE_DATA + ARM64_FULL_NAME_AT;
    let third_branch = ARM64_SPARE_DATA + ARM64_BRANCH_AT;
    let cases = [
        Arm64Place {
            what: "card name",
            section: RDATA,
            view_1: ARM64_VIEW_DATA[1] + ARM64_NAME_AT,
            other: b"RTX 3090".to_vec(),
            spare: third_name,
            third: b"NVIDIA GeForce RTX 4090\0".to_vec(),
        },
        Arm64Place {
            what: "architecture",
            section: TEXT,
            view_1: ARM64_VIEW_CODE[1] + PAIR_AT,
            other: arm64_pair(0x1A0, 2),
            spare: ARM64_SPARE_CODE,
            third: arm64_code(&ARM64_ARCH_INFO),
        },
        Arm64Place {
            what: "branch",
            section: RDATA,
            view_1: ARM64_VIEW_DATA[1] + ARM64_BRANCH_AT,
            other: b"r{}_001\0".to_vec(),
            spare: third_branch,
            third: b"r{}_000\0".to_vec(),
        },
    ];
    for place in cases {
        let what = place.what;
        let mut once = Dll::arm64x();
        once.put(place.section, place.view_1, &place.other);
        assert_eq!(
            unrecognised(&once),
            format!("its {what} is found 1 times where an ARM64X image holds it twice")
        );
        let mut thrice = Dll::arm64x();
        thrice.put(place.section, place.spare, &place.third);
        assert_eq!(
            unrecognised(&thrice),
            format!("its {what} is found 3 times where an ARM64X image holds it twice")
        );
        assert!(patch(&thrice.bytes(), &ID).is_err());
    }
}

#[test]
fn an_arm64x_nvapi_whose_views_hold_two_forms_is_refused() {
    let dll = arm64_patched(Dll::arm64x(), &[1]);
    let why = "its card name is found twice, in two different forms";
    assert_eq!(unrecognised(&dll), why);
    assert_eq!(patch(&dll.bytes(), &ID).unwrap_err(), why);
}

#[test]
fn a_plain_arm64_nvapi_takes_each_place_once_only() {
    let one = Dll::arm64(&ARM64_VIEW_CODE[..1], &ARM64_VIEW_DATA[..1]);
    assert_eq!(inspect(&one.bytes(), &ID), NvapiState::Original);
    let after = patch(&one.bytes(), &ID).unwrap();
    assert_eq!(after, arm64_patched(one, &[0]).bytes());

    let two = Dll::arm64(&ARM64_VIEW_CODE, &ARM64_VIEW_DATA);
    assert_eq!(
        unrecognised(&two),
        "its card name is found 2 times, so which one to patch is unknown"
    );
}

#[test]
fn the_arm64_pair_outside_get_arch_info_does_not_count() {
    let mut dll = Dll::arm64x();
    let stray = arm64_pair(0x190, 2);
    dll.put(TEXT, ARM64_SPARE_CODE, &stray);
    assert_eq!(inspect(&dll.bytes(), &ID), NvapiState::Original);
    let after = patch(&dll.bytes(), &ID).unwrap();
    let at = dll.offset(TEXT, ARM64_SPARE_CODE);
    assert_eq!(&after[at..at + stray.len()], stray.as_slice());
}

#[test]
fn arm64_get_arch_info_must_hold_each_instruction_as_dxmt_does() {
    // Each instruction but the pair's immediates, changed in both views:
    // another register, or the other condition for a branch.
    for (index, word) in ARM64_ARCH_INFO.iter().enumerate() {
        let mut dll = Dll::arm64x();
        let changed = word ^ 1;
        for view in ARM64_VIEW_CODE {
            dll.put(TEXT, view + 4 * index as u32, &changed.to_le_bytes());
        }
        if index == ARM64_ARCH_INFO.len() - 1 {
            // ret is not part of GetArchInfo's shape.
            assert_eq!(inspect(&dll.bytes(), &ID), NvapiState::Original);
        } else {
            assert_eq!(
                unrecognised(&dll),
                "its architecture is not there",
                "instruction {index}"
            );
        }
    }
}

#[test]
fn arm64_get_arch_info_branching_elsewhere_is_still_found() {
    let mut dll = Dll::arm64x();
    for view in ARM64_VIEW_CODE {
        // b.eq and b.ne, each one instruction further.
        for (index, word) in [(3, 0x5400_00C0u32), (7, 0x5400_0121)] {
            dll.put(TEXT, view + 4 * index, &word.to_le_bytes());
        }
    }
    assert_eq!(inspect(&dll.bytes(), &ID), NvapiState::Original);
}

#[test]
fn an_arm64_card_name_outside_a_full_name_is_refused() {
    let mut dll = Dll::arm64x();
    dll.put(RDATA, ARM64_SPARE_DATA, b"RTX 4090\0");
    assert_eq!(
        unrecognised(&dll),
        "its card name is found outside the full name"
    );
}

#[test]
fn a_relocation_over_an_arm64_place_is_refused() {
    let mut dll = Dll::arm64x();
    dll.relocations
        .push((RDATA, ARM64_VIEW_DATA[1] + ARM64_BRANCH_AT, DIR64));
    assert_eq!(unrecognised(&dll), "a relocation changes its branch");
}

#[test]
fn an_arm64_pair_too_wide_for_its_instructions_cannot_be_written() {
    let data = Dll::arm64x().bytes();
    for (identity, what) in [
        (
            GpuIdentity {
                architecture: 0x1_0000,
                ..ID
            },
            "architecture",
        ),
        (
            GpuIdentity {
                implementation: 0x1_0000,
                ..ID
            },
            "implementation",
        ),
    ] {
        let why = format!("its {what} does not fit the instruction that writes it");
        assert_eq!(patch(&data, &identity).unwrap_err(), why);
    }
    // The widest that fits is written.
    let widest = GpuIdentity {
        architecture: 0xFFFF,
        implementation: 0xFFFF,
        ..ID
    };
    let after = patch(&data, &widest).unwrap();
    let at = Dll::arm64x().offset(TEXT, ARM64_VIEW_CODE[0] + PAIR_AT);
    assert_eq!(&after[at..at + 16], arm64_pair(0xFFFF, 0xFFFF).as_slice());
}

#[test]
fn an_arm64x_nvapi_naming_no_card_tells_none() {
    let mut dll = Dll::arm64x();
    let get_arch_info = vec![0; ARM64_ARCH_INFO.len() * 4];
    for view in 0..2 {
        dll.put(TEXT, ARM64_VIEW_CODE[view], &get_arch_info);
        dll.put(RDATA, ARM64_VIEW_DATA[view] + ARM64_FULL_NAME_AT, &[0; 24]);
    }
    assert_eq!(inspect(&dll.bytes(), &ID), NvapiState::TellsNoCard);
    assert_eq!(
        tells(&dll.bytes(), RunnerKind::CrossOver.identities()),
        NvapiIdentity::NoCard
    );
    // Its branch found once is not DXMT's either.
    dll.put(RDATA, ARM64_VIEW_DATA[1] + ARM64_BRANCH_AT, &[0; 8]);
    assert!(matches!(
        inspect(&dll.bytes(), &ID),
        NvapiState::Unrecognised { .. }
    ));
}

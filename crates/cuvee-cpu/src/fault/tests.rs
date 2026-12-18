use super::*;

/// A non-canonical address: bit 47 clear, bit 48 set.
const NON_CANONICAL: u64 = 0x0001_0000_0000_0000;

fn registers(rax: u64) -> Registers {
    let mut r = Registers {
        rip: 0x1000,
        ..Registers::default()
    };
    r.gpr[0] = rax;
    r.gpr[4] = 0x7000; // RSP
    r.gpr[5] = 0x8000; // RBP
    r.gpr[8] = 0x9000; // R8
    r
}

fn never_asked(_: u64) -> bool {
    panic!("the operand must not be read")
}

// clwb [rax]
const CLWB_RAX: [u8; 4] = [0x66, 0x0f, 0xae, 0x30];

#[test]
fn clwb_on_a_readable_byte_is_skipped() {
    let mut asked = None;
    let got = on_illegal(&CLWB_RAX, &registers(0x2000), |a| {
        asked = Some(a);
        true
    });
    assert_eq!(got, Illegal::Skip { len: 4 });
    assert_eq!(asked, Some(0x2000));
}

#[test]
fn clwb_on_an_unreadable_byte_is_a_page_fault() {
    let got = on_illegal(&CLWB_RAX, &registers(0x2000), |_| false);
    assert_eq!(
        got,
        Illegal::Raise {
            fault: Fault::Page { address: 0x2000 },
            operand: 0x2000
        }
    );
}

#[test]
fn clwb_on_a_non_canonical_address_is_a_general_protection_fault() {
    let got = on_illegal(&CLWB_RAX, &registers(NON_CANONICAL), never_asked);
    assert_eq!(
        got,
        Illegal::Raise {
            fault: Fault::General,
            operand: NON_CANONICAL
        }
    );
}

#[test]
fn clwb_through_rsp_or_rbp_on_a_non_canonical_address_is_a_stack_fault() {
    let mut r = registers(0);
    r.gpr[4] = NON_CANONICAL;
    // clwb [rsp]
    let got = on_illegal(&[0x66, 0x0f, 0xae, 0x34, 0x24], &r, never_asked);
    assert_eq!(
        got,
        Illegal::Raise {
            fault: Fault::Stack,
            operand: NON_CANONICAL
        }
    );
    let mut r = registers(0);
    r.gpr[5] = NON_CANONICAL;
    // clwb [rbp+0]
    let got = on_illegal(&[0x66, 0x0f, 0xae, 0x75, 0x00], &r, never_asked);
    assert_eq!(
        got,
        Illegal::Raise {
            fault: Fault::Stack,
            operand: NON_CANONICAL
        }
    );
}

#[test]
fn clwb_with_rex_and_displacement() {
    // clwb [r8+0x10]
    let mut asked = None;
    let got = on_illegal(&[0x66, 0x41, 0x0f, 0xae, 0x70, 0x10], &registers(0), |a| {
        asked = Some(a);
        true
    });
    assert_eq!(got, Illegal::Skip { len: 6 });
    assert_eq!(asked, Some(0x9010));
}

#[test]
fn clwb_rip_relative() {
    // clwb [rip+0x10], 8 bytes at 0x1000
    let mut asked = None;
    let got = on_illegal(
        &[0x66, 0x0f, 0xae, 0x35, 0x10, 0, 0, 0],
        &registers(0),
        |a| {
            asked = Some(a);
            true
        },
    );
    assert_eq!(got, Illegal::Skip { len: 8 });
    assert_eq!(asked, Some(0x1018));
}

#[test]
fn clwb_through_fs_skips_without_a_check() {
    // clwb fs:[rax]
    let got = on_illegal(
        &[0x64, 0x66, 0x0f, 0xae, 0x30],
        &registers(NON_CANONICAL),
        never_asked,
    );
    assert_eq!(got, Illegal::Skip { len: 5 });
}

#[test]
fn locked_clwb_is_not_ours() {
    let got = on_illegal(
        &[0xf0, 0x66, 0x0f, 0xae, 0x30],
        &registers(0x2000),
        never_asked,
    );
    assert_eq!(got, Illegal::NotOurs);
}

#[test]
fn cldemote_is_skipped() {
    // cldemote [rax]
    let got = on_illegal(&[0x0f, 0x1c, 0x00], &registers(NON_CANONICAL), never_asked);
    assert_eq!(got, Illegal::Skip { len: 3 });
}

#[test]
fn rdpid_names_its_register() {
    // rdpid rax
    let got = on_illegal(&[0xf3, 0x0f, 0xc7, 0xf8], &registers(0), never_asked);
    assert_eq!(
        got,
        Illegal::ProcessorNumber {
            register: 0,
            len: 4
        }
    );
    // rdpid r9
    let got = on_illegal(&[0xf3, 0x41, 0x0f, 0xc7, 0xf9], &registers(0), never_asked);
    assert_eq!(
        got,
        Illegal::ProcessorNumber {
            register: 9,
            len: 5
        }
    );
}

#[test]
fn other_instructions_are_not_ours() {
    // ud2
    assert_eq!(
        on_illegal(&[0x0f, 0x0b], &registers(0), never_asked),
        Illegal::NotOurs
    );
    // clflushopt [rax], which Rosetta runs itself
    assert_eq!(
        on_illegal(&[0x66, 0x0f, 0xae, 0x38], &registers(0), never_asked),
        Illegal::NotOurs
    );
    assert_eq!(
        on_illegal(&[], &registers(0), never_asked),
        Illegal::NotOurs
    );
}

#[test]
fn trap_states() {
    assert_eq!(
        Fault::Page { address: 0x2000 }.trap_state(0x2000),
        TrapState {
            number: 14,
            error: 4,
            address: 0x2000
        }
    );
    assert_eq!(
        Fault::General.trap_state(7),
        TrapState {
            number: 13,
            error: 0,
            address: 7
        }
    );
    assert_eq!(
        Fault::Stack.trap_state(9),
        TrapState {
            number: 12,
            error: 0,
            address: 9
        }
    );
}

#[test]
fn a_non_canonical_page_fault_becomes_general_protection() {
    assert_eq!(
        corrected_trap(trap::PAGE, NON_CANONICAL),
        Some(trap::GENERAL)
    );
}

#[test]
fn other_faults_stay_as_they_are() {
    assert_eq!(corrected_trap(trap::PAGE, 0x2000), None);
    assert_eq!(corrected_trap(trap::STACK, NON_CANONICAL), None);
    assert_eq!(corrected_trap(trap::GENERAL, NON_CANONICAL), None);
}

#[test]
fn rdseed_names_its_register_and_width() {
    let cases: [(&[u8], usize, SeedWidth); 5] = [
        // rdseed ax
        (&[0x66, 0x0f, 0xc7, 0xf8], 0, SeedWidth::Word),
        // rdseed eax
        (&[0x0f, 0xc7, 0xf8], 0, SeedWidth::Dword),
        // rdseed rax
        (&[0x48, 0x0f, 0xc7, 0xf8], 0, SeedWidth::Qword),
        // rdseed r9d
        (&[0x41, 0x0f, 0xc7, 0xf9], 9, SeedWidth::Dword),
        // rdseed r9
        (&[0x49, 0x0f, 0xc7, 0xf9], 9, SeedWidth::Qword),
    ];
    for (bytes, register, width) in cases {
        assert_eq!(
            on_illegal(bytes, &registers(0), never_asked),
            Illegal::Seed {
                register,
                width,
                len: bytes.len() as u64
            },
            "{bytes:02x?}"
        );
    }
}

#[test]
fn locked_rdseed_is_not_ours() {
    let got = on_illegal(&[0xf0, 0x0f, 0xc7, 0xf8], &registers(0), never_asked);
    assert_eq!(got, Illegal::NotOurs);
}

#[test]
fn the_same_opcode_with_a_memory_operand_is_not_ours() {
    // vmptrst [rax]: 0F C7 /7 with a memory operand.
    let got = on_illegal(&[0x0f, 0xc7, 0x38], &registers(0), never_asked);
    assert_eq!(got, Illegal::NotOurs);
}

#[test]
fn serialize_is_skipped() {
    let got = on_illegal(&[0x0f, 0x01, 0xe8], &registers(0), never_asked);
    assert_eq!(got, Illegal::Skip { len: 3 });
}

#[test]
fn serialize_with_a_prefix_is_another_instruction_and_not_ours() {
    // setssbsy, xsusldtrk, and a locked serialize.
    for bytes in [
        [0xf3, 0x0f, 0x01, 0xe8],
        [0xf2, 0x0f, 0x01, 0xe8],
        [0xf0, 0x0f, 0x01, 0xe8],
    ] {
        assert_eq!(
            on_illegal(&bytes, &registers(0), never_asked),
            Illegal::NotOurs,
            "{bytes:02x?}"
        );
    }
}

/// Every RFLAGS bit RDSEED leaves alone set, with every arithmetic flag it
/// writes set too: CF, PF, AF, ZF, SF and OF.
const OTHER_FLAGS: u64 = 0x0020_0602;
const ARITHMETIC_FLAGS: u64 = 0x08d5;
const CF: u64 = 1;

#[test]
fn a_seed_fills_the_register_and_sets_only_cf() {
    let old = 0x1111_2222_3333_4444;
    let seed = 0xaaaa_bbbb_cccc_dddd;
    let flags = OTHER_FLAGS | ARITHMETIC_FLAGS;
    assert_eq!(
        seeded(old, flags, SeedWidth::Qword, Some(seed)),
        (seed, OTHER_FLAGS | CF)
    );
}

#[test]
fn a_32_bit_seed_clears_the_upper_half() {
    let got = seeded(u64::MAX, 0, SeedWidth::Dword, Some(0xaaaa_bbbb_cccc_dddd));
    assert_eq!(got, (0xcccc_dddd, CF));
}

#[test]
fn a_16_bit_seed_keeps_the_upper_48_bits() {
    let got = seeded(
        0x1111_2222_3333_4444,
        0,
        SeedWidth::Word,
        Some(0xaaaa_bbbb_cccc_dddd),
    );
    assert_eq!(got, (0x1111_2222_3333_dddd, CF));
}

#[test]
fn without_a_seed_the_destination_is_zero_and_every_flag_clear() {
    let old = 0x1111_2222_3333_4444;
    let flags = OTHER_FLAGS | ARITHMETIC_FLAGS;
    assert_eq!(seeded(old, flags, SeedWidth::Qword, None), (0, OTHER_FLAGS));
    assert_eq!(seeded(old, flags, SeedWidth::Dword, None), (0, OTHER_FLAGS));
    assert_eq!(
        seeded(old, flags, SeedWidth::Word, None),
        (0x1111_2222_3333_0000, OTHER_FLAGS)
    );
}

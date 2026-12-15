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

use iced_x86::{Code, Register};

use super::*;

/// RAX, RBX, RSP, RSI, RDI and R8 hold distinct values; the rest are 0.
fn registers() -> Registers {
    let mut r = Registers {
        rip: 0x1000,
        ..Registers::default()
    };
    r.gpr[0] = 0x2000; // RAX
    r.gpr[3] = 0x1_0000_3000; // RBX
    r.gpr[4] = 0x7000; // RSP
    r.gpr[6] = 0x4000; // RSI
    r.gpr[7] = 0x5000; // RDI
    r.gpr[8] = 0x6000; // R8
    r
}

fn fault(address: u64, write: bool) -> FaultingAccess {
    FaultingAccess { address, write }
}

fn accesses_of(bytes: &[u8], fault: FaultingAccess) -> Vec<Access> {
    let r = registers();
    let instruction = decode(bytes, r.rip).expect("decodes");
    accesses(&instruction, &r, &mut analyzer(), fault)
        .as_slice()
        .to_vec()
}

#[test]
fn gpr_index_of_each_width() {
    assert_eq!(gpr_index(Register::RAX), Some(0));
    assert_eq!(gpr_index(Register::EAX), Some(0));
    assert_eq!(gpr_index(Register::AX), Some(0));
    assert_eq!(gpr_index(Register::AL), Some(0));
    assert_eq!(gpr_index(Register::R8D), Some(8));
    assert_eq!(gpr_index(Register::R15), Some(15));
    assert_eq!(gpr_index(Register::SPL), Some(4));
}

#[test]
fn gpr_index_refuses_high_bytes_and_other_registers() {
    for register in [Register::AH, Register::CH, Register::DH, Register::BH] {
        assert_eq!(gpr_index(register), None, "{register:?}");
    }
    assert_eq!(gpr_index(Register::XMM0), None);
    assert_eq!(gpr_index(Register::RIP), None);
    assert_eq!(gpr_index(Register::ES), None);
    assert_eq!(gpr_index(Register::None), None);
}

#[test]
fn address_values_of_segments() {
    let r = registers();
    for segment in [Register::ES, Register::CS, Register::SS, Register::DS] {
        assert_eq!(r.address_value(segment), Some(0), "{segment:?}");
    }
    assert_eq!(r.address_value(Register::FS), None);
    assert_eq!(r.address_value(Register::GS), None);
}

#[test]
fn address_values_cut_to_the_register_width() {
    let mut r = registers();
    r.gpr[3] = 0x1122_3344_5566_7788;
    r.rip = 0xaaaa_bbbb_cccc_dddd;
    assert_eq!(r.address_value(Register::RBX), Some(0x1122_3344_5566_7788));
    assert_eq!(r.address_value(Register::EBX), Some(0x5566_7788));
    assert_eq!(r.address_value(Register::BX), Some(0x7788));
    assert_eq!(r.address_value(Register::BL), Some(0x88));
    assert_eq!(r.address_value(Register::RIP), Some(0xaaaa_bbbb_cccc_dddd));
    assert_eq!(r.address_value(Register::EIP), Some(0xcccc_dddd));
    assert_eq!(r.address_value(Register::XMM1), None);
}

#[test]
fn decodes_a_valid_instruction() {
    let instruction = decode(&[0x89, 0x48, 0x08, 0xcc], 0x1000).expect("decodes");
    assert_eq!(instruction.code(), Code::Mov_rm32_r32);
    assert_eq!(instruction.len(), 3);
    assert_eq!(instruction.ip(), 0x1000);
}

#[test]
fn refuses_invalid_and_cut_bytes() {
    assert_eq!(decode(&[], 0), None);
    // mov [rax+8], ecx without its displacement.
    assert_eq!(decode(&[0x89, 0x48], 0), None);
    // A LOCK prefix on a register move is #UD.
    assert_eq!(decode(&[0xf0, 0x89, 0xc8], 0), None);
}

#[test]
fn prepare_leaves_decoding_working() {
    prepare();
    assert!(decode(&[0x90], 0).is_some());
}

#[test]
fn a_store_writes_its_operand() {
    // mov [rax+8], ecx
    let got = accesses_of(&[0x89, 0x48, 0x08], fault(0x2008, true));
    assert_eq!(
        got,
        [
            Access {
                start: 0x2008,
                len: 4,
                write: true
            },
            Access {
                start: 0x2008,
                len: 1,
                write: true
            }
        ]
    );
}

#[test]
fn a_load_reads_its_operand() {
    // mov eax, [rbx]
    let got = accesses_of(&[0x8b, 0x03], fault(0x1_0000_3000, false));
    assert_eq!(
        got[0],
        Access {
            start: 0x1_0000_3000,
            len: 4,
            write: false
        }
    );
}

#[test]
fn a_conditional_load_reads_and_a_conditional_store_writes() {
    // cmove eax, [rbx]
    assert!(!accesses_of(&[0x0f, 0x44, 0x03], fault(0x1_0000_3000, false))[0].write);
    // cmpxchg [rbx], ecx
    assert!(accesses_of(&[0x0f, 0xb1, 0x0b], fault(0x1_0000_3000, false))[0].write);
}

#[test]
fn read_modify_write_counts_as_a_write() {
    // add [rbx], eax
    let got = accesses_of(&[0x01, 0x03], fault(0x1_0000_3000, false));
    assert_eq!(
        got[0],
        Access {
            start: 0x1_0000_3000,
            len: 4,
            write: true
        }
    );
}

#[test]
fn lea_touches_no_memory() {
    // lea rax, [rbx+16]
    let got = accesses_of(&[0x48, 0x8d, 0x43, 0x10], fault(0x9000, false));
    assert_eq!(
        got,
        [Access {
            start: 0x9000,
            len: 1,
            write: false
        }]
    );
}

#[test]
fn a_32_bit_address_uses_the_low_half() {
    // mov eax, [ebx]
    let got = accesses_of(&[0x67, 0x8b, 0x03], fault(0x3000, false));
    assert_eq!(got[0].start, 0x3000);
}

#[test]
fn a_rip_relative_operand() {
    // mov eax, [rip+0x10], 6 bytes at 0x1000.
    let got = accesses_of(&[0x8b, 0x05, 0x10, 0, 0, 0], fault(0x1016, false));
    assert_eq!(
        got[0],
        Access {
            start: 0x1016,
            len: 4,
            write: false
        }
    );
}

#[test]
fn string_moves_read_one_side_and_write_the_other() {
    // movsq
    let got = accesses_of(&[0x48, 0xa5], fault(0x4000, false));
    assert!(got.contains(&Access {
        start: 0x4000,
        len: 8,
        write: false
    }));
    assert!(got.contains(&Access {
        start: 0x5000,
        len: 8,
        write: true
    }));
}

#[test]
fn a_push_writes_below_the_stack_pointer() {
    // push rax
    let got = accesses_of(&[0x50], fault(0x6ff8, true));
    assert_eq!(
        got[0],
        Access {
            start: 0x6ff8,
            len: 8,
            write: true
        }
    );
}

#[test]
fn a_pop_reads_at_the_stack_pointer() {
    // pop rax
    let got = accesses_of(&[0x58], fault(0x7000, false));
    assert_eq!(
        got[0],
        Access {
            start: 0x7000,
            len: 8,
            write: false
        }
    );
}

#[test]
fn an_fs_operand_counts_only_where_it_faulted() {
    // mov eax, fs:[0]
    let got = accesses_of(
        &[0x64, 0x8b, 0x04, 0x25, 0, 0, 0, 0],
        fault(0x8_0000, false),
    );
    assert_eq!(
        got,
        [Access {
            start: 0x8_0000,
            len: 1,
            write: false
        }]
    );
}

#[test]
fn a_gather_counts_only_where_it_faulted() {
    // vpgatherdd xmm0, [rax+xmm1*4], xmm2
    let got = accesses_of(&[0xc4, 0xe2, 0x69, 0x90, 0x04, 0x88], fault(0x2004, false));
    assert_eq!(
        got,
        [Access {
            start: 0x2004,
            len: 1,
            write: false
        }]
    );
}

#[test]
fn accesses_drop_empty_ranges_and_stop_when_full() {
    let mut list = Accesses::default();
    list.push(Access {
        start: 1,
        len: 0,
        write: false,
    });
    assert!(list.as_slice().is_empty());
    for start in 0..6 {
        list.push(Access {
            start,
            len: 1,
            write: false,
        });
    }
    assert_eq!(list.as_slice().len(), MAX_ACCESSES);
    assert_eq!(
        list.as_slice()[MAX_ACCESSES - 1].start,
        MAX_ACCESSES as u64 - 1
    );
}

#[test]
fn pushed_flags_of_pushf() {
    let r = registers();
    let pushfq = decode(&[0x9c], 0).expect("decodes");
    let pushfw = decode(&[0x66, 0x9c], 0).expect("decodes");
    let push = decode(&[0x50], 0).expect("decodes");
    assert_eq!(pushed_flags(&pushfq, &r), Some(0x6ff8));
    assert_eq!(pushed_flags(&pushfw, &r), Some(0x6ffe));
    assert_eq!(pushed_flags(&push, &r), None);
}

#[test]
fn eip_is_no_general_purpose_register() {
    assert_eq!(gpr_index(Register::EIP), None);
}

#[test]
fn operand_usage_fills_no_lists() {
    let r = registers();
    let instruction = decode(&[0x89, 0x48, 0x08], r.rip).expect("decodes");
    let mut factory = analyzer();
    let usage = operand_usage(&mut factory, &instruction);
    assert!(usage.used_memory().is_empty());
    assert!(usage.used_registers().is_empty());
    assert_eq!(usage.op_access(0), OpAccess::Write);
}

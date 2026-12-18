//! What to do with an illegal-instruction or page fault Rosetta raises.

use iced_x86::{Code, Register};

use crate::insn::{self, Registers};
use crate::memory::is_canonical;

#[cfg(test)]
mod tests;

/// The exception numbers Wine reads from the thread state's `__trapno`.
pub mod trap {
    /// #DB, a debug exception: Wine reports a single step or a breakpoint
    /// hit as `EXCEPTION_SINGLE_STEP`.
    pub const DEBUG: u32 = 1;
    /// #SS, a stack fault.
    pub const STACK: u32 = 12;
    /// #GP, a general-protection fault: Wine reports an access violation at
    /// address -1.
    pub const GENERAL: u32 = 13;
    /// #PF, a page fault: Wine reports an access violation at the address.
    pub const PAGE: u32 = 14;
}

/// The page-fault error code of a user-mode read of a page that is not
/// present: only U/S (bit 2) set (SDM p3298).
const PAGE_FAULT_USER_READ: u32 = 4;

/// A fault real hardware raises for an instruction Rosetta rejects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// #PF reading `address`.
    Page { address: u64 },
    /// #GP for a non-canonical address.
    General,
    /// #SS for a non-canonical address through RSP or RBP.
    Stack,
}

/// The values a fault puts in the thread state Wine reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrapState {
    /// `__trapno`.
    pub number: u32,
    /// `__err`.
    pub error: u32,
    /// `__faultvaddr` and `si_addr`.
    pub address: u64,
}

impl Fault {
    /// The thread state that reports this fault to Wine as a SIGSEGV.
    /// `operand` is the address the instruction named, which Wine does not
    /// read for #GP and #SS but a debugger may.
    #[must_use]
    pub fn trap_state(self, operand: u64) -> TrapState {
        match self {
            Self::Page { address } => TrapState {
                number: trap::PAGE,
                error: PAGE_FAULT_USER_READ,
                address,
            },
            Self::General => TrapState {
                number: trap::GENERAL,
                error: 0,
                address: operand,
            },
            Self::Stack => TrapState {
                number: trap::STACK,
                error: 0,
                address: operand,
            },
        }
    }
}

/// What to do with an illegal-instruction fault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Illegal {
    /// Not one this library runs: Wine reports it as before.
    NotOurs,
    /// Continue after the instruction, `len` bytes on.
    Skip { len: u64 },
    /// Write the processor number to general-purpose register `register`
    /// (all 64 bits) and continue `len` bytes on.
    ProcessorNumber { register: usize, len: u64 },
    /// Report `fault` for the operand at `operand` instead.
    Raise { fault: Fault, operand: u64 },
    /// Put a seed from the system's random source in general-purpose
    /// register `register`, `width` of it, and continue `len` bytes on:
    /// [`seeded`] gives the register and RFLAGS.
    Seed {
        register: usize,
        width: SeedWidth,
        len: u64,
    },
}

/// The destination width of RDSEED.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeedWidth {
    /// 16 bits: the register's upper 48 bits stay.
    Word,
    /// 32 bits: the register's upper half is cleared, as for every 32-bit
    /// write in 64-bit mode.
    Dword,
    /// All 64 bits.
    Qword,
}

/// RFLAGS' carry flag, which says RDSEED's value is valid.
const CARRY: u64 = 1;

/// The RFLAGS bits RDSEED writes: CF (bit 0), PF (bit 2), AF (bit 4), ZF
/// (bit 6), SF (bit 7) and OF (bit 11).
const SEED_FLAGS: u64 = 0x08d5;

/// The bits of a 32-bit register.
const LOW_32: u64 = 0xffff_ffff;

/// The bits of a 16-bit register.
const LOW_16: u64 = 0xffff;

/// The register and RFLAGS after RDSEED (SDM p1845-1846), from the
/// register's value `old`, `rflags`, and `seed`, the system's random value,
/// or `None` when it gave none. With a seed the destination holds it and CF
/// is 1; without one the destination is 0 and CF is 0, which tells the
/// program to try again. OF, SF, ZF, AF and PF are 0 either way.
#[must_use]
pub fn seeded(old: u64, rflags: u64, width: SeedWidth, seed: Option<u64>) -> (u64, u64) {
    let value = seed.unwrap_or(0);
    let register = match width {
        SeedWidth::Word => old & !LOW_16 | value & LOW_16,
        SeedWidth::Dword => value & LOW_32,
        SeedWidth::Qword => value,
    };
    let carry = if seed.is_some() { CARRY } else { 0 };
    (register, rflags & !SEED_FLAGS | carry)
}

/// Decides what to do with the illegal-instruction fault Rosetta raised at
/// `registers.rip`, whose code is `bytes`. `readable` says whether the byte
/// at an address can be read.
///
/// - CLWB (SDM p858-859) writes a cache line back; here it does nothing, but
///   first faults as a byte read of its operand would: #GP or #SS for a
///   non-canonical address, #PF for one that cannot be read. With an FS or
///   GS operand, whose base the thread state does not hold, it only skips.
/// - CLDEMOTE (SDM p846-847) is a hint that raises nothing in 64-bit mode
///   but #UD for a LOCK prefix, which does not decode: skip it.
/// - RDPID (SDM p1837) reads the processor number into a 64-bit
///   register, the number Wine's `NtGetCurrentProcessorNumber` gives.
/// - RDSEED (SDM p1845-1846) reads a random value into a 16-, 32- or 64-bit
///   register: see [`seeded`].
/// - SERIALIZE (SDM p1911) waits for earlier instructions and stores to
///   finish. The trip through the signal handler already does, so it is
///   skipped. Its forms with an F2 or F3 prefix are other instructions.
#[must_use]
pub fn on_illegal(
    bytes: &[u8],
    registers: &Registers,
    readable: impl FnOnce(u64) -> bool,
) -> Illegal {
    let Some(instruction) = insn::decode(bytes, registers.rip) else {
        return Illegal::NotOurs;
    };
    let len = instruction.len() as u64;
    match instruction.code() {
        Code::Cldemote_m8 | Code::Serialize => Illegal::Skip { len },
        Code::Rdseed_r16 | Code::Rdseed_r32 | Code::Rdseed_r64 => {
            let width = match instruction.code() {
                Code::Rdseed_r16 => SeedWidth::Word,
                Code::Rdseed_r32 => SeedWidth::Dword,
                _ => SeedWidth::Qword,
            };
            match insn::gpr_index(instruction.op0_register()) {
                Some(register) => Illegal::Seed {
                    register,
                    width,
                    len,
                },
                None => Illegal::NotOurs,
            }
        }
        Code::Rdpid_r64 => match insn::gpr_index(instruction.op0_register()) {
            Some(register) => Illegal::ProcessorNumber { register, len },
            None => Illegal::NotOurs,
        },
        Code::Clwb_m8 => {
            let Some(operand) = instruction
                .virtual_address(0, 0, |register, _, _| registers.address_value(register))
            else {
                return Illegal::Skip { len };
            };
            if !is_canonical(operand) {
                let fault = if instruction.memory_segment() == Register::SS {
                    Fault::Stack
                } else {
                    Fault::General
                };
                return Illegal::Raise { fault, operand };
            }
            if !readable(operand) {
                return Illegal::Raise {
                    fault: Fault::Page { address: operand },
                    operand,
                };
            }
            Illegal::Skip { len }
        }
        _ => Illegal::NotOurs,
    }
}

/// The exception number Wine should see for a SIGSEGV Rosetta raised with
/// `number` for `address`, if it differs. Rosetta reports an access to a
/// non-canonical address as a page fault; hardware raises #GP (SDM
/// p3467-3468), which Windows reports as an access violation at -1. A stack
/// fault (#SS) Rosetta already reports as such.
#[must_use]
pub fn corrected_trap(number: u32, address: u64) -> Option<u32> {
    (number == trap::PAGE && !is_canonical(address)).then_some(trap::GENERAL)
}

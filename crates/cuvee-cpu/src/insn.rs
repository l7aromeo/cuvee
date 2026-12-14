//! Decoding the instruction at a faulting address, and the memory it touches.

use std::cmp::Ordering;

use iced_x86::{
    Code, Decoder, DecoderOptions, Instruction, InstructionInfo, InstructionInfoFactory,
    InstructionInfoOptions, OpAccess, OpKind, Register,
};

#[cfg(test)]
mod tests;

/// The longest instruction the processor accepts; a longer one is #UD
/// (SDM p636).
pub const MAX_INSTRUCTION_LEN: usize = 15;

/// Windows programs under CrossOver run in 64-bit mode.
const BITNESS: u32 = 64;

/// The number of general-purpose registers in 64-bit mode.
pub const GPR_COUNT: usize = 16;

/// The integer registers of a stopped thread, in the order the instruction
/// encoding numbers them: RAX, RCX, RDX, RBX, RSP, RBP, RSI, RDI, R8 to R15.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Registers {
    /// RAX to R15 by encoding number.
    pub gpr: [u64; GPR_COUNT],
    /// The address of the instruction.
    pub rip: u64,
}

impl Registers {
    /// The value an address calculation reads for `register`: a
    /// general-purpose register (of any width, cut to that width), or 0 for
    /// the ES, CS, SS and DS bases, which 64-bit mode treats as 0 (SDM p3241).
    /// FS and GS have bases the thread state does not hold, and vector
    /// registers are not here, so those give `None`.
    #[must_use]
    pub fn address_value(&self, register: Register) -> Option<u64> {
        match register {
            Register::ES | Register::CS | Register::SS | Register::DS => Some(0),
            Register::RIP => Some(self.rip),
            Register::EIP => Some(self.rip & u64::from(u32::MAX)),
            _ => {
                let index = gpr_index(register)?;
                let value = self.gpr[index];
                Some(match register.size() {
                    8 => value,
                    4 => value & u64::from(u32::MAX),
                    2 => value & u64::from(u16::MAX),
                    _ => value & u64::from(u8::MAX),
                })
            }
        }
    }
}

/// The encoding number of a general-purpose register of any width, or
/// `None` for another register and for AH, CH, DH and BH, which are not the
/// low byte of their register.
#[must_use]
pub fn gpr_index(register: Register) -> Option<usize> {
    if matches!(
        register,
        Register::AH | Register::CH | Register::DH | Register::BH
    ) {
        return None;
    }
    let full = register.full_register() as usize;
    let first = Register::RAX as usize;
    (first..=Register::R15 as usize)
        .contains(&full)
        .then(|| full - first)
}

/// Decodes one 64-bit instruction from `bytes`, the code at `rip`. `None`
/// when the bytes are no valid instruction or stop before its end.
#[must_use]
pub fn decode(bytes: &[u8], rip: u64) -> Option<Instruction> {
    let mut decoder = Decoder::try_with_ip(BITNESS, bytes, rip, DecoderOptions::NONE).ok()?;
    let instruction = decoder.decode();
    (!instruction.is_invalid()).then_some(instruction)
}

/// Builds the decoder's tables, which it otherwise builds on first use with
/// an allocation; a signal handler must find them built.
pub fn prepare() {
    /// NOP, the shortest instruction.
    const NOP: [u8; 1] = [0x90];
    let _ = decode(&NOP, 0);
}

/// One byte range an instruction reads or writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Access {
    /// The first byte.
    pub start: u64,
    /// The number of bytes.
    pub len: u64,
    /// Whether the instruction may write the range, not only read it.
    pub write: bool,
}

/// The most ranges [`Accesses`] holds: two explicit memory operands (MOVS
/// and CMPS have two), one stack access, and the faulting byte.
const MAX_ACCESSES: usize = 4;

/// The memory ranges one instruction touches, in a fixed array so a signal
/// handler can build it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Accesses {
    items: [Access; MAX_ACCESSES],
    len: usize,
}

impl Accesses {
    /// The ranges.
    #[must_use]
    pub fn as_slice(&self) -> &[Access] {
        &self.items[..self.len]
    }

    /// Adds a range, unless it is empty or the array is full.
    pub fn push(&mut self, access: Access) {
        if access.len == 0 || self.len == MAX_ACCESSES {
            return;
        }
        self.items[self.len] = access;
        self.len += 1;
    }
}

/// What a fault says about the access that raised it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaultingAccess {
    /// The address the processor could not access.
    pub address: u64,
    /// Whether that access was a write.
    pub write: bool,
}

/// Reports the memory an instruction touches: its memory operands, the stack
/// slots a push, pop, call or return uses, and always the faulting byte, so
/// an access this cannot work out (an FS or GS operand, a gather, XSAVE's
/// area) still counts where it faulted.
///
/// `info` must have been made without operand usage lists, so filling it
/// never allocates: [`analyzer`] makes one.
#[must_use]
pub fn accesses(
    instruction: &Instruction,
    registers: &Registers,
    info: &mut InstructionInfoFactory,
    fault: FaultingAccess,
) -> Accesses {
    let mut out = Accesses::default();
    let usage = operand_usage(info, instruction);
    for operand in 0..instruction.op_count() {
        if !is_memory(instruction.op_kind(operand)) {
            continue;
        }
        let write = match usage.op_access(operand) {
            OpAccess::Read | OpAccess::CondRead => false,
            OpAccess::Write
            | OpAccess::CondWrite
            | OpAccess::ReadWrite
            | OpAccess::ReadCondWrite => true,
            OpAccess::None | OpAccess::NoMemAccess => continue,
        };
        if instruction.is_vsib() {
            continue;
        }
        let Some(start) = instruction.virtual_address(operand, 0, |register, _, _| {
            registers.address_value(register)
        }) else {
            continue;
        };
        let len = instruction.memory_size().size() as u64;
        out.push(Access { start, len, write });
    }
    if instruction.is_stack_instruction() {
        let rsp = registers.gpr[usize::from(RSP)];
        let increment = i64::from(instruction.stack_pointer_increment());
        let len = increment.unsigned_abs();
        match increment.cmp(&0) {
            Ordering::Less => out.push(Access {
                start: rsp.wrapping_sub(len),
                len,
                write: true,
            }),
            Ordering::Greater => out.push(Access {
                start: rsp,
                len,
                write: false,
            }),
            Ordering::Equal => {}
        }
    }
    out.push(Access {
        start: fault.address,
        len: 1,
        write: fault.write,
    });
    out
}

/// RSP's encoding number.
const RSP: u8 = 4;

/// Operand usage without the register and memory lists, which can grow.
const NO_USAGE_LISTS: u32 =
    InstructionInfoOptions::NO_MEMORY_USAGE | InstructionInfoOptions::NO_REGISTER_USAGE;

/// How the instruction uses each operand, without the lists that would
/// allocate.
fn operand_usage<'a>(
    info: &'a mut InstructionInfoFactory,
    instruction: &Instruction,
) -> &'a InstructionInfo {
    info.info_options(instruction, NO_USAGE_LISTS)
}

/// What [`accesses`] works out operand usage with.
pub type Analyzer = InstructionInfoFactory;

/// A new [`Analyzer`]. It allocates once, here, so make it outside a signal
/// handler.
#[must_use]
pub fn analyzer() -> Analyzer {
    InstructionInfoFactory::new()
}

/// Whether an operand of this kind is in memory.
fn is_memory(kind: OpKind) -> bool {
    matches!(
        kind,
        OpKind::Memory
            | OpKind::MemorySegSI
            | OpKind::MemorySegESI
            | OpKind::MemorySegRSI
            | OpKind::MemorySegDI
            | OpKind::MemorySegEDI
            | OpKind::MemorySegRDI
            | OpKind::MemoryESDI
            | OpKind::MemoryESEDI
            | OpKind::MemoryESRDI
    )
}

/// Where the instruction pushes RFLAGS, if it does: a single step through
/// it pushes the trap flag the step set, which the program must not see.
#[must_use]
pub fn pushed_flags(instruction: &Instruction, registers: &Registers) -> Option<u64> {
    let size = match instruction.code() {
        Code::Pushfq => 8,
        Code::Pushfw => 2,
        _ => return None,
    };
    Some(registers.gpr[usize::from(RSP)].wrapping_sub(size))
}

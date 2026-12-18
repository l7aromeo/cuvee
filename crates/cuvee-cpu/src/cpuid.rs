//! The features Cuvee adds to Rosetta's CPUID answers.
//!
//! Rosetta answers CPUID from tables in its runtime library and reads them
//! at every CPUID, so changing a table changes what every later CPUID in the
//! process sees. It keeps two tables of the same shape, one used by default
//! and one when it announces AVX; both are changed. Each holds leaves 0 to 7
//! and 0x8000_0000 to 0x8000_0008. Leaf 0xD, which says how XSAVE lays out
//! its area, is answered elsewhere and never touched: Wine sizes and
//! compacts its saved state from it.

#[cfg(test)]
mod tests;

/// One CPUID answer: EAX, EBX, ECX, EDX.
pub type Row = [u32; 4];

/// The bytes in one row.
const ROW_BYTES: usize = 16;

/// The rows in one table: leaves 0 to 7, then 0x8000_0000 to 0x8000_0008.
pub const ROWS: usize = 17;

/// The bytes in one table.
pub const TABLE_BYTES: usize = ROWS * ROW_BYTES;

/// The tables Rosetta keeps: the default one and the one announcing AVX.
/// Finding another number means a layout this was not written for.
pub const TABLE_COUNT: usize = 2;

/// The first extended leaf.
const EXTENDED: u32 = 0x8000_0000;

/// The basic leaves a table holds, 0 to 7.
const BASIC_LEAVES: u32 = 8;

/// The extended leaves a table holds, 0x8000_0000 to 0x8000_0008.
const EXTENDED_LEAVES: u32 = 9;

/// A table's row for `leaf`, if it holds that leaf.
#[must_use]
pub fn row_of(leaf: u32) -> Option<usize> {
    if leaf < BASIC_LEAVES {
        return Some(leaf as usize);
    }
    let extended = leaf.checked_sub(EXTENDED)?;
    (extended < EXTENDED_LEAVES).then_some((BASIC_LEAVES + extended) as usize)
}

/// The leaves a table must answer as CPUID does now for it to be taken as
/// one: the vendor and highest leaf, the cache descriptors, the highest
/// extended leaf, and the first two parts of the brand string.
pub const IDENTIFYING_LEAVES: [u32; 5] = [0, 2, EXTENDED, EXTENDED + 2, EXTENDED + 3];

/// Where in `region` a table starts, at a multiple of four bytes: every
/// place whose rows for [`IDENTIFYING_LEAVES`] equal `answers`, CPUID's
/// answers for those leaves, in that order. Returns at most
/// [`TABLE_COUNT`] + 1 places, enough to tell there are too many.
#[must_use]
pub fn find_tables(region: &[u8], answers: &[Row; IDENTIFYING_LEAVES.len()]) -> Found {
    let mut found = Found::default();
    let Some(last) = region.len().checked_sub(TABLE_BYTES) else {
        return found;
    };
    let matching = (0..=last).step_by(4).filter(|&start| {
        let table = &region[start..start + TABLE_BYTES];
        IDENTIFYING_LEAVES
            .iter()
            .zip(answers)
            .all(|(&leaf, answer)| row_of(leaf).is_some_and(|row| read_row(table, row) == *answer))
    });
    for start in matching.take(found.starts.len()) {
        found.starts[found.len] = start;
        found.len += 1;
    }
    found
}

/// The places [`find_tables`] found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Found {
    starts: [usize; TABLE_COUNT + 1],
    len: usize,
}

impl Found {
    /// The offsets found.
    #[must_use]
    pub fn as_slice(&self) -> &[usize] {
        &self.starts[..self.len]
    }
}

/// Reads row `row` of a table's bytes.
fn read_row(table: &[u8], row: usize) -> Row {
    let mut out = [0; 4];
    for (register, value) in out.iter_mut().enumerate() {
        let at = row * ROW_BYTES + register * 4;
        let mut bytes = [0; 4];
        bytes.copy_from_slice(&table[at..at + 4]);
        *value = u32::from_le_bytes(bytes);
    }
    out
}

/// Writes row `row` of a table's bytes.
fn write_row(table: &mut [u8], row: usize, value: Row) {
    for (register, value) in value.iter().enumerate() {
        let at = row * ROW_BYTES + register * 4;
        table[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
}

/// A feature bit Cuvee announces.
struct Feature {
    /// The table row of its leaf.
    row: usize,
    /// 0 to 3 for EAX to EDX.
    register: usize,
    bit: u32,
}

/// EBX.
const EBX: usize = 1;
/// ECX.
const ECX: usize = 2;

/// The features announced. CLFLUSHOPT and PREFETCHW Rosetta already runs;
/// CLWB and RDPID the shim runs. Leaf 7 EBX and ECX are SDM p467-468; leaf
/// 0x8000_0001 ECX is SDM p528.
///
/// Some stay unannounced (leaf 7, SDM p467-469):
/// - RDSEED (EBX bit 18) and SERIALIZE (EDX bit 14), which the shim runs.
///   No program is known to need the bits, and a program told of them may
///   use them where it would otherwise take a path that never traps: RDRAND,
///   which Rosetta runs, or CPUID as a barrier. Announcing them would also
///   change the CPU a program sees for everyone who has the switch on.
/// - ERMS and FSRM (EBX bit 9, EDX bit 4), which say REP MOVSB is the fast
///   way to copy: Rosetta runs REP MOVSB about one byte at a time, 1.3 to 16
///   times slower than a 16-byte SSE2 loop from 16 bytes to 16 MiB, and REP
///   STOSB 2 to 16 times slower than an SSE2 fill.
const FEATURES: [Feature; 4] = [
    // CLFLUSHOPT, leaf 7.
    Feature {
        row: 7,
        register: EBX,
        bit: 23,
    },
    // CLWB, leaf 7.
    Feature {
        row: 7,
        register: EBX,
        bit: 24,
    },
    // RDPID, leaf 7.
    Feature {
        row: 7,
        register: ECX,
        bit: 22,
    },
    // PREFETCHW, leaf 0x8000_0001.
    Feature {
        row: 9,
        register: ECX,
        bit: 8,
    },
];

/// Why a table was left as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// The bytes are not one table long.
    #[error("the table is {0} bytes, not {TABLE_BYTES}")]
    Size(usize),
    /// Leaf 0 says the highest basic leaf is below 7.
    #[error("the highest basic leaf is {0:#x}, below 7")]
    NoLeaf7(u32),
    /// Leaf 0x8000_0000 says the highest extended leaf is below
    /// 0x8000_0001.
    #[error("the highest extended leaf is {0:#x}, below 0x80000001")]
    NoExtendedLeaf1(u32),
}

/// Sets the announced features' bits in one table's bytes. Bits already set
/// stay set, so announcing twice changes nothing more. Refuses a table whose
/// highest leaves do not reach leaf 7 and leaf 0x8000_0001, where a program
/// would not look.
///
/// # Errors
///
/// [`Refusal`] says why the table was left unchanged.
pub fn announce(table: &mut [u8]) -> Result<(), Refusal> {
    if table.len() != TABLE_BYTES {
        return Err(Refusal::Size(table.len()));
    }
    let highest = read_row(table, 0)[0];
    if highest < 7 {
        return Err(Refusal::NoLeaf7(highest));
    }
    let extended = BASIC_LEAVES as usize;
    let highest_extended = read_row(table, extended)[0];
    if highest_extended < EXTENDED + 1 {
        return Err(Refusal::NoExtendedLeaf1(highest_extended));
    }
    for feature in &FEATURES {
        let mut value = read_row(table, feature.row);
        value[feature.register] |= 1 << feature.bit;
        write_row(table, feature.row, value);
    }
    Ok(())
}

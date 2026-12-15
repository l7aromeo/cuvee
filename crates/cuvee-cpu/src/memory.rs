//! Addresses, pages and protections as a translated process sees them.

#[cfg(test)]
mod tests;

/// The page size a process under Rosetta sees, and the unit it honours
/// protections in, though the kernel's pages are 16 KiB.
pub const PAGE_SIZE: u64 = 0x1000;

/// Bits of a linear address the processor implements with four-level paging;
/// the bits above copy bit 47 in a canonical address (SDM p3467-3468).
const IMPLEMENTED_BITS: u32 = 48;

/// Whether `address` is canonical: bits 63 to 48 all equal bit 47.
#[must_use]
pub fn is_canonical(address: u64) -> bool {
    let unused = u64::BITS - IMPLEMENTED_BITS;
    // An arithmetic shift copies bit 47 back into the unused bits.
    (((address << unused) as i64) >> unused) as u64 == address
}

/// The start of the page holding `address`.
#[must_use]
pub fn page_of(address: u64) -> u64 {
    address & !(PAGE_SIZE - 1)
}

/// Whether the byte ranges `[a, a + a_len)` and `[b, b + b_len)` share a
/// byte. An empty range shares none, and a range may end at the top of the
/// address space.
#[must_use]
pub fn overlaps(a: u64, a_len: u64, b: u64, b_len: u64) -> bool {
    if a_len == 0 || b_len == 0 {
        return false;
    }
    let a_last = a.saturating_add(a_len - 1);
    let b_last = b.saturating_add(b_len - 1);
    a <= b_last && b <= a_last
}

/// Page protection bits, the same values for `mprotect` and the Mach VM
/// calls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Protection(pub u32);

impl Protection {
    /// No access.
    pub const NONE: Self = Self(0);
    /// `PROT_READ` and `VM_PROT_READ`.
    pub const READ: Self = Self(1);
    /// `PROT_WRITE` and `VM_PROT_WRITE`.
    pub const WRITE: Self = Self(2);
    /// `PROT_EXEC` and `VM_PROT_EXECUTE`.
    pub const EXECUTE: Self = Self(4);
    /// Every access.
    pub const ALL: Self = Self::READ.with(Self::WRITE).with(Self::EXECUTE);

    /// Both sets of bits.
    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// These bits without `other`'s.
    #[must_use]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// Whether no bit is set.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 & Self::ALL.0 == 0
    }
}

//! Finding a function's entry in Wine's system-call table.
//!
//! Wine's `ntdll.so` exports `KeServiceDescriptorTable`, whose first word
//! points at the table of system-call functions Windows code reaches. An
//! entry is the function itself, or a short thunk that zero-extends a
//! one-byte argument and jumps to it. The shim replaces an entry to see the
//! call; it finds the entry by what it points at, never by number.

#[cfg(test)]
mod tests;

/// `movzx esi, sil; jmp rel32`: a thunk for a function whose second
/// argument is a BOOLEAN, as `NtContinue`'s is.
const THUNK_PREFIX: [u8; 5] = [0x40, 0x0f, 0xb6, 0xf6, 0xe9];

/// The bytes of a thunk: the prefix and a 32-bit displacement.
pub const THUNK_LEN: usize = THUNK_PREFIX.len() + 4;

/// Where the thunk at `at`, whose code is `code`, jumps; `None` when the
/// code is no such thunk.
#[must_use]
pub fn thunk_target(at: u64, code: &[u8; THUNK_LEN]) -> Option<u64> {
    if code[..THUNK_PREFIX.len()] != THUNK_PREFIX {
        return None;
    }
    let mut displacement = [0; 4];
    displacement.copy_from_slice(&code[THUNK_PREFIX.len()..]);
    let displacement = i64::from(i32::from_le_bytes(displacement));
    Some(
        at.wrapping_add(THUNK_LEN as u64)
            .wrapping_add_signed(displacement),
    )
}

/// The one entry of `entries` that reaches `function`, directly or through
/// a thunk; `code` reads the bytes at an entry. `None` when no entry or more
/// than one does: a layout this was not written for.
#[must_use]
pub fn entry_of(
    entries: &[u64],
    function: u64,
    code: impl Fn(u64) -> Option<[u8; THUNK_LEN]>,
) -> Option<usize> {
    let mut found = None;
    for (index, &entry) in entries.iter().enumerate() {
        let reaches = entry == function
            || code(entry).and_then(|bytes| thunk_target(entry, &bytes)) == Some(function);
        if reaches {
            if found.is_some() {
                return None;
            }
            found = Some(index);
        }
    }
    found
}

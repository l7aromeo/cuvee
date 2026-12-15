use super::*;

/// A thunk at `at` jumping to `target`.
fn thunk(at: u64, target: u64) -> [u8; THUNK_LEN] {
    let mut code = [0; THUNK_LEN];
    code[..5].copy_from_slice(&THUNK_PREFIX);
    let displacement = target.wrapping_sub(at + THUNK_LEN as u64) as i64 as i32;
    code[5..].copy_from_slice(&displacement.to_le_bytes());
    code
}

#[test]
fn a_thunk_forward_and_back() {
    assert_eq!(
        thunk_target(0x1000, &thunk(0x1000, 0x2_0000)),
        Some(0x2_0000)
    );
    assert_eq!(
        thunk_target(0x2_0000, &thunk(0x2_0000, 0x1000)),
        Some(0x1000)
    );
}

#[test]
fn other_code_is_no_thunk() {
    let mut code = thunk(0x1000, 0x2000);
    code[4] = 0xe8;
    assert_eq!(thunk_target(0x1000, &code), None);
    code = thunk(0x1000, 0x2000);
    code[0] = 0x48;
    assert_eq!(thunk_target(0x1000, &code), None);
}

/// Entries 0x100, 0x200 (a thunk to 0x5000) and 0x300.
fn code_at(entry: u64) -> Option<[u8; THUNK_LEN]> {
    match entry {
        0x200 => Some(thunk(0x200, 0x5000)),
        0x400 => None,
        _ => Some([0x90; THUNK_LEN]),
    }
}

#[test]
fn finds_a_direct_entry() {
    assert_eq!(entry_of(&[0x100, 0x200, 0x300], 0x300, code_at), Some(2));
}

#[test]
fn finds_an_entry_through_its_thunk() {
    assert_eq!(entry_of(&[0x100, 0x200, 0x300], 0x5000, code_at), Some(1));
}

#[test]
fn finds_nothing_for_another_function() {
    assert_eq!(entry_of(&[0x100, 0x200, 0x400], 0x6000, code_at), None);
}

#[test]
fn refuses_two_entries() {
    assert_eq!(entry_of(&[0x300, 0x100, 0x300], 0x300, code_at), None);
    assert_eq!(entry_of(&[0x200, 0x5000], 0x5000, code_at), None);
}

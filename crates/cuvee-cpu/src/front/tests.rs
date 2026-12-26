use super::*;

/// 64 digits that use every one, and the bytes they write.
const DIGITS: &[u8] = b"0123456789abcdeffedcba98765432100123456789abcdeffedcba9876543210";
const BYTES: [u8; DIGEST_LEN] = [
    0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0xfe, 0xdc, 0xba, 0x98, 0x76, 0x54, 0x32, 0x10,
    0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0xfe, 0xdc, 0xba, 0x98, 0x76, 0x54, 0x32, 0x10,
];

#[test]
fn a_digest_is_64_lowercase_hexadecimal_digits() {
    let digest = Digest::parse(DIGITS).expect("64 digits");
    assert!(digest.is(&BYTES));
}

#[test]
fn a_digest_is_only_itself() {
    let digest = Digest::parse(DIGITS).expect("64 digits");
    for at in [0, DIGEST_LEN - 1] {
        let mut other = BYTES;
        other[at] ^= 1;
        assert!(!digest.is(&other), "byte {at}");
    }
}

#[test]
fn anything_else_is_no_digest() {
    let with = |at: usize, digit: u8| {
        let mut digits = DIGITS.to_vec();
        digits[at] = digit;
        digits
    };
    for digits in [
        Vec::new(),
        DIGITS[..62].to_vec(),
        DIGITS[..63].to_vec(),
        [DIGITS, b"0"].concat(),
        [DIGITS, b"00"].concat(),
        with(0, b'A'),
        with(1, b'g'),
        with(62, b'`'),
        with(63, b'/'),
        with(63, b':'),
        with(63, b' '),
    ] {
        assert_eq!(Digest::parse(&digits), None, "{}", digits.escape_ascii());
    }
}

#[test]
fn only_apples_two_files_are_answered() {
    let d3dmetal = c"/System/Library/Frameworks/D3DMetal.framework/Versions/A/D3DMetal";
    assert_eq!(
        Asker::named(c"@rpath/libd3dshared.dylib"),
        Some(Asker::Shared)
    );
    assert_eq!(Asker::named(d3dmetal), Some(Asker::D3dMetal));
    for other in [
        c"",
        c"@loader_path/cuvee-d3dmetal.dylib",
        c"/usr/lib/libSystem.B.dylib",
        c"@rpath/D3DMetal.framework/D3DMetal",
        c"@rpath/libd3dshared.dylib.old",
    ] {
        assert_eq!(Asker::named(other), None, "{other:?}");
    }
}

#[test]
fn each_file_is_answered_for_its_own_variable_alone() {
    let path = c"D3DMETAL_FRAMEWORK_PATH";
    let overlap = c"MPL_ALLOW_ENCODERS_OVERLAP";
    assert!(Asker::Shared.answers(path, false));
    assert!(!Asker::Shared.answers(overlap, false));
    assert!(Asker::D3dMetal.answers(overlap, false));
    assert!(!Asker::D3dMetal.answers(path, false));
    assert!(!Asker::D3dMetal.answers(c"MPL_ENABLE_ASYNC_ENCODE", false));
}

#[test]
fn a_value_the_user_set_counts() {
    for asker in [Asker::Shared, Asker::D3dMetal] {
        assert!(!asker.answers(asker.variable(), true), "{asker:?}");
    }
}

#[test]
fn d3dmetal_is_answered_only_behind_cuvees_library() {
    assert!(Asker::Shared.is_answered(false));
    assert!(Asker::D3dMetal.is_answered(true));
    assert!(!Asker::D3dMetal.is_answered(false));
}

#[test]
fn a_pointer_is_found_only_where_it_is_the_only_one() {
    let find = |functions: &[usize]| only_pointer((0x10..).step_by(8).zip(functions.to_vec()), 8);
    assert_eq!(find(&[7, 8, 9]), Some(0x18));
    assert_eq!(find(&[8]), Some(0x10));
    for functions in [&[][..], &[7, 9], &[8, 8], &[8, 7, 8]] {
        assert_eq!(find(functions), None, "{functions:?}");
    }
}

use super::*;

/// CPUID's answers for the identifying leaves, made up.
const ANSWERS: [Row; 5] = [
    [7, 0x756e_6547, 0x6c65_746e, 0x4965_6e69],
    [0x00ff_ff01, 0x00ff_ffff, 0x00ff_ffff, 0x00ff_ffff],
    [0x8000_0008, 0, 0, 0],
    [1, 2, 3, 4],
    [5, 6, 7, 8],
];

/// A table with the identifying rows and every other row 0.
fn table() -> Vec<u8> {
    let mut t = vec![0; TABLE_BYTES];
    for (leaf, answer) in IDENTIFYING_LEAVES.iter().zip(ANSWERS) {
        write_row(&mut t, row_of(*leaf).expect("held"), answer);
    }
    t
}

/// `filler` bytes of 0xaa, then each table at the given offsets.
fn region(len: usize, at: &[usize]) -> Vec<u8> {
    let mut r = vec![0xaa; len];
    for &start in at {
        r[start..start + TABLE_BYTES].copy_from_slice(&table());
    }
    r
}

#[test]
fn rows_of_held_leaves() {
    assert_eq!(row_of(0), Some(0));
    assert_eq!(row_of(7), Some(7));
    assert_eq!(row_of(0x8000_0000), Some(8));
    assert_eq!(row_of(0x8000_0001), Some(9));
    assert_eq!(row_of(0x8000_0008), Some(16));
}

#[test]
fn no_rows_for_other_leaves() {
    assert_eq!(row_of(8), None);
    assert_eq!(row_of(0xd), None);
    assert_eq!(row_of(0x7fff_ffff), None);
    assert_eq!(row_of(0x8000_0009), None);
}

#[test]
fn finds_both_tables() {
    let r = region(1024, &[4, 400]);
    assert_eq!(find_tables(&r, &ANSWERS).as_slice(), [4, 400]);
}

#[test]
fn finds_a_table_ending_the_region() {
    let r = region(TABLE_BYTES + 8, &[8]);
    assert_eq!(find_tables(&r, &ANSWERS).as_slice(), [8]);
}

#[test]
fn finds_nothing_in_a_short_region() {
    let r = region(TABLE_BYTES, &[0]);
    assert_eq!(
        find_tables(&r[..TABLE_BYTES - 1], &ANSWERS).as_slice(),
        [] as [usize; 0]
    );
}

#[test]
fn looks_only_at_four_byte_steps() {
    let r = region(1024, &[2]);
    assert_eq!(find_tables(&r, &ANSWERS).as_slice(), [] as [usize; 0]);
}

#[test]
fn every_identifying_row_must_match() {
    for leaf in IDENTIFYING_LEAVES {
        let mut r = region(1024, &[4]);
        let row = row_of(leaf).expect("held");
        r[4 + row * ROW_BYTES] ^= 1;
        assert_eq!(
            find_tables(&r, &ANSWERS).as_slice(),
            [] as [usize; 0],
            "leaf {leaf:#x}"
        );
    }
}

#[test]
fn stops_once_there_are_too_many() {
    let r = region(2048, &[0, 400, 800, 1200]);
    assert_eq!(find_tables(&r, &ANSWERS).as_slice(), [0, 400, 800]);
}

#[test]
fn announces_the_four_features() {
    let mut t = table();
    let before = t.clone();
    announce(&mut t).expect("announced");
    assert_eq!(read_row(&t, 7), [0, 1 << 23 | 1 << 24, 1 << 22, 0]);
    assert_eq!(read_row(&t, 9), [0, 0, 1 << 8, 0]);
    for row in (0..ROWS).filter(|r| ![7, 9].contains(r)) {
        assert_eq!(read_row(&t, row), read_row(&before, row), "row {row}");
    }
}

#[test]
fn announcing_keeps_other_bits_and_is_idempotent() {
    let mut t = table();
    write_row(&mut t, 7, [0, 0x128, 1, 2]);
    write_row(&mut t, 9, [3, 4, 0x21, 0x2810_0800]);
    announce(&mut t).expect("announced");
    let once = t.clone();
    announce(&mut t).expect("announced");
    assert_eq!(t, once);
    assert_eq!(
        read_row(&t, 7),
        [0, 0x128 | 1 << 23 | 1 << 24, 1 | 1 << 22, 2]
    );
    assert_eq!(read_row(&t, 9), [3, 4, 0x21 | 1 << 8, 0x2810_0800]);
}

/// RDSEED and SERIALIZE run through the shim, but a program told of them
/// may use them in place of RDRAND or CPUID, which never trap. Under Rosetta
/// REP MOVSB is slower than a 16-byte SSE2 loop at every size, so a program
/// told of ERMS or FSRM would pick the slower copy.
#[test]
fn rdseed_serialize_erms_and_fsrm_stay_unannounced() {
    let mut t = table();
    announce(&mut t).expect("announced");
    let leaf7 = read_row(&t, 7);
    assert_eq!(leaf7[1] & 1 << 18, 0, "RDSEED");
    assert_eq!(leaf7[3] & 1 << 14, 0, "SERIALIZE");
    assert_eq!(leaf7[1] & 1 << 9, 0, "ERMS");
    assert_eq!(leaf7[3] & 1 << 4, 0, "FSRM");
}

#[test]
fn refuses_a_table_of_another_size() {
    let mut t = table();
    t.push(0);
    assert_eq!(announce(&mut t), Err(Refusal::Size(TABLE_BYTES + 1)));
}

#[test]
fn refuses_a_table_without_leaf_7() {
    let mut t = table();
    write_row(&mut t, 0, [6, 0, 0, 0]);
    let before = t.clone();
    assert_eq!(announce(&mut t), Err(Refusal::NoLeaf7(6)));
    assert_eq!(t, before);
}

#[test]
fn refuses_a_table_without_extended_leaf_1() {
    let mut t = table();
    write_row(&mut t, 8, [0x8000_0000, 0, 0, 0]);
    let before = t.clone();
    assert_eq!(announce(&mut t), Err(Refusal::NoExtendedLeaf1(0x8000_0000)));
    assert_eq!(t, before);
}

#[test]
fn accepts_the_lowest_highest_leaves() {
    let mut t = table();
    write_row(&mut t, 0, [7, 0, 0, 0]);
    write_row(&mut t, 8, [0x8000_0001, 0, 0, 0]);
    assert_eq!(announce(&mut t), Ok(()));
}

#[test]
fn refusals_say_why() {
    assert_eq!(
        Refusal::Size(3).to_string(),
        "the table is 3 bytes, not 272"
    );
    assert_eq!(
        Refusal::NoLeaf7(6).to_string(),
        "the highest basic leaf is 0x6, below 7"
    );
    assert_eq!(
        Refusal::NoExtendedLeaf1(0x8000_0000).to_string(),
        "the highest extended leaf is 0x80000000, below 0x80000001"
    );
}

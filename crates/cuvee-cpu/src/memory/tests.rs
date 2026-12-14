use super::*;

#[test]
fn canonical_low_half() {
    assert!(is_canonical(0));
    assert!(is_canonical(0x0000_7fff_ffff_ffff));
}

#[test]
fn canonical_high_half() {
    assert!(is_canonical(0xffff_8000_0000_0000));
    assert!(is_canonical(u64::MAX));
}

#[test]
fn non_canonical_just_above_the_low_half() {
    assert!(!is_canonical(0x0000_8000_0000_0000));
}

#[test]
fn non_canonical_just_below_the_high_half() {
    assert!(!is_canonical(0xffff_7fff_ffff_ffff));
}

#[test]
fn non_canonical_with_one_high_bit() {
    assert!(!is_canonical(0x0001_0000_0000_0000));
    assert!(!is_canonical(0x8000_0000_0000_0000));
}

#[test]
fn page_of_rounds_down_to_four_kib() {
    assert_eq!(page_of(0x1_2345), 0x1_2000);
    assert_eq!(page_of(0x1_2000), 0x1_2000);
    assert_eq!(page_of(0x1_2fff), 0x1_2000);
}

#[test]
fn overlapping_ranges() {
    assert!(overlaps(0x100, 4, 0x103, 1));
    assert!(overlaps(0x103, 1, 0x100, 4));
    assert!(overlaps(0x100, 8, 0x102, 2));
}

#[test]
fn ranges_that_touch_do_not_overlap() {
    assert!(!overlaps(0x100, 4, 0x104, 4));
    assert!(!overlaps(0x104, 4, 0x100, 4));
}

#[test]
fn empty_ranges_never_overlap() {
    assert!(!overlaps(0x100, 0, 0x100, 4));
    assert!(!overlaps(0x100, 4, 0x100, 0));
}

#[test]
fn ranges_at_the_top_of_the_address_space() {
    assert!(overlaps(u64::MAX - 1, 8, u64::MAX, 1));
    assert!(!overlaps(u64::MAX - 1, 1, u64::MAX, 1));
}

#[test]
fn protection_bits() {
    assert_eq!(Protection::READ.with(Protection::WRITE), Protection(3));
    assert_eq!(Protection::ALL.without(Protection::EXECUTE), Protection(3));
    assert!(Protection::NONE.is_empty());
    assert!(!Protection::EXECUTE.is_empty());
    assert!(Protection(8).is_empty());
}

#[test]
fn with_keeps_shared_bits() {
    assert_eq!(Protection::READ.with(Protection::READ), Protection::READ);
    assert_eq!(Protection::ALL, Protection(7));
}

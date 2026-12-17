use super::*;

fn group(count: u32, subdivision: u32, format: u32) -> UsageCount {
    UsageCount {
        count,
        subdivision,
        format,
    }
}

fn size(groups: &[UsageCount]) -> Option<u64> {
    array_size(groups).ok().map(|info| info.result_size)
}

/// Level 4 has 256 small triangles: 64 bytes at two bits, and 8 for the
/// description, so 1000 take 72,000, and the next 256 is 72,192.
#[test]
fn an_array_takes_its_micromaps_and_descriptions_rounded_up() {
    assert_eq!(size(&[group(1_000, 4, 2)]), Some(72_192));
    // 32 bytes at one bit: 40,000, then 40,192.
    assert_eq!(size(&[group(1_000, 4, 1)]), Some(40_192));
    // 32 of 8 bytes of bits and 8 of description: 512 exactly.
    assert_eq!(size(&[group(32, 2, 2)]), Some(512));
}

#[test]
fn a_micromap_of_less_than_a_byte_takes_a_whole_one() {
    // One bit at level 0: 256 of 9 bytes are 2304, which is 9 * 256.
    assert_eq!(size(&[group(256, 0, 1)]), Some(2_304));
}

#[test]
fn every_group_counts() {
    // 72,000 and 100 of 9 bytes: 72,900, then 72,960.
    assert_eq!(size(&[group(1_000, 4, 2), group(100, 0, 1)]), Some(72_960));
}

#[test]
fn the_largest_micromap_is_accepted() {
    // 4 MiB at level 12 and two bits, and 8 bytes.
    assert_eq!(size(&[group(1, 12, 2)]), Some(4_194_560));
}

#[test]
fn an_empty_array_still_takes_the_smallest_size() {
    assert_eq!(size(&[]), Some(256));
    assert_eq!(size(&[group(0, 4, 2)]), Some(256));
    assert_eq!(array_size(&[]).map(|info| info.scratch_size), Ok(256));
}

#[test]
fn what_nvapi_does_not_define_is_refused() {
    for groups in [
        &[group(1, 13, 2)][..],
        &[group(1, 4, 0)],
        &[group(1, 4, 3)],
        &[group(1, 4, 2), group(0, 13, 2)],
    ] {
        let refused = array_size(groups).map_err(|refusal| refusal.status);
        assert_eq!(refused, Err(Status::INVALID_ARGUMENT), "{groups:?}");
    }
}

#[test]
fn more_bytes_than_64_bits_count_are_refused() {
    assert_eq!(size(&[group(u32::MAX, 12, 2); 2_000]), None);
}

fn report(kind: u32) -> Report {
    Report {
        dest: 0x1000,
        kind,
        pad: 0,
    }
}

#[test]
fn only_reports_of_the_size_are_accepted() {
    assert_eq!(check_reports(&[]), Ok(()));
    assert_eq!(check_reports(&[report(0), report(0)]), Ok(()));
    let refused = check_reports(&[report(0), report(1)]).map_err(|refusal| refusal.status);
    assert_eq!(refused, Err(Status::INVALID_ARGUMENT));
}

#[test]
fn the_finished_size_is_written_as_two_halves_of_64_bits() {
    let write = |dest, value| WriteImmediate {
        dest,
        value,
        pad: 0,
    };
    assert_eq!(
        finished_size(0x1_0000),
        [write(0x1_0000, 256), write(0x1_0004, 0)]
    );
}

#[test]
fn the_sizes_of_several_arrays_follow_one_another() {
    assert_eq!(size_at(0x1_0000, 0), 0x1_0000);
    assert_eq!(size_at(0x1_0000, 3), 0x1_0018);
}

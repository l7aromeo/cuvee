use super::*;

/// `NV_LATENCY_MARKER_PARAMS_V1`: 80 bytes, version 1.
const MARKER_V1: u32 = 80 | 1 << 16;
/// `NV_SET_SLEEP_MODE_PARAMS_V1`: 44 bytes, version 1.
const SLEEP_V1: u32 = 44 | 1 << 16;

fn marker_bytes(version: u32, frame: u64, kind: u32) -> [u8; MARKER_BYTES] {
    let mut bytes = [0; MARKER_BYTES];
    bytes[0..4].copy_from_slice(&version.to_le_bytes());
    bytes[4..8].copy_from_slice(&0xdead_beef_u32.to_le_bytes());
    bytes[8..16].copy_from_slice(&frame.to_le_bytes());
    bytes[16..20].copy_from_slice(&kind.to_le_bytes());
    bytes
}

fn sleep_bytes(version: u32, interval_us: u32) -> [u8; SLEEP_BYTES] {
    let mut bytes = [0; SLEEP_BYTES];
    bytes[0..4].copy_from_slice(&version.to_le_bytes());
    bytes[4] = 1;
    bytes[8..12].copy_from_slice(&interval_us.to_le_bytes());
    bytes
}

#[test]
fn a_simulation_start_gives_its_frames_content_time() {
    let frame = 0x0102_0304_0506_0708;
    assert_eq!(
        marker(&marker_bytes(MARKER_V1, frame, SIMULATION_START)),
        Marker::Content { frame }
    );
}

#[test]
fn a_present_start_names_the_frame_being_presented() {
    // `NV_LATENCY_MARKER_TYPE`'s PRESENT_START.
    assert_eq!(
        marker(&marker_bytes(MARKER_V1, 9, 4)),
        Marker::Present { frame: 9 }
    );
}

#[test]
fn other_markers_say_nothing() {
    // SIMULATION_END, RENDERSUBMIT_START, RENDERSUBMIT_END, PRESENT_END
    // and INPUT_SAMPLE: PRESENT_END comes after the present, too late to
    // name a batch that begins inside it.
    for kind in [1, 2, 3, 5, 6] {
        assert_eq!(marker(&marker_bytes(MARKER_V1, 7, kind)), Marker::Other);
    }
}

#[test]
fn a_marker_struct_of_another_version_or_too_small_is_not_read() {
    assert_eq!(marker(&marker_bytes(80 | 2 << 16, 7, 0)), Marker::Other);
    assert_eq!(marker(&marker_bytes(16 | 1 << 16, 7, 0)), Marker::Other);
    assert_eq!(
        marker(&marker_bytes(MARKER_BYTES as u32 | 1 << 16, 7, 0)),
        Marker::Content { frame: 7 }
    );
}

#[test]
fn a_sleep_mode_interval_is_the_cap_it_sets() {
    let Some(Some(rate)) = sleep_cap(&sleep_bytes(SLEEP_V1, 8_333)) else {
        panic!("a cap of 8333 us was not read");
    };
    assert!((rate - 120.0).abs() < 0.01, "{rate}");
}

#[test]
fn a_sleep_mode_without_an_interval_has_no_cap() {
    assert_eq!(sleep_cap(&sleep_bytes(SLEEP_V1, 0)), Some(None));
}

#[test]
fn a_sleep_mode_struct_of_another_version_or_too_small_is_not_read() {
    assert_eq!(sleep_cap(&sleep_bytes(44 | 2 << 16, 8_333)), None);
    assert_eq!(sleep_cap(&sleep_bytes(8 | 1 << 16, 8_333)), None);
    assert!(
        sleep_cap(&sleep_bytes(SLEEP_BYTES as u32 | 1 << 16, 8_333)).is_some_and(|c| c.is_some())
    );
}

/// Starts recorded with these frame ids.
fn starts(frames: &[u64]) -> Starts {
    let mut starts = Starts::default();
    for &frame in frames {
        starts.record(frame);
    }
    starts
}

#[test]
fn starts_are_numbered_from_one_in_order() {
    let starts = starts(&[24, 25, 30]);
    assert_eq!(starts.last(), Some(3));
    let frames: Vec<_> = (0..=4).map(|n| starts.frame(n)).collect();
    assert_eq!(frames, [None, Some(24), Some(25), Some(30), None]);
    assert_eq!(Starts::default().last(), None);
    assert_eq!(Starts::default().frame(1), None);
}

#[test]
fn only_the_last_starts_are_kept() {
    let frames: Vec<u64> = (100..100 + MOST_STARTS as u64 + 2).collect();
    let starts = starts(&frames);
    assert_eq!(starts.frame(2), None, "aged out");
    assert_eq!(starts.frame(3), Some(102), "the oldest kept");
    assert_eq!(starts.frame(MOST_STARTS as u64 + 2), frames.last().copied());
}

/// The traced sequence: the evaluations of frames 24, 25 and 26 saw
/// `PRESENT_START` 24, 24 and 26, as frame 25's marker came just after
/// its evaluation. The second batch is named by the start after 24's.
#[test]
fn a_batch_whose_start_came_after_its_evaluation_takes_the_next() {
    let mut starts = Starts::default();
    let mut last = 0;
    let mut named = vec![];
    for (marker, seen_after) in [(24, true), (25, false), (26, true)] {
        if seen_after {
            starts.record(marker);
        }
        let Some(start) = batch_start(starts.last(), last) else {
            panic!("a start was seen");
        };
        last = start;
        if !seen_after {
            starts.record(marker);
        }
        named.push(starts.frame(start));
    }
    assert_eq!(named, [Some(24), Some(25), Some(26)]);
}

/// Ids the game skips (frames without generation, a menu) or begins
/// again from (a reset) are its own: a batch whose evaluation saw a newer
/// start keeps that start's frame.
#[test]
fn frame_ids_that_skip_or_go_back_are_kept() {
    let starts = starts(&[24, 30, 2]);
    assert_eq!(
        batch_start(Some(2), 1).and_then(|n| starts.frame(n)),
        Some(30)
    );
    assert_eq!(
        batch_start(Some(3), 2).and_then(|n| starts.frame(n)),
        Some(2)
    );
    // Starts without a batch between (frames presented without frame
    // generation): the batch keeps the start its evaluation saw.
    assert_eq!(batch_start(Some(5), 2), Some(5));
}

/// A batch named by a start that has not come yet has no frame for now.
#[test]
fn a_start_not_come_yet_names_no_frame() {
    let starts = starts(&[24]);
    assert_eq!(batch_start(Some(1), 1), Some(2));
    assert_eq!(starts.frame(2), None);
    assert_eq!(batch_start(None, 0), None, "no start seen: no frame");
    assert_eq!(batch_start(None, 5), None);
}

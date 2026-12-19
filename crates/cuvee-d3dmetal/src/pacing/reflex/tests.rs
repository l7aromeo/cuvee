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
    assert_eq!(
        marker(&marker_bytes(MARKER_V1, 9, PRESENT_START)),
        Marker::Present { frame: 9 }
    );
}

#[test]
fn other_markers_say_nothing() {
    // SIMULATION_END, RENDERSUBMIT_START and PRESENT_END.
    for kind in [1, 2, 6] {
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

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

/// A `GetSleepStatus` struct as a game passes it: version set, the rest
/// zero but for a reserved byte the answer must not touch.
fn status_params(version: u32) -> SleepStatusParams {
    let mut reserved = [0; 121];
    reserved[0] = 0x5a;
    SleepStatusParams {
        version,
        low_latency_mode: 0,
        fullscreen_vrr: 0,
        control_panel_vsync: 0x77,
        sleep_interval_us: 0,
        use_game_sleep: 0,
        reserved,
    }
}

/// `NV_GET_SLEEP_STATUS_PARAMS_V1`: 136 bytes, version 1.
const STATUS_V1: u32 = 136 | 1 << 16;

#[test]
fn a_simulation_start_gives_its_frames_content_time() {
    let frame = 0x0102_0304_0506_0708;
    assert_eq!(
        // `NV_LATENCY_MARKER_TYPE`'s SIMULATION_START.
        marker(&marker_bytes(MARKER_V1, frame, 0)),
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
fn every_marker_type_a_report_shows_is_read() {
    let kinds = [
        Kind::SimulationStart,
        Kind::SimulationEnd,
        Kind::RenderSubmitStart,
        Kind::RenderSubmitEnd,
        Kind::PresentStart,
        Kind::PresentEnd,
        Kind::InputSample,
    ];
    for (number, kind) in (0..).zip(kinds) {
        assert_eq!(
            read_marker(&marker_bytes(MARKER_V1, 3, number)),
            Some((3, kind))
        );
    }
    // TRIGGER_FLASH, PC_LATENCY_PING and OUT_OF_BAND_PRESENT_END.
    for number in [7, 8, 12] {
        assert_eq!(
            read_marker(&marker_bytes(MARKER_V1, 3, number)),
            Some((3, Kind::Other))
        );
    }
    assert_eq!(read_marker(&marker_bytes(80 | 2 << 16, 3, 0)), None);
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
    let Some(rate) = sleep_mode(&sleep_bytes(SLEEP_V1, 8_333)).and_then(|m| m.cap()) else {
        panic!("a cap of 8333 us was not read");
    };
    assert!((rate - 120.0).abs() < 0.01, "{rate}");
}

#[test]
fn a_sleep_mode_without_an_interval_has_no_cap() {
    let mode = sleep_mode(&sleep_bytes(SLEEP_V1, 0));
    assert_eq!(mode.map(|m| m.cap()), Some(None));
}

#[test]
fn a_sleep_mode_reads_each_switch_of_the_reflex_menu() {
    let mut bytes = sleep_bytes(SLEEP_V1, 0);
    bytes[4] = 0;
    let off = SleepMode::default();
    assert_eq!(sleep_mode(&bytes), Some(off));
    bytes[4] = 1;
    let on = SleepMode {
        low_latency: true,
        ..off
    };
    assert_eq!(sleep_mode(&bytes), Some(on));
    bytes[5] = 1;
    let boost = SleepMode { boost: true, ..on };
    assert_eq!(sleep_mode(&bytes), Some(boost));
    bytes[12] = 1;
    assert_eq!(
        sleep_mode(&bytes),
        Some(SleepMode {
            use_markers: true,
            ..boost
        })
    );
}

#[test]
fn a_sleep_mode_struct_of_another_version_or_too_small_is_not_read() {
    assert_eq!(sleep_mode(&sleep_bytes(44 | 2 << 16, 8_333)), None);
    assert_eq!(sleep_mode(&sleep_bytes(8 | 1 << 16, 8_333)), None);
    assert!(sleep_mode(&sleep_bytes(SLEEP_BYTES as u32 | 1 << 16, 8_333)).is_some());
}

#[test]
fn the_sleep_status_struct_is_nvapis() {
    assert_eq!(crate::nvapi::version::<SleepStatusParams>(), STATUS_V1);
}

#[test]
fn the_sleep_status_reports_the_mode_the_game_set() {
    let mut params = status_params(STATUS_V1);
    let mode = SleepMode {
        low_latency: true,
        boost: true,
        interval_us: 8_333,
        use_markers: true,
    };
    let status = SleepStatus {
        mode: Some(mode),
        vrr: true,
        game_sleep: true,
    };
    assert_eq!(sleep_status(&mut params, status), Ok(()));
    assert_eq!(
        (
            params.low_latency_mode,
            params.fullscreen_vrr,
            params.control_panel_vsync,
            params.sleep_interval_us,
            params.use_game_sleep,
            params.reserved[0],
        ),
        (1, 1, 0, 8_333, 1, 0x5a)
    );
}

#[test]
fn the_sleep_status_before_a_mode_is_set_reports_reflex_off() {
    let mut params = status_params(STATUS_V1);
    params.low_latency_mode = 1;
    params.sleep_interval_us = 99;
    params.use_game_sleep = 1;
    assert_eq!(sleep_status(&mut params, SleepStatus::default()), Ok(()));
    assert_eq!(
        (
            params.low_latency_mode,
            params.fullscreen_vrr,
            params.sleep_interval_us,
            params.use_game_sleep,
        ),
        (0, 0, 0, 0)
    );
}

#[test]
fn a_sleep_status_struct_of_another_version_is_refused_untouched() {
    for version in [136 | 2 << 16, 132 | 1 << 16] {
        let mut params = status_params(version);
        let status = SleepStatus {
            game_sleep: true,
            ..SleepStatus::default()
        };
        let refused = sleep_status(&mut params, status);
        assert_eq!(
            refused.map_err(|r| r.status),
            Err(crate::nvapi::Status::INCOMPATIBLE_STRUCT_VERSION)
        );
        assert_eq!(
            (params.use_game_sleep, params.control_panel_vsync),
            (0, 0x77)
        );
    }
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

use super::*;
use crate::pacing::sim::Random;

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
    // TRIGGER_FLASH, PC_LATENCY_PING, OUT_OF_BAND_PRESENT_START and
    // OUT_OF_BAND_PRESENT_END.
    for number in [7, 8, 11, 12] {
        assert_eq!(
            read_marker(&marker_bytes(MARKER_V1, 3, number)),
            Some((3, Kind::Other))
        );
    }
    assert_eq!(read_marker(&marker_bytes(80 | 2 << 16, 3, 0)), None);
}

/// `SetAsyncFrameMarker`'s struct begins as `SetLatencyMarker`'s.
#[test]
fn frame_generations_markers_name_the_frame_it_submits_for() {
    /// `NV_ASYNC_FRAME_MARKER_PARAMS_V1`: 88 bytes, version 1.
    const ASYNC_V1: u32 = 88 | 1 << 16;
    // OUT_OF_BAND_RENDERSUBMIT_START and OUT_OF_BAND_RENDERSUBMIT_END.
    let kinds = [
        (9, Kind::OutOfBandSubmitStart),
        (10, Kind::OutOfBandSubmitEnd),
    ];
    for (number, kind) in kinds {
        let bytes = marker_bytes(ASYNC_V1, 717, number);
        assert_eq!(read_marker(&bytes), Some((717, kind)));
        // They say nothing of the game's own frames.
        assert_eq!(marker(&bytes), Marker::Other);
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

/// The number a frame id's start is found by, whatever the ids do.
#[test]
fn a_frames_start_is_found_by_its_id() {
    let starts = starts(&[24, 30, 2, 24]);
    assert_eq!(starts.number(30), Some(2));
    assert_eq!(starts.number(2), Some(3));
    assert_eq!(starts.number(24), Some(4), "an id used again is its last");
    assert_eq!(starts.number(25), None);
    assert_eq!(Starts::default().number(24), None);
}

#[test]
fn a_start_aged_out_is_not_found_by_its_id() {
    let frames: Vec<u64> = (100..100 + MOST_STARTS as u64 + 2).collect();
    let starts = starts(&frames);
    assert_eq!(starts.number(101), None, "aged out");
    assert_eq!(starts.number(102), Some(3), "the oldest kept");
}

/// What an evaluation that saw start `last` tells, of a frame generation
/// that does not say whose batch it is.
fn saw(last: u64) -> Seen {
    Seen {
        own: None,
        last: Some(last),
    }
}

/// The numbers of batches whose evaluations saw starts `seen`, counted.
fn numbers(seen: &[u64]) -> Vec<u64> {
    let mut numbers = Numbers::new();
    seen.iter()
        .filter_map(|&last| numbers.next(saw(last)))
        .collect()
}

#[test]
fn batches_in_step_take_the_start_they_saw() {
    assert_eq!(numbers(&[24, 25, 26, 27]), [24, 25, 26, 27]);
}

#[test]
fn a_batch_before_any_start_has_no_number() {
    let mut numbers = Numbers::new();
    let none = Seen::default();
    assert_eq!(numbers.next(none), None);
    assert_eq!(numbers.next(saw(3)), Some(3), "the first takes what it saw");
    assert_eq!(numbers.next(none), None);
    assert_eq!(numbers.next(saw(4)), Some(4), "the count goes on");
}

/// Named by frame generation, a batch takes its own frame's start however
/// late its evaluation, from the first one on: the traced sequence of a
/// run's first batches, each evaluated after later frames' starts.
#[test]
fn a_batch_takes_the_start_frame_generation_names() {
    let mut numbers = Numbers::new();
    let named = |own, last| Seen {
        own: Some(own),
        last: Some(last),
    };
    for (own, last) in [(1, 3), (2, 3), (3, 4), (4, 4), (5, 6)] {
        assert_eq!(numbers.next(named(own, last)), Some(own));
    }
    // Frames 6 and 7 had no batch, and frame 8's is no frame behind.
    assert_eq!(numbers.next(named(8, 9)), Some(8));
    // One it does not name is counted on from the last it named.
    assert_eq!(numbers.next(saw(10)), Some(9));
}

#[test]
fn a_late_evaluation_puts_no_batch_ahead() {
    // Frame 26's evaluation came after frame 27's start, and 28's after
    // 30's.
    assert_eq!(
        numbers(&[24, 25, 27, 27, 30, 29, 30]),
        [24, 25, 26, 27, 28, 29, 30]
    );
}

/// The traced sequence of a run's first batches: the evaluations of frames
/// 23, 24 and 25 saw starts 24, 24 and 26. The first cannot be known late;
/// the second shows it was.
#[test]
fn a_first_batch_evaluated_late_is_put_right_by_the_next() {
    assert_eq!(numbers(&[24, 24, 26, 26, 27]), [24, 24, 25, 26, 27]);
}

/// At 2x a batch can be evaluated after the next frame's start for minutes
/// on end, with one before it now and then.
#[test]
fn evaluations_steadily_late_put_no_batch_ahead() {
    let own: Vec<u64> = (24..2000).collect();
    let seen: Vec<u64> = own
        .iter()
        .map(|&frame| frame + u64::from(frame % 600 != 24))
        .collect();
    assert_eq!(numbers(&seen), own);
}

#[test]
fn batches_after_a_while_without_any_begin_at_the_start_seen() {
    assert_eq!(numbers(&[24, 25, 90, 91]), [24, 25, 90, 91]);
    // The latest an evaluation can be is no such while.
    assert_eq!(numbers(&[24, 25, 26 + LATEST, 27]), [24, 25, 26, 27]);
    assert_eq!(numbers(&[24, 25, 27 + LATEST]), [24, 25, 27 + LATEST]);
}

#[test]
fn a_batch_is_never_numbered_past_the_start_it_saw() {
    let mut random = Random::new(5);
    let mut numbers = Numbers::new();
    let mut frame = 1;
    for _ in 0..5000 {
        // Frames without a batch now and then, evaluations up to two late.
        frame += 1 + u64::from(random.uniform(0.0, 1.0) < 0.01);
        let seen = frame + (3.0 * random.uniform(0.0, 1.0).powi(6)) as u64;
        let number = numbers.next(saw(seen));
        assert!(number.is_some_and(|n| n <= seen), "{number:?} past {seen}");
    }
}

/// Ids the game skips (frames without generation, a menu) or begins again
/// from (a reset) are its own: starts are counted, whatever their frames.
#[test]
fn frame_ids_that_skip_or_go_back_are_kept() {
    let starts = starts(&[24, 30, 2]);
    let named: Vec<Option<u64>> = numbers(&[1, 2, 3])
        .into_iter()
        .map(|number| starts.frame(number))
        .collect();
    assert_eq!(named, [Some(24), Some(30), Some(2)]);
    assert_eq!(starts.frame(4), None, "not come yet");
}

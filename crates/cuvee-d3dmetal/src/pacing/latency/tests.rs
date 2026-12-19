use super::*;
use crate::nvapi::{Status, version};

/// `NV_LATENCY_RESULT_PARAMS_V1`: its version word, 4 bytes of padding,
/// 64 reports of 240 bytes and 32 reserved; version 1.
const LATENCY_V1: u32 = 15_400 | 1 << 16;

/// A struct as a game might pass it: the version set, every report
/// filled with stale values the answer must overwrite, and a reserved
/// byte it must leave.
fn params(version: u32) -> Box<LatencyParams> {
    let stale = FrameReport {
        frame_id: 9,
        input_sample_time: 9,
        sim_start_time: 9,
        sim_end_time: 9,
        render_submit_start_time: 9,
        render_submit_end_time: 9,
        present_start_time: 9,
        present_end_time: 9,
        driver_start_time: 9,
        driver_end_time: 9,
        os_render_queue_start_time: 9,
        os_render_queue_end_time: 9,
        gpu_render_start_time: 9,
        gpu_render_end_time: 9,
        gpu_active_render_time_us: 9,
        gpu_frame_time_us: 9,
        reserved: [0x5a; 120],
    };
    Box::new(LatencyParams {
        version,
        frame_report: [stale; REPORT_FRAMES],
        reserved: [0x5a; 32],
    })
}

/// Frame `id`'s markers, each `kind`'s at `base` plus its number in
/// milliseconds.
fn frame(latency: &mut Latency, id: u64, base: f64) {
    let kinds = [
        Kind::InputSample,
        Kind::SimulationStart,
        Kind::SimulationEnd,
        Kind::RenderSubmitStart,
        Kind::RenderSubmitEnd,
        Kind::PresentStart,
        Kind::PresentEnd,
    ];
    for (at, kind) in (0..).zip(kinds) {
        latency.mark(id, kind, base + f64::from(at) * 1e-3);
    }
}

fn all_zero(report: &FrameReport) -> bool {
    [
        report.frame_id,
        report.input_sample_time,
        report.sim_start_time,
        report.sim_end_time,
        report.render_submit_start_time,
        report.render_submit_end_time,
        report.present_start_time,
        report.present_end_time,
        report.driver_start_time,
        report.driver_end_time,
        report.os_render_queue_start_time,
        report.os_render_queue_end_time,
        report.gpu_render_start_time,
        report.gpu_render_end_time,
        u64::from(report.gpu_active_render_time_us),
        u64::from(report.gpu_frame_time_us),
    ]
    .iter()
    .all(|&v| v == 0)
}

#[test]
fn the_latency_struct_is_nvapis() {
    assert_eq!(version::<LatencyParams>(), LATENCY_V1);
}

#[test]
fn a_report_with_fewer_frames_than_it_holds_is_all_zeros() {
    let mut latency = Latency::default();
    for id in 0..REPORT_FRAMES as u64 - 1 {
        frame(&mut latency, id, id as f64);
    }
    let mut params = params(LATENCY_V1);
    assert_eq!(latency.report(&mut params), Ok(()));
    assert!(params.frame_report.iter().all(all_zero));
    assert_eq!(params.frame_report[0].reserved[0], 0x5a);
}

#[test]
fn a_full_report_holds_the_last_frames_newest_last_in_microseconds() {
    let mut latency = Latency::default();
    for id in 0..REPORT_FRAMES as u64 + 5 {
        frame(&mut latency, 100 + id, 10.0 + id as f64);
    }
    let mut params = params(LATENCY_V1);
    assert_eq!(latency.report(&mut params), Ok(()));
    let first = &params.frame_report[0];
    assert_eq!(first.frame_id, 105);
    let newest = &params.frame_report[REPORT_FRAMES - 1];
    assert_eq!(newest.frame_id, 100 + REPORT_FRAMES as u64 + 4);
    let base = (10 + REPORT_FRAMES as u64 + 4) * 1_000_000;
    assert_eq!(
        [
            newest.input_sample_time,
            newest.sim_start_time,
            newest.sim_end_time,
            newest.render_submit_start_time,
            newest.render_submit_end_time,
            newest.present_start_time,
            newest.present_end_time,
        ]
        .map(|t| t - base),
        [0, 1_000, 2_000, 3_000, 4_000, 5_000, 6_000]
    );
    assert_eq!(
        (
            newest.driver_start_time,
            newest.os_render_queue_end_time,
            newest.gpu_render_end_time,
            newest.gpu_frame_time_us,
        ),
        (0, 0, 0, 0)
    );
    assert_eq!((newest.reserved[0], params.reserved[0]), (0x5a, 0x5a));
}

#[test]
fn markers_of_frames_in_flight_go_to_their_own_frame() {
    let mut latency = Latency::default();
    for id in 0..REPORT_FRAMES as u64 {
        latency.mark(id, Kind::SimulationStart, id as f64);
        // The next frame's simulation begins before this one presents.
        latency.mark(id + 1, Kind::SimulationStart, id as f64 + 0.5);
        latency.mark(id, Kind::PresentEnd, id as f64 + 0.75);
    }
    let mut params = params(LATENCY_V1);
    assert_eq!(latency.report(&mut params), Ok(()));
    let last = &params.frame_report[REPORT_FRAMES - 1];
    assert_eq!(last.frame_id, REPORT_FRAMES as u64 - 1);
    assert_eq!(
        last.sim_start_time,
        (REPORT_FRAMES as u64 - 2) * 1_000_000 + 500_000
    );
    assert_eq!(params.frame_report[0].sim_start_time, 0);
    assert_eq!(params.frame_report[1].sim_start_time, 500_000);
}

#[test]
fn a_marker_that_comes_again_keeps_its_first_time() {
    let mut latency = Latency::default();
    for id in 0..REPORT_FRAMES as u64 {
        latency.mark(id, Kind::SimulationStart, 1.0);
        latency.mark(id, Kind::SimulationStart, 2.0);
        latency.mark(id, Kind::PresentEnd, 3.0);
    }
    let mut params = params(LATENCY_V1);
    assert_eq!(latency.report(&mut params), Ok(()));
    assert_eq!(
        params.frame_report[REPORT_FRAMES - 1].sim_start_time,
        1_000_000
    );
}

#[test]
fn markers_no_report_shows_begin_no_frame() {
    let mut latency = Latency::default();
    for id in 0..REPORT_FRAMES as u64 {
        latency.mark(1_000 + id, Kind::Other, 1.0);
        frame(&mut latency, id, 1.0);
    }
    for id in 0..MOST_OPEN as u64 {
        latency.mark(2_000 + id, Kind::Other, 1.0);
    }
    // A frame begun before those markers still completes.
    latency.mark(500, Kind::SimulationStart, 4.0);
    for id in 0..MOST_OPEN as u64 {
        latency.mark(2_000 + id, Kind::Other, 4.5);
    }
    latency.mark(500, Kind::PresentEnd, 5.0);
    let mut params = params(LATENCY_V1);
    assert_eq!(latency.report(&mut params), Ok(()));
    let last = &params.frame_report[REPORT_FRAMES - 1];
    assert_eq!((last.frame_id, last.sim_start_time), (500, 4_000_000));
}

#[test]
fn only_the_last_frames_in_flight_are_kept() {
    let mut latency = Latency::default();
    for id in 0..REPORT_FRAMES as u64 {
        frame(&mut latency, id, 1.0);
    }
    // Frame 900 begins, then more frames than are kept begin after it:
    // its present then begins a frame of its own.
    latency.mark(900, Kind::SimulationStart, 2.0);
    for id in 0..MOST_OPEN as u64 {
        latency.mark(901 + id, Kind::SimulationStart, 3.0);
    }
    latency.mark(900, Kind::PresentEnd, 4.0);
    let mut params = params(LATENCY_V1);
    assert_eq!(latency.report(&mut params), Ok(()));
    let last = &params.frame_report[REPORT_FRAMES - 1];
    assert_eq!(
        (last.frame_id, last.sim_start_time, last.present_end_time),
        (900, 0, 4_000_000)
    );
    // A frame begun within the kept ones keeps its start.
    latency.mark(901 + MOST_OPEN as u64 - 1, Kind::PresentEnd, 5.0);
    assert_eq!(latency.report(&mut params), Ok(()));
    let last = &params.frame_report[REPORT_FRAMES - 1];
    assert_eq!(last.sim_start_time, 3_000_000);
}

#[test]
fn a_latency_struct_of_another_version_is_refused_untouched() {
    let mut latency = Latency::default();
    for id in 0..REPORT_FRAMES as u64 {
        frame(&mut latency, id, 1.0);
    }
    for version in [15_400 | 2 << 16, 15_392 | 1 << 16] {
        let mut params = params(version);
        let refused = latency.report(&mut params);
        assert_eq!(
            refused.map_err(|r| r.status),
            Err(Status::INCOMPATIBLE_STRUCT_VERSION)
        );
        assert_eq!(params.frame_report[0].frame_id, 9);
    }
}

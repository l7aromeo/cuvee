use super::*;
use crate::nvapi::{Status, version};
use crate::pacing::gpu::Commits;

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
    assert_eq!(latency.report(&mut params, &Frames::default()), Ok(()));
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
    assert_eq!(latency.report(&mut params, &Frames::default()), Ok(()));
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
    assert_eq!(latency.report(&mut params, &Frames::default()), Ok(()));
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
    assert_eq!(latency.report(&mut params, &Frames::default()), Ok(()));
    assert_eq!(
        params.frame_report[REPORT_FRAMES - 1].sim_start_time,
        1_000_000
    );
}

#[test]
fn markers_no_report_shows_begin_no_frame() {
    for kind in [
        Kind::OutOfBandSubmitStart,
        Kind::OutOfBandSubmitEnd,
        Kind::Other,
    ] {
        let mut latency = Latency::default();
        for id in 0..REPORT_FRAMES as u64 {
            latency.mark(1_000 + id, kind, 1.0);
            frame(&mut latency, id, 1.0);
        }
        for id in 0..MOST_OPEN as u64 {
            latency.mark(2_000 + id, kind, 1.0);
        }
        // A frame begun before those markers still completes.
        latency.mark(500, Kind::SimulationStart, 4.0);
        for id in 0..MOST_OPEN as u64 {
            latency.mark(2_000 + id, kind, 4.5);
        }
        latency.mark(500, Kind::PresentEnd, 5.0);
        let mut params = params(LATENCY_V1);
        assert_eq!(latency.report(&mut params, &Frames::default()), Ok(()));
        let last = &params.frame_report[REPORT_FRAMES - 1];
        assert_eq!(
            (last.frame_id, last.sim_start_time),
            (500, 4_000_000),
            "{kind:?}"
        );
    }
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
    assert_eq!(latency.report(&mut params, &Frames::default()), Ok(()));
    let last = &params.frame_report[REPORT_FRAMES - 1];
    assert_eq!(
        (last.frame_id, last.sim_start_time, last.present_end_time),
        (900, 0, 4_000_000)
    );
    // A frame begun within the kept ones keeps its start.
    latency.mark(901 + MOST_OPEN as u64 - 1, Kind::PresentEnd, 5.0);
    assert_eq!(latency.report(&mut params, &Frames::default()), Ok(()));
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
        let refused = latency.report(&mut params, &Frames::default());
        assert_eq!(
            refused.map_err(|r| r.status),
            Err(Status::INCOMPATIBLE_STRUCT_VERSION)
        );
        assert_eq!(params.frame_report[0].frame_id, 9);
    }
}

/// `count` frames from id 0, each presented with one buffer that ran on
/// the GPU from its base plus 2 ms to plus 6 ms.
fn frames_with_gpu(latency: &mut Latency, commits: &Commits, gpu: &mut Frames, count: u64) {
    for id in 0..count {
        let base = 10.0 + id as f64 * 0.01;
        frame(latency, id, base);
        let sequence = commits.take();
        gpu.presented(id, commits.next());
        commits.completed(sequence, base + 0.002, base + 0.006);
    }
    gpu.finish(commits);
}

#[test]
fn a_report_gives_each_frames_gpu_times_in_microseconds() {
    let (mut latency, commits, mut gpu) = (Latency::default(), Commits::new(), Frames::default());
    frames_with_gpu(&mut latency, &commits, &mut gpu, REPORT_FRAMES as u64);
    let mut params = params(LATENCY_V1);
    assert_eq!(latency.report(&mut params, &gpu), Ok(()));
    let newest = &params.frame_report[REPORT_FRAMES - 1];
    let base = 10.0 + (REPORT_FRAMES - 1) as f64 * 0.01;
    let us = |t: f64| (t * 1e6) as u64;
    assert_eq!(newest.gpu_render_start_time, us(base + 0.002));
    assert_eq!(newest.gpu_render_end_time, us(base + 0.006));
    assert!(newest.gpu_active_render_time_us.abs_diff(4_000) <= 1);
    assert!(newest.gpu_frame_time_us.abs_diff(10_000) <= 1);
    // The first frame has no frame before it to time from.
    assert_eq!(params.frame_report[0].gpu_frame_time_us, 0);
}

#[test]
fn a_frame_whose_gpu_work_runs_waits_out_of_the_report() {
    let (mut latency, commits, mut gpu) = (Latency::default(), Commits::new(), Frames::default());
    frames_with_gpu(&mut latency, &commits, &mut gpu, REPORT_FRAMES as u64);
    let running = REPORT_FRAMES as u64;
    frame(&mut latency, running, 20.0);
    let _ = commits.take();
    gpu.presented(running, commits.next());
    gpu.finish(&commits);
    let mut params = params(LATENCY_V1);
    assert_eq!(latency.report(&mut params, &gpu), Ok(()));
    assert_eq!(params.frame_report[REPORT_FRAMES - 1].frame_id, running - 1);
    assert_eq!(params.frame_report[0].frame_id, 0);
}

#[test]
fn a_frame_whose_gpu_times_are_lost_reports_them_as_zero() {
    let (mut latency, commits, mut gpu) = (Latency::default(), Commits::new(), Frames::default());
    frames_with_gpu(&mut latency, &commits, &mut gpu, REPORT_FRAMES as u64 - 1);
    let lost = REPORT_FRAMES as u64 - 1;
    frame(&mut latency, lost, 20.0);
    // Presented with no buffer of its own.
    gpu.presented(lost, commits.next());
    gpu.finish(&commits);
    let mut params = params(LATENCY_V1);
    assert_eq!(latency.report(&mut params, &gpu), Ok(()));
    let newest = &params.frame_report[REPORT_FRAMES - 1];
    assert_eq!(newest.frame_id, lost);
    assert_eq!(newest.present_end_time, 20_006_000);
    assert_eq!(
        (newest.gpu_render_start_time, newest.gpu_render_end_time),
        (0, 0)
    );
}

#[test]
fn history_is_bounded_when_more_frames_wait_than_a_game_has_in_flight() {
    let (mut latency, commits, mut gpu) = (Latency::default(), Commits::new(), Frames::default());
    frames_with_gpu(&mut latency, &commits, &mut gpu, REPORT_FRAMES as u64);
    // One more frame waits than MOST_OPEN allows for: the oldest ready
    // frame is let go rather than kept for ever, so too few are ready for
    // a report.
    for id in REPORT_FRAMES as u64..=(REPORT_FRAMES + MOST_OPEN) as u64 {
        frame(&mut latency, id, 20.0 + id as f64 * 0.01);
        let _ = commits.take();
        gpu.presented(id, commits.next());
    }
    gpu.finish(&commits);
    let mut params = params(LATENCY_V1);
    assert_eq!(latency.report(&mut params, &gpu), Ok(()));
    assert!(params.frame_report.iter().all(all_zero));
}

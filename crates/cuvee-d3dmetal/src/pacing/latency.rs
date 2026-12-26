//! Reflex's latency report: the game's markers for its last frames, as
//! `GetLatency` returns them. D3DMetal's report is all zeros.
//!
//! Times are microseconds on the Mac's clock, which is the game's
//! `QueryPerformanceCounter` divided by ten under Wine; NVIDIA's own
//! sample reads the differences between them as microseconds. The driver's
//! and the OS queue's times are not available and stay 0, as NVIDIA's
//! header allows. The GPU's times come from the frame's command buffers
//! ([`gpu`](super::gpu)); a frame waits out of the report until they all
//! completed, and one whose times are lost reports them as 0. They are
//! measured only while the game uses Reflex (its low latency mode, or
//! asking for this report), so frames before that, and the two across a
//! switch, report them as 0 too.

#[cfg(test)]
mod tests;

use std::collections::VecDeque;

use super::gpu::{FrameGpu, Frames};
use super::reflex::Kind;
use crate::nvapi::{Refusal, check_version};

/// `NvAPI_D3D_GetLatency`'s interface id.
pub const GET_LATENCY: u32 = 0x1a58_7f9c;

/// Frames a report holds, newest last.
pub const REPORT_FRAMES: usize = 64;

/// Frames begun and not yet presented that are kept: a game runs at most
/// a few frames ahead of its presents.
const MOST_OPEN: usize = 8;

/// Frames presented and kept: a report's, and those whose GPU work may
/// still be running (at most the frames a game has in flight).
const MOST_DONE: usize = REPORT_FRAMES + MOST_OPEN;

/// Microseconds in a second.
const MICROS: f64 = 1e6;

/// One frame of `NV_LATENCY_RESULT_PARAMS_V1`, laid out as NVIDIA's
/// `nvapi.h` has it.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FrameReport {
    pub frame_id: u64,
    pub input_sample_time: u64,
    pub sim_start_time: u64,
    pub sim_end_time: u64,
    pub render_submit_start_time: u64,
    pub render_submit_end_time: u64,
    pub present_start_time: u64,
    pub present_end_time: u64,
    pub driver_start_time: u64,
    pub driver_end_time: u64,
    pub os_render_queue_start_time: u64,
    pub os_render_queue_end_time: u64,
    pub gpu_render_start_time: u64,
    pub gpu_render_end_time: u64,
    pub gpu_active_render_time_us: u32,
    pub gpu_frame_time_us: u32,
    pub reserved: [u8; 120],
}

/// `NV_LATENCY_RESULT_PARAMS_V1`, laid out as NVIDIA's `nvapi.h` has it.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct LatencyParams {
    pub version: u32,
    pub frame_report: [FrameReport; REPORT_FRAMES],
    pub reserved: [u8; 32],
}

/// The markers of one frame, in seconds on the Mac's clock.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Frame {
    id: u64,
    input_sample: Option<f64>,
    sim_start: Option<f64>,
    sim_end: Option<f64>,
    submit_start: Option<f64>,
    submit_end: Option<f64>,
    present_start: Option<f64>,
    present_end: Option<f64>,
}

impl Frame {
    /// The time of a marker of `kind`, None for one no report shows.
    fn time(&mut self, kind: Kind) -> Option<&mut Option<f64>> {
        Some(match kind {
            Kind::InputSample => &mut self.input_sample,
            Kind::SimulationStart => &mut self.sim_start,
            Kind::SimulationEnd => &mut self.sim_end,
            Kind::RenderSubmitStart => &mut self.submit_start,
            Kind::RenderSubmitEnd => &mut self.submit_end,
            Kind::PresentStart => &mut self.present_start,
            Kind::PresentEnd => &mut self.present_end,
            Kind::OutOfBandSubmitStart | Kind::OutOfBandSubmitEnd | Kind::Other => return None,
        })
    }

    fn write(&self, gpu: Option<FrameGpu>, report: &mut FrameReport) {
        let us = |t: Option<f64>| t.map_or(0, |t| (t * MICROS) as u64);
        report.frame_id = self.id;
        report.input_sample_time = us(self.input_sample);
        report.sim_start_time = us(self.sim_start);
        report.sim_end_time = us(self.sim_end);
        report.render_submit_start_time = us(self.submit_start);
        report.render_submit_end_time = us(self.submit_end);
        report.present_start_time = us(self.present_start);
        report.present_end_time = us(self.present_end);
        report.driver_start_time = 0;
        report.driver_end_time = 0;
        report.os_render_queue_start_time = 0;
        report.os_render_queue_end_time = 0;
        report.gpu_render_start_time = us(gpu.map(|g| g.start));
        report.gpu_render_end_time = us(gpu.map(|g| g.end));
        report.gpu_active_render_time_us = us(gpu.map(|g| g.active)).try_into().unwrap_or(u32::MAX);
        report.gpu_frame_time_us = us(gpu.and_then(|g| g.frame_time))
            .try_into()
            .unwrap_or(u32::MAX);
    }
}

/// The game's last frames' markers.
#[derive(Debug, Default)]
pub struct Latency {
    /// Frames with markers and no `PRESENT_END` yet, oldest first.
    open: VecDeque<Frame>,
    /// The last [`MOST_DONE`] frames that ended their present, oldest
    /// first.
    done: VecDeque<Frame>,
}

impl Latency {
    /// The game set a marker of `kind` for frame `id` at `t`. A frame's
    /// `PRESENT_END` completes it; a marker that comes again keeps its
    /// first time.
    pub fn mark(&mut self, id: u64, kind: Kind, t: f64) {
        // A marker no report shows would begin a frame that never ends.
        if Frame::default().time(kind).is_none() {
            return;
        }
        let at = match self.open.iter().rposition(|f| f.id == id) {
            Some(at) => at,
            None => {
                if self.open.len() == MOST_OPEN {
                    self.open.pop_front();
                }
                self.open.push_back(Frame {
                    id,
                    ..Frame::default()
                });
                self.open.len() - 1
            }
        };
        let Some(frame) = self.open.get_mut(at) else {
            return;
        };
        if let Some(time) = frame.time(kind) {
            time.get_or_insert(t);
        }
        if kind == Kind::PresentEnd
            && let Some(frame) = self.open.remove(at)
        {
            if self.done.len() == MOST_DONE {
                self.done.pop_front();
            }
            self.done.push_back(frame);
        }
    }

    /// Fills a `GetLatency`'s parameters: the last [`REPORT_FRAMES`]
    /// frames whose GPU work is done (`gpu`), newest last, or all zeros
    /// while fewer are, as NVIDIA's header says. Reserved bytes are left
    /// as the game gave them.
    ///
    /// # Errors
    ///
    /// For a struct of another version.
    pub fn report(&self, params: &mut LatencyParams, gpu: &Frames) -> Result<(), Refusal> {
        check_version::<LatencyParams>(params.version)?;
        let ready: Vec<&Frame> = self.done.iter().filter(|f| !gpu.waiting(f.id)).collect();
        let last = ready
            .len()
            .checked_sub(REPORT_FRAMES)
            .and_then(|from| ready.get(from..));
        let none = Frame::default();
        for (at, report) in params.frame_report.iter_mut().enumerate() {
            match last.and_then(|last| last.get(at)) {
                Some(frame) => frame.write(gpu.gpu(frame.id), report),
                None => none.write(None, report),
            }
        }
        Ok(())
    }
}

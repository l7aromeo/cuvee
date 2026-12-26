//! Pacing's ring in front of a real CAMetalLayer, off screen: slots handed
//! out, rendered with Metal 4's queue guards, presented, copied out and
//! freed, without a slot ever lost, in each mode `CUVEE_MFG_PACING` names.
//!
//! Off screen the layer has no window, so no refresh is known and frames
//! are copied out as they come; the presenter's timed copy-outs are checked
//! in a game. nextest runs each test in a process of its own, which pacing
//! needs: it starts once per process, as the library does.
//!
//! It needs a GPU with Metal 4; without one the test says so and passes
//! without running.

#![cfg(target_os = "macos")]

// The library cannot be linked without D3DMetal, so the test compiles
// pacing's modules on their own, with stand-ins for the library's log, its
// generator's switch (on) and D3DMetal's NVAPI lookup (a function that
// answers OK for every id).
#[macro_use]
#[path = "../src/convention.rs"]
mod convention;
// A `path` on the folder, so pacing's own modules are found in
// `src/pacing/` as the library finds them.
#[path = "../src"]
#[allow(dead_code)]
mod shim {
    pub(crate) mod pacing;
}
use shim::pacing;

mod log {
    use std::fmt::Arguments;
    use std::sync::Mutex;

    use cuvee_d3dmetal::tally::Tally;

    /// Every line pacing said.
    pub(crate) static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

    pub(crate) fn say(line: Arguments<'_>) {
        if let Ok(mut lines) = LINES.lock() {
            lines.push(line.to_string());
        }
    }

    pub(crate) fn count(tally: &Tally, line: Arguments<'_>) {
        if let Some(time) = tally.count() {
            say(format_args!("{line} ({time})"));
        }
    }

    /// The lines said so far.
    pub(crate) fn lines() -> Vec<String> {
        LINES.lock().map(|l| l.clone()).unwrap_or_default()
    }
}

mod interpolator {
    pub(crate) fn on() -> bool {
        true
    }

    /// The generator's idle check, which these tests have no generator for.
    pub(crate) fn idle() {}
}

mod apple {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicI32, Ordering};

    use cuvee_d3dmetal::nvapi::Status;
    use cuvee_d3dmetal::pacing::reflex::SLEEP;

    /// What D3DMetal's stand-ins answer: OK, unless a test says otherwise.
    pub(crate) static ANSWER: AtomicI32 = AtomicI32::new(Status::OK.0);

    windows! {
        /// D3DMetal's stand-in for a call pacing reads.
        fn answered(_device: *mut c_void, _params: *const u8) -> Status {
            Status(ANSWER.load(Ordering::Relaxed))
        }
    }

    windows! {
        /// D3DMetal's stand-in for `Sleep`, which returns at once.
        fn slept(_device: *mut c_void) -> Status {
            Status(ANSWER.load(Ordering::Relaxed))
        }
    }

    pub(crate) fn look_up(id: u32) -> *mut c_void {
        if id == SLEEP {
            (slept as *const ()).cast_mut().cast()
        } else {
            (answered as *const ()).cast_mut().cast()
        }
    }
}

use cuvee_cpu::settings::OWN_FRAMES;
use cuvee_d3dmetal::pacing::decide::Mode;
use cuvee_d3dmetal::pacing::drain::{Ask, STEADY};
use cuvee_d3dmetal::pacing::meter::MOST_PLAIN;
use cuvee_d3dmetal::pacing::reflex::{SET_ASYNC_FRAME_MARKER, SET_LATENCY_MARKER, Seen};
use cuvee_d3dmetal::pacing::ring::SYNCED_WAIT;
use cuvee_d3dmetal::pacing::screen::WATCHED;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, Imp, ProtocolObject, Sel};
use objc2::{msg_send, sel};
use objc2_core_foundation::CGSize;
use objc2_metal::{
    MTL4CommandQueue, MTLCreateSystemDefaultDevice, MTLDevice, MTLGPUFamily, MTLPixelFormat,
};
use objc2_quartz_core::CAMetalLayer;

/// Frames run through the ring: many times its few slots.
const FRAMES: usize = 60;
/// One frame in this many is let go without a present, as a game may.
const DROPPED_EVERY: usize = 7;
/// The layer's size in pixels.
const SIDE: f64 = 64.0;
/// Lines that say a frame or a slot was lost.
const LOST: [&str; 5] = [
    "no slot after",
    "was not shown",
    "no drawable",
    "no texture",
    "is not answered",
];
/// The ring drawable's class.
const PACED: &str = "CuveePacedDrawable";

type Device = Retained<ProtocolObject<dyn MTLDevice>>;
type Queue = Retained<ProtocolObject<dyn MTL4CommandQueue>>;

/// Set to 1 where the GPU has Metal 4 (`just test` and `just mutants` off
/// CI), so that the pacing tests fail there rather than skipping without it.
const REQUIRE_METAL4: &str = "CUVEE_REQUIRE_METAL4";

/// The test's GPU: a device with Metal 4's queue, None (said) without.
fn gpu() -> Option<(Device, Queue)> {
    // A GPU without Metal 4, such as a virtual machine's, lacks the MTL4
    // methods altogether: calling one would abort the test.
    let gpu = MTLCreateSystemDefaultDevice()
        .filter(|device| device.supportsFamily(MTLGPUFamily::Metal4))
        .and_then(|device| Some((device.newMTL4CommandQueue()?, device)));
    let Some((queue, device)) = gpu else {
        let required = std::env::var_os(REQUIRE_METAL4).is_some_and(|v| v == "1");
        assert!(
            !required,
            "this Mac's GPU has no Metal 4, and {REQUIRE_METAL4}=1 says it has"
        );
        eprintln!("skipped: this Mac's GPU has no Metal 4");
        return None;
    };
    Some((device, queue))
}

fn layer(device: &ProtocolObject<dyn MTLDevice>) -> Retained<CAMetalLayer> {
    let layer = CAMetalLayer::new();
    layer.setDevice(Some(device));
    layer.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
    layer.setDrawableSize(CGSize::new(SIDE, SIDE));
    layer
}

/// Starts pacing with `CUVEE_MFG_PACING` set to `mode`, or unset.
fn start(mode: Option<&str>) {
    // SAFETY: each test runs in a process of its own (nextest), and sets
    // the variable before any thread of pacing's is started.
    unsafe {
        match mode {
            Some(mode) => std::env::set_var(OWN_FRAMES, mode),
            None => std::env::remove_var(OWN_FRAMES),
        }
    }
    pacing::start(Mode::Paced);
}

/// The class name of `object`.
fn class(object: &AnyObject) -> String {
    object.class().name().to_string_lossy().into_owned()
}

/// Renders nothing into `drawable` but guards it as D3DMetal does, on the
/// Metal 4 queue: wait for its slot, signal it rendered.
fn guard(drawable: &AnyObject, queue: &ProtocolObject<dyn MTL4CommandQueue>) {
    // SAFETY: the ring drawable answers both with a Metal 4 queue, as
    // MTL4CommandQueue's waitForDrawable: and signalDrawable: call them.
    unsafe {
        let () = msg_send![drawable, waitOnCommandQueue: queue];
        let () = msg_send![drawable, signalOnCommandQueue: queue];
    }
}

fn present(drawable: &AnyObject) {
    // SAFETY: every drawable answers present.
    let () = unsafe { msg_send![drawable, present] };
}

/// Events that trace a copy-out's steps (its drawable wait, presenter job,
/// command buffer and shown time), apart from what became of each frame.
const COPY_STEPS: [&str; 6] = ["N", "J", "K", "Q", "B", "S"];

/// The real frame a test's batch names: any id the game could give.
const BATCH_FRAME: u64 = 7;

/// A test's events file, in a scratch folder removed with it.
fn events_file() -> (impl Sized, std::path::PathBuf) {
    let folder = cuvee_core::testing::tempdir();
    let path = folder.path().join("events.txt");
    (folder, path)
}

/// Starts pacing paced, its events written to `events`.
fn start_with_events(events: &std::path::Path) {
    // SAFETY: as in `start`.
    unsafe { std::env::set_var("CUVEE_TRACE_EVENTS", events) };
    start(None);
}

/// Takes one drawable from a layer of `device` and lets it go: pacing's
/// first `nextDrawable`, which wraps the commits.
fn first_drawable(device: &ProtocolObject<dyn MTLDevice>) {
    let layer = layer(device);
    autoreleasepool(|_| {
        assert!(layer.nextDrawable().is_some(), "no drawable");
    });
}

/// Whether pacing said it wrapped the commits.
fn said_wrapped() -> bool {
    log::lines()
        .iter()
        .any(|l| l.contains("GPU times from commits of"))
}

/// Starting pacing, as the library's constructor does, makes no Metal
/// device: one made there hangs the start when another thread makes one at
/// the same time (dyld's lock and NSBundle's, taken the other way round).
/// The commits are wrapped at the first `nextDrawable`, once.
#[test]
fn the_commits_are_wrapped_at_the_first_drawable_not_at_the_start() {
    let Some((device, _queue)) = gpu() else {
        return;
    };
    start(Some("paced"));
    assert_eq!(
        pacing::testing::devices_made(),
        0,
        "a device made at the start"
    );
    assert!(!said_wrapped(), "{:#?}", log::lines());
    first_drawable(&device);
    assert_eq!(pacing::testing::devices_made(), 1);
    assert!(said_wrapped(), "{:#?}", log::lines());
    first_drawable(&device);
    assert_eq!(pacing::testing::devices_made(), 1, "wrapped again");
}

/// Every frame gets a ring slot, rendered, presented or let go, and every
/// slot comes back: none is lost, and none is handed out by Core Animation
/// in its place.
#[test]
fn paced_frames_cycle_through_the_ring_without_losing_a_slot() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let (_folder, events) = events_file();
    start_with_events(&events);
    let layer = layer(&device);
    let mut presented = Vec::new();
    for frame in 0..FRAMES {
        autoreleasepool(|_| {
            let Some(drawable) = layer.nextDrawable() else {
                panic!("frame {frame}: no drawable");
            };
            let drawable: &AnyObject = drawable.as_ref();
            assert_eq!(class(drawable), PACED, "frame {frame}");
            guard(drawable, &queue);
            if frame % DROPPED_EVERY != DROPPED_EVERY - 1 {
                present(drawable);
                presented.push(format!("{:p}", std::ptr::from_ref(drawable)));
            }
        });
    }
    // Each drawable handed out is an H with the time the game was held.
    // Each present is a D, its decision an R and its copy-out a C, in that
    // order and with times that never go back.
    let text = std::fs::read_to_string(&events).unwrap_or_default();
    let (steps, frames): (Vec<&str>, Vec<&str>) = text
        .lines()
        .partition(|l| COPY_STEPS.iter().any(|k| l.starts_with(&format!("{k} "))));
    let (held, lines): (Vec<&str>, Vec<&str>) = frames.iter().partition(|l| l.starts_with("H "));
    assert_eq!(held.len(), FRAMES, "{text}");
    assert!(
        held.iter().all(|h| h
            .split(' ')
            .nth(2)
            .and_then(|s| s.parse::<f64>().ok())
            .is_some_and(|s| s >= 0.0)),
        "{text}"
    );
    assert_eq!(lines.len(), 3 * presented.len(), "{text}");
    let mut last = 0.0;
    for (n, (ring, three)) in presented.iter().zip(lines.chunks(3)).enumerate() {
        let [d, r, c] = three else {
            panic!("frame {n}: {three:?}")
        };
        let d: Vec<&str> = d.split(' ').collect();
        let r: Vec<&str> = r.split(' ').collect();
        let c: Vec<&str> = c.split(' ').collect();
        assert_eq!((d[0], d[2], d[3]), ("D", ring.as_str(), "r"), "frame {n}");
        assert_eq!((r[0], r[1], r[2]), ("R", ring.as_str(), "P"), "frame {n}");
        assert_eq!((c[0], c[2]), ("C", ring.as_str()), "frame {n}");
        assert_ne!(
            c[3],
            ring.as_str(),
            "frame {n}: a copy names its real drawable"
        );
        let (at, copied): (f64, f64) = (d[1].parse().unwrap_or(-1.0), c[1].parse().unwrap_or(-1.0));
        assert!(
            last <= at && at <= copied,
            "frame {n}: {last} {at} {copied}"
        );
        last = copied;
    }
    // Each copy-out waited for its real drawable once (N). Its command
    // buffer, named by the ring drawable copied, was scheduled (Q) and
    // completed (B) on the GPU in order; the last may still be running.
    let of = |kind: &str| -> Vec<Vec<&str>> {
        steps
            .iter()
            .map(|l| l.split(' ').collect::<Vec<_>>())
            .filter(|f| f[0] == kind)
            .collect()
    };
    assert_eq!(of("N").len(), presented.len(), "{text}");
    let (scheduled, completed) = (of("Q"), of("B"));
    assert!(
        !completed.is_empty() && completed.len() <= scheduled.len(),
        "{text}"
    );
    assert!(scheduled.len() <= presented.len(), "{text}");
    // Each shown time (S), told by Core Animation as each copy reaches the
    // display, names a frame presented; off screen it is 0.
    let shown = of("S");
    assert!(shown.len() <= presented.len(), "{text}");
    for step in scheduled.iter().chain(&completed).chain(&shown) {
        assert!(presented.iter().any(|ring| ring == step[1]), "{step:?}");
    }
    for b in &completed {
        let times: Vec<f64> = b[2..].iter().map(|t| t.parse().unwrap_or(-1.0)).collect();
        assert!(
            0.0 < times[0] && times[0] <= times[1] && times[1] <= times[2],
            "{b:?}"
        );
    }
    let lines = log::lines();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("pacing is on: every frame")),
        "{lines:#?}"
    );
    for lost in LOST {
        assert!(
            !lines.iter().any(|l| l.contains(lost)),
            "{lost}: {lines:#?}"
        );
    }
    assert!(!layer.framebufferOnly(), "the layer was not made copyable");
}

/// A batch frame generation begins reaches the pacer, which then says why
/// it still passes frames through (off screen, no refresh is known), and
/// the events name the batch and each present's place in it.
#[test]
fn a_batch_reaches_the_pacer() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let (_folder, events) = events_file();
    start_with_events(&events);
    let layer = layer(&device);
    let next = |layer: &CAMetalLayer| {
        autoreleasepool(|_| {
            let Some(drawable) = layer.nextDrawable() else {
                panic!("no drawable");
            };
            let drawable: &AnyObject = drawable.as_ref();
            guard(drawable, &queue);
            present(drawable);
        });
    };
    next(&layer);
    let said = |line: &str| log::lines().iter().any(|l| l.contains(line));
    assert!(
        said("pacing passes frames through: no frame generation batch yet"),
        "{:#?}",
        log::lines()
    );
    // Three batches: two named by the start their evaluations saw, and one
    // evaluated late, after the next frame's start too, by its own.
    pacing::record_start(BATCH_FRAME);
    pacing::batch(pacing::seen(), 3);
    pacing::record_start(BATCH_FRAME + 1);
    pacing::batch(pacing::seen(), 3);
    pacing::record_start(BATCH_FRAME + 2);
    pacing::record_start(BATCH_FRAME + 3);
    pacing::batch(pacing::seen(), 3);
    pacing::testing::hand(0, Some(1));
    next(&layer);
    assert!(
        said("pacing passes frames through: the screen's refresh rate is not known"),
        "{:#?}",
        log::lines()
    );
    // Before the batches: no frame, no count. Then the batches, as named
    // at their encodes, each with its number, and the present after them,
    // told as the last one's first frame, at place 1 of 3 generated.
    let text = std::fs::read_to_string(&events).unwrap_or_default();
    let kinds: Vec<Vec<&str>> = text
        .lines()
        .map(|l| l.split(' ').collect())
        .filter(|f: &Vec<&str>| !["D", "C", "H"].contains(&f[0]) && !COPY_STEPS.contains(&f[0]))
        .collect();
    let [first, second, third] = [0, 1, 2].map(|later| BATCH_FRAME + later);
    let fields = |k: &Vec<&str>, from: usize| (k[0].to_string(), k[from..].join(" "));
    let got: Vec<_> = kinds
        .iter()
        .map(|k| match k[0] {
            "R" => fields(k, 4),
            _ => fields(k, 2),
        })
        .collect();
    let want = [
        ("R", "1 0 0".to_string()),
        ("G", format!("{first} 3 1 1 0 1")),
        ("G", format!("{second} 3 2 2 0 2")),
        ("G", format!("{third} 3 3 4 0 3")),
        ("V", "G 1 3".to_string()),
        ("R", format!("1 3 {third}")),
    ]
    .map(|(kind, rest)| (kind.to_string(), rest));
    assert_eq!(got, want, "{text}");
}

/// A frame of a size the layer no longer has is not shown, and the ring is
/// rebuilt for the new size.
#[test]
fn a_frame_of_an_old_size_is_not_shown_and_the_ring_follows_the_layer() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    start(None);
    let layer = layer(&device);
    autoreleasepool(|_| {
        let Some(drawable) = layer.nextDrawable() else {
            panic!("no drawable");
        };
        let drawable: &AnyObject = drawable.as_ref();
        guard(drawable, &queue);
        layer.setDrawableSize(CGSize::new(SIDE * 2.0, SIDE));
        present(drawable);
    });
    let lines = log::lines();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("was not shown, the layer being 128x64")),
        "{lines:#?}"
    );
    for frame in 0..FRAMES {
        autoreleasepool(|_| {
            let Some(drawable) = layer.nextDrawable() else {
                panic!("frame {frame}: no drawable");
            };
            let drawable: &AnyObject = drawable.as_ref();
            assert_eq!(class(drawable), PACED, "frame {frame}");
            // SAFETY: a drawable's texture is an MTLTexture.
            let width: usize = unsafe {
                let texture: Retained<AnyObject> = msg_send![drawable, texture];
                msg_send![&*texture, width]
            };
            assert_eq!(width, 128, "frame {frame}");
            guard(drawable, &queue);
            present(drawable);
        });
    }
}

/// Uncapped, Core Animation's own drawables go out, untouched.
#[test]
fn uncapped_hands_out_core_animations_drawables() {
    let Some((device, _queue)) = gpu() else {
        return;
    };
    start(Some("uncapped"));
    let layer = layer(&device);
    autoreleasepool(|_| {
        let Some(drawable) = layer.nextDrawable() else {
            panic!("no drawable");
        };
        let drawable: &AnyObject = drawable.as_ref();
        assert_ne!(class(drawable), PACED);
        assert!(drawable.class().responds_to(sel!(present)));
    });
    let lines = log::lines();
    assert!(
        lines.iter().any(|l| l.contains("pacing is on: uncapped")),
        "{lines:#?}"
    );
}

/// Paced, the layer's vsync is turned on before the first frame and again
/// whenever the layer is reset mid-run (resized, its vsync and copying
/// set back as a remade layer has them), so every copy-out flips on a
/// refresh.
#[test]
fn paced_keeps_the_layers_vsync_on_across_a_resize_and_a_reset() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    start(None);
    let layer = layer(&device);
    // As D3DMetal sets up its layers.
    layer.setDisplaySyncEnabled(false);
    let frame = |n: usize| {
        autoreleasepool(|_| {
            let Some(drawable) = layer.nextDrawable() else {
                panic!("frame {n}: no drawable");
            };
            let drawable: &AnyObject = drawable.as_ref();
            assert_eq!(class(drawable), PACED, "frame {n}");
            guard(drawable, &queue);
            present(drawable);
        });
    };
    frame(0);
    assert!(
        layer.displaySyncEnabled(),
        "vsync on before the first frame"
    );
    assert!(!layer.framebufferOnly());
    for n in 1..FRAMES {
        if n == FRAMES / 2 {
            layer.setDrawableSize(CGSize::new(SIDE * 2.0, SIDE));
            layer.setDisplaySyncEnabled(false);
            layer.setFramebufferOnly(true);
        }
        frame(n);
        assert!(layer.displaySyncEnabled(), "frame {n}");
        assert!(!layer.framebufferOnly(), "frame {n}");
    }
    let lines = log::lines();
    for told in [
        "the layer's vsync turned on",
        "a layer made copyable again: something reset it",
    ] {
        assert!(lines.iter().any(|l| l.contains(told)), "{told}: {lines:#?}");
    }
}

/// Uncapped, the layer's vsync stays as D3DMetal set it.
#[test]
fn uncapped_leaves_the_layers_vsync_alone() {
    let Some((device, _queue)) = gpu() else {
        return;
    };
    start(Some("uncapped"));
    let layer = layer(&device);
    layer.setDisplaySyncEnabled(false);
    for _ in 0..3 {
        autoreleasepool(|_| {
            let Some(drawable) = layer.nextDrawable() else {
                panic!("no drawable");
            };
            present(drawable.as_ref());
        });
    }
    assert!(!layer.displaySyncEnabled());
}

/// A value that names no mode is told, and pacing runs paced.
#[test]
fn a_mode_pacing_does_not_know_is_told_and_paced() {
    let Some((device, _queue)) = gpu() else {
        return;
    };
    start(Some("sideways"));
    let layer = layer(&device);
    autoreleasepool(|_| {
        let Some(drawable) = layer.nextDrawable() else {
            panic!("no drawable");
        };
        assert_eq!(class(drawable.as_ref()), PACED);
    });
    let lines = log::lines();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("CUVEE_MFG_PACING=sideways names no mode")),
        "{lines:#?}"
    );
}

/// How long a commit's GPU times may take to come back.
const GPU_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Commits one empty Metal 4 command buffer on `queue` and waits for it.
fn commit_four(
    device: &ProtocolObject<dyn MTLDevice>,
    queue: &ProtocolObject<dyn MTL4CommandQueue>,
) {
    use objc2_metal::{MTL4CommandBuffer, MTLSharedEvent};
    let (Some(allocator), Some(buffer), Some(event)) = (
        device.newCommandAllocator(),
        device.newCommandBuffer(),
        device.newSharedEvent(),
    ) else {
        panic!("no Metal 4 command buffer");
    };
    buffer.beginCommandBufferWithAllocator(&allocator);
    buffer.endCommandBuffer();
    let buffers = [std::ptr::NonNull::from(&*buffer)];
    // SAFETY: one ended command buffer, alive for the call.
    unsafe { queue.commit_count(std::ptr::NonNull::from(&buffers).cast(), 1) };
    queue.signalEvent_value(ProtocolObject::from_ref(&*event), 1);
    assert!(
        event.waitUntilSignaledValue_timeoutMS(1, 5_000),
        "the GPU did not finish"
    );
}

/// Commits one empty command buffer on a classic queue and waits for it.
fn commit_classic(device: &ProtocolObject<dyn MTLDevice>) {
    use objc2_metal::{MTLCommandBuffer, MTLCommandQueue};
    let Some(buffer) = device.newCommandQueue().and_then(|q| q.commandBuffer()) else {
        panic!("no command buffer");
    };
    buffer.commit();
    buffer.waitUntilCompleted();
}

/// Frame `frame`'s GPU times, once they came back.
fn gpu_times(frame: u64) -> (Option<cuvee_d3dmetal::pacing::gpu::FrameGpu>, bool) {
    let until = std::time::Instant::now() + GPU_WAIT;
    loop {
        let (gpu, waiting) = pacing::testing::gpu(frame);
        if !waiting || std::time::Instant::now() > until {
            return (gpu, waiting);
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// Both kinds of commit give a real frame its GPU times; pacing's own
/// commits are no frame's work.
#[test]
fn commits_give_each_real_frame_its_gpu_times() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    start(Some("paced"));
    first_drawable(&device);
    let said = log::lines();
    assert!(
        said.iter()
            .any(|l| l.contains("GPU times from commits of") && !l.contains("Metal 4 queue none")),
        "{said:?}"
    );
    // Untimed until the game uses Reflex; the frame across the switch and
    // the next may be only partly counted, so they get no times either.
    autoreleasepool(|_| commit_four(&device, &queue));
    pacing::testing::presented(0);
    assert_eq!(gpu_times(0), (None, false), "a commit timed without Reflex");
    autoreleasepool(|_| commit_four(&device, &queue));
    pacing::testing::low_latency(true);
    autoreleasepool(|_| commit_four(&device, &queue));
    pacing::testing::presented(100);
    autoreleasepool(|_| commit_four(&device, &queue));
    pacing::testing::presented(101);
    for frame in [100, 101] {
        assert_eq!(
            gpu_times(frame),
            (None, false),
            "frame {frame} after the switch timed"
        );
    }
    autoreleasepool(|_| {
        commit_classic(&device);
        commit_four(&device, &queue);
    });
    pacing::testing::presented(1);
    let (gpu, waiting) = gpu_times(1);
    assert!(!waiting, "frame 1 still waits for its GPU times");
    let Some(gpu) = gpu else {
        panic!("frame 1 has no GPU times");
    };
    assert!(gpu.start > 0.0 && gpu.end >= gpu.start, "{gpu:?}");
    assert!(
        gpu.active >= 0.0 && gpu.active <= gpu.end - gpu.start,
        "{gpu:?}"
    );

    autoreleasepool(|_| pacing::testing::own(|| commit_classic(&device)));
    pacing::testing::presented(2);
    assert_eq!(gpu_times(2), (None, false), "pacing's own commit counted");

    autoreleasepool(|_| commit_four(&device, &queue));
    pacing::testing::presented(3);
    let (gpu, _) = gpu_times(3);
    assert!(gpu.is_some_and(|g| g.frame_time.is_none()), "{gpu:?}");

    // Switched off mid-frame: that frame and the next untimed, as the
    // switch's; the one after has no timed buffer at all.
    autoreleasepool(|_| commit_four(&device, &queue));
    pacing::testing::low_latency(false);
    for frame in 4..=6 {
        autoreleasepool(|_| commit_four(&device, &queue));
        pacing::testing::presented(frame);
    }
    for frame in [4, 5] {
        assert_eq!(
            gpu_times(frame),
            (None, false),
            "frame {frame} after the switch timed"
        );
    }
    assert_eq!(
        gpu_times(6),
        (None, false),
        "a commit timed after Reflex went off"
    );
}

/// Commits timed each way by the cost check.
const COST_COMMITS: usize = 20_000;
/// What the wrapper may add to a commit while the game uses Reflex:
/// seconds. Metal's own handler registration is the cost (measured +4.7 to
/// +5.7 µs a Metal 4 commit, +2.5 to +2.8 classic); a marker per queue
/// instead misses the frame's GPU start by up to 10 ms. About 8 commits a
/// frame make some 45 µs, under 0.3 % of a 60 fps frame.
const COST_BUDGET: f64 = 7e-6;
/// What it may add while the game does not: a game without Reflex pays
/// nothing, only the check of a flag. Six ticks of the 41.67 ns clock, as
/// the medians drift up to 0.17 µs between runs.
const COST_OFF_BUDGET: f64 = 0.25e-6;

/// The median time `commit` took over [`COST_COMMITS`] calls, each after
/// `prepare` and before `finish`, which are not timed.
fn median_commit(
    mut prepare: impl FnMut(),
    mut commit: impl FnMut(),
    mut finish: impl FnMut(),
) -> f64 {
    let mut times: Vec<f64> = (0..COST_COMMITS)
        .map(|_| {
            prepare();
            let before = std::time::Instant::now();
            commit();
            let took = before.elapsed().as_secs_f64();
            finish();
            took
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times
        .get(COST_COMMITS / 2)
        .copied()
        .unwrap_or(f64::INFINITY)
}

/// The wrapper's cost per commit, Metal 4's and the classic queue's: the
/// median commit with it less the median without, with Reflex off and on.
#[test]
#[ignore = "timed: run alone on a quiet Mac with `cargo nextest run --run-ignored only -E 'test(commit_wrapper)'`"]
fn commit_wrapper_costs_nothing_without_reflex_and_its_budget_with() {
    use objc2_metal::{
        MTL4CommandAllocator, MTL4CommandBuffer, MTLCommandBuffer, MTLCommandQueue, MTLSharedEvent,
    };
    let Some((device, queue)) = gpu() else {
        return;
    };
    let (Some(allocator), Some(buffer), Some(event), Some(classic)) = (
        device.newCommandAllocator(),
        device.newCommandBuffer(),
        device.newSharedEvent(),
        device.newCommandQueue(),
    ) else {
        panic!("no Metal 4 command buffer");
    };
    let mut signalled = 0;
    let mut four = || {
        median_commit(
            || {
                buffer.beginCommandBufferWithAllocator(&allocator);
                buffer.endCommandBuffer();
            },
            || {
                let buffers = [std::ptr::NonNull::from(&*buffer)];
                // SAFETY: one ended command buffer, alive for the call.
                unsafe { queue.commit_count(std::ptr::NonNull::from(&buffers).cast(), 1) };
            },
            || {
                signalled += 1;
                queue.signalEvent_value(ProtocolObject::from_ref(&*event), signalled);
                assert!(event.waitUntilSignaledValue_timeoutMS(signalled, 5_000));
                allocator.reset();
            },
        )
    };
    let pending = std::cell::RefCell::new(None);
    let old = || {
        autoreleasepool(|_| {
            median_commit(
                || *pending.borrow_mut() = classic.commandBuffer(),
                || {
                    if let Some(buffer) = &*pending.borrow() {
                        buffer.commit();
                    }
                },
                || {
                    if let Some(buffer) = pending.borrow_mut().take() {
                        buffer.waitUntilCompleted();
                    }
                },
            )
        })
    };
    let (four_bare, old_bare) = (four(), old());
    start(Some("paced"));
    first_drawable(&device);
    let (four_off, old_off) = (four(), old());
    pacing::testing::low_latency(true);
    let (four_on, old_on) = (four(), old());
    let us = |t: f64| t * 1e6;
    let said = format!(
        "Metal 4 {:.2} µs bare, {:.2} wrapped with Reflex off, {:.2} on; classic {:.2}, {:.2}, {:.2}",
        us(four_bare),
        us(four_off),
        us(four_on),
        us(old_bare),
        us(old_off),
        us(old_on)
    );
    eprintln!("{said}");
    assert!(four_off - four_bare < COST_OFF_BUDGET, "{said}");
    assert!(old_off - old_bare < COST_OFF_BUDGET, "{said}");
    assert!(four_on - four_bare < COST_BUDGET, "{said}");
    assert!(old_on - old_bare < COST_BUDGET, "{said}");
}

/// About how long Metal holds a Metal 4 queue's wait for an event value
/// nothing signals before giving it up, in seconds: 3.99 to 4.00 in every
/// freeze of a game's trace. Measured, not documented by Apple.
const METAL_GIVES_UP: f64 = 4.0;
/// How far from [`METAL_GIVES_UP`] a measured give-up may land: a loaded
/// GPU or a slow wake adds tens of milliseconds, never a second.
const GIVE_UP_SLACK: f64 = 0.5;
/// The longest the frames after a passed-over slot may take to be copied
/// out, in seconds: far under [`METAL_GIVES_UP`], so a wait Metal gave up
/// fails the test, and far over a copy-out's milliseconds.
const COPIED_SOON: f64 = 1.5;

/// Commits one empty Metal 4 command buffer on `queue` and returns how
/// long the queue took to reach it, waiting up to `most` seconds.
fn time_to_commit(
    device: &ProtocolObject<dyn MTLDevice>,
    queue: &ProtocolObject<dyn MTL4CommandQueue>,
    most: f64,
) -> Option<f64> {
    use objc2_metal::{MTL4CommandBuffer, MTLSharedEvent};
    let (Some(allocator), Some(buffer), Some(done)) = (
        device.newCommandAllocator(),
        device.newCommandBuffer(),
        device.newSharedEvent(),
    ) else {
        panic!("no Metal 4 command buffer");
    };
    buffer.beginCommandBufferWithAllocator(&allocator);
    buffer.endCommandBuffer();
    let buffers = [std::ptr::NonNull::from(&*buffer)];
    let start = std::time::Instant::now();
    // SAFETY: one ended command buffer, alive for the call.
    unsafe { queue.commit_count(std::ptr::NonNull::from(&buffers).cast(), 1) };
    queue.signalEvent_value(ProtocolObject::from_ref(&*done), 1);
    let ms = (most * 1e3) as u64;
    done.waitUntilSignaledValue_timeoutMS(1, ms)
        .then(|| start.elapsed().as_secs_f64())
}

/// Metal gives up a Metal 4 queue's wait for a value nothing signals after
/// about 4 s and runs what was committed behind it: the length of the
/// freezes a ring slot handed out with such a value made.
#[test]
fn metal_gives_up_a_wait_nothing_signals_after_about_four_seconds() {
    use objc2_metal::MTLSharedEvent;
    let Some((device, queue)) = gpu() else {
        return;
    };
    let Some(never) = device.newSharedEvent() else {
        panic!("no shared event");
    };
    queue.waitForEvent_value(ProtocolObject::from_ref(&*never), 1);
    let waited = time_to_commit(&device, &queue, 2.0 * METAL_GIVES_UP);
    let Some(waited) = waited else {
        panic!("Metal held the wait past {} s", 2.0 * METAL_GIVES_UP);
    };
    assert!(
        (waited - METAL_GIVES_UP).abs() < GIVE_UP_SLACK,
        "the queue went on after {waited:.3} s"
    );
    assert_eq!(never.signaledValue(), 0, "nothing signalled the value");
}

/// How many copy-outs completed (`B` events), once `count` have or
/// `most` seconds passed.
fn copies_completed(events: &std::path::Path, count: usize, most: f64) -> usize {
    let until = std::time::Instant::now() + std::time::Duration::from_secs_f64(most);
    loop {
        let text = std::fs::read_to_string(events).unwrap_or_default();
        let done = text.lines().filter(|l| l.starts_with("B ")).count();
        if done >= count || std::time::Instant::now() > until {
            return done;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// Replaces the method `selector` of `object`'s class with `ours`, of the
/// method's own type, for the rest of the test; what it replaced comes back.
fn replace(object: &AnyObject, selector: Sel, ours: Imp) -> Imp {
    let Some(method) = object.class().instance_method(selector) else {
        panic!("{} has no {selector}", class(object));
    };
    // SAFETY: the callers give a function that takes and returns what the
    // method does.
    unsafe { method.set_implementation(ours) }
}

/// Has the next command buffer pacing asks for end as one that fails on the
/// GPU does: the signal encoded into it never comes, and its status says it
/// failed. Metal has no call that makes the GPU fail, and memory let go
/// before the commit is not refused every time.
fn fail_next_copy(device: &ProtocolObject<dyn MTLDevice>) {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use objc2_metal::{MTLCommandBufferStatus, MTLCommandQueue};

    type Make =
        unsafe extern "C-unwind" fn(&ProtocolObject<dyn MTLCommandQueue>, Sel) -> *mut AnyObject;
    type Signal = unsafe extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject, u64);
    type Status = unsafe extern "C-unwind" fn(&AnyObject, Sel) -> MTLCommandBufferStatus;

    /// Metal's own methods.
    static MAKE: OnceLock<Imp> = OnceLock::new();
    static SIGNAL: OnceLock<Imp> = OnceLock::new();
    static STATUS: OnceLock<Imp> = OnceLock::new();
    /// Whether the next command buffer made is the one to fail, and that
    /// one's address once made.
    static NEXT: AtomicBool = AtomicBool::new(false);
    static FAILS: AtomicUsize = AtomicUsize::new(0);

    fn fails(buffer: &AnyObject) -> bool {
        std::ptr::from_ref(buffer).addr() == FAILS.load(Ordering::Acquire)
    }

    unsafe extern "C-unwind" fn make(
        queue: &ProtocolObject<dyn MTLCommandQueue>,
        selector: Sel,
    ) -> *mut AnyObject {
        let Some(theirs) = MAKE.get() else {
            panic!("no commandBuffer to call");
        };
        // SAFETY: Metal's own method, with its own arguments; what it gives
        // is an object or nil.
        let (made, kept) = unsafe {
            let made = std::mem::transmute::<Imp, Make>(*theirs)(queue, selector);
            (made, Retained::retain(made))
        };
        if NEXT.swap(false, Ordering::AcqRel) {
            FAILS.store(made.addr(), Ordering::Release);
            // Kept for good: no other command buffer gets its address.
            std::mem::forget(kept);
        }
        made
    }

    unsafe extern "C-unwind" fn signal(
        buffer: &AnyObject,
        selector: Sel,
        event: *mut AnyObject,
        value: u64,
    ) {
        if let Some(theirs) = SIGNAL.get()
            && !fails(buffer)
        {
            // SAFETY: Metal's own method, with its own arguments.
            unsafe { std::mem::transmute::<Imp, Signal>(*theirs)(buffer, selector, event, value) };
        }
    }

    unsafe extern "C-unwind" fn status(
        buffer: &AnyObject,
        selector: Sel,
    ) -> MTLCommandBufferStatus {
        let Some(theirs) = STATUS.get() else {
            panic!("no status to call");
        };
        // SAFETY: Metal's own method, with its own arguments.
        let status = unsafe { std::mem::transmute::<Imp, Status>(*theirs)(buffer, selector) };
        if fails(buffer) && status == MTLCommandBufferStatus::Completed {
            MTLCommandBufferStatus::Error
        } else {
            status
        }
    }

    let Some(queue) = device.newCommandQueue() else {
        panic!("no queue");
    };
    let Some(buffer) = queue.commandBuffer() else {
        panic!("no command buffer");
    };
    // SAFETY: a function pointer as the runtime's type for one, called only
    // as its own type.
    let (make, signal, status) = unsafe {
        (
            std::mem::transmute::<Make, Imp>(make),
            std::mem::transmute::<Signal, Imp>(signal),
            std::mem::transmute::<Status, Imp>(status),
        )
    };
    let _ = MAKE.set(replace(queue.as_ref(), sel!(commandBuffer), make));
    let _ = SIGNAL.set(replace(
        buffer.as_ref(),
        sel!(encodeSignalEvent:value:),
        signal,
    ));
    let _ = STATUS.set(replace(buffer.as_ref(), sel!(status), status));
    NEXT.store(true, Ordering::Release);
}

/// Shows a frame, then has `lose` take one whose command buffer fails on the
/// GPU, then shows more than the ring has slots, so the failed one's is used
/// again: they are all copied out, `copied` in all, and one failure is said.
fn a_failure_stops_no_other_frame(copied: usize, lose: impl FnOnce(&CAMetalLayer, &Queue)) {
    const AFTER: usize = 8;
    let Some((device, queue)) = gpu() else {
        return;
    };
    let (_folder, events) = events_file();
    start_with_events(&events);
    let layer = layer(&device);
    draw(&layer, &queue);
    fail_next_copy(&device);
    lose(&layer, &queue);
    for _ in 0..AFTER {
        draw(&layer, &queue);
    }
    let done = copies_completed(&events, copied + AFTER, COPIED_SOON);
    let failed: Vec<String> = log::lines()
        .into_iter()
        .filter(|l| l.contains("failed on the GPU"))
        .collect();
    assert_eq!(done, copied + AFTER, "copy-outs still wait; {failed:#?}");
    assert_eq!(failed.len(), 1, "{failed:#?}");
}

/// A copy-out that fails on the GPU loses its own frame alone. Metal signals
/// nothing from a command buffer that failed, and the frame its slot is used
/// for next and the copy-out after it wait for that signal.
#[test]
fn a_copy_out_that_fails_on_the_gpu_stops_no_other_frame() {
    a_failure_stops_no_other_frame(2, |layer, queue| draw(layer, queue));
}

/// The same for a frame let go without a present, whose slot is freed by a
/// command buffer of its own.
#[test]
fn a_frame_let_go_whose_command_buffer_fails_stops_no_other_frame() {
    a_failure_stops_no_other_frame(1, |layer, queue| {
        autoreleasepool(|_| {
            let Some(drawable) = layer.nextDrawable() else {
                panic!("no drawable");
            };
            guard(drawable.as_ref(), queue);
        });
    });
}

/// A refill's extra frame takes a slot whose last copy-out is done and
/// passes over one whose copy-out still runs on the GPU, which keeps its
/// next use: the frames after render at once, not after Metal gives up a
/// wait for a value nothing signals.
#[test]
fn an_extra_frame_passes_over_a_slot_whose_copy_out_still_runs() {
    use objc2_metal::MTLSharedEvent;
    let Some((device, queue)) = gpu() else {
        return;
    };
    let (_folder, events) = events_file();
    start_with_events(&events);
    let layer = layer(&device);
    // D3DMetal's queue held at a gate: the first frame's render, and so
    // its copy-out, committed at its present, wait for it.
    let (Some(held), Some(gate)) = (device.newMTL4CommandQueue(), device.newSharedEvent()) else {
        panic!("no Metal 4 queue");
    };
    held.waitForEvent_value(ProtocolObject::from_ref(&*gate), 1);
    let next = |queue: &ProtocolObject<dyn MTL4CommandQueue>| {
        autoreleasepool(|_| {
            let Some(drawable) = layer.nextDrawable() else {
                panic!("no drawable");
            };
            let drawable: &AnyObject = drawable.as_ref();
            assert_eq!(class(drawable), PACED);
            guard(drawable, queue);
            present(drawable);
        });
    };
    next(&held);
    let kept = pacing::testing::keep_extra();
    let kept_slot = pacing::testing::extra_slot();
    // Slot 0 is free but its copy-out still runs: none is ready.
    let unready = pacing::testing::keep_extra();
    // Slot 0 handed out too, rendered behind the gate: none is free.
    let taken = autoreleasepool(|_| layer.nextDrawable());
    let Some(taken) = taken else {
        panic!("no drawable");
    };
    guard(taken.as_ref(), &held);
    let full = pacing::testing::keep_extra();
    // Both let go unshown, as a game may.
    drop(taken);
    pacing::testing::drop_extra();
    gate.setSignaledValue(1);
    // Every slot in turn, the held one first.
    let after = 3;
    for _ in 0..after {
        next(&queue);
    }
    let start = std::time::Instant::now();
    let done = copies_completed(&events, 1 + after, COPIED_SOON);
    assert_eq!(
        done,
        1 + after,
        "copy-outs still waiting after {:.3} s",
        start.elapsed().as_secs_f64()
    );
    assert!(
        kept,
        "the second slot was free and ready: {:#?}",
        log::lines()
    );
    assert_eq!(
        kept_slot,
        Some(1),
        "the ready slot is kept, not the busy one"
    );
    assert!(!unready && !full, "{:#?}", log::lines());
    let said = |line: &str| log::lines().iter().any(|l| l.contains(line));
    assert!(said("no slot ready for a refill's extra frame"));
    assert!(said("no slot free for a refill's extra frame"));
    let lost: Vec<String> = log::lines()
        .into_iter()
        .filter(|l| LOST.iter().any(|lost| l.contains(lost)))
        .collect();
    assert!(lost.is_empty(), "{lost:#?}");
}

/// Takes `layer`'s next drawable, guards it on `queue` and presents it, as
/// D3DMetal does a frame.
fn draw(layer: &CAMetalLayer, queue: &ProtocolObject<dyn MTL4CommandQueue>) {
    autoreleasepool(|_| {
        let Some(drawable) = layer.nextDrawable() else {
            panic!("no drawable");
        };
        let drawable: &AnyObject = drawable.as_ref();
        guard(drawable, queue);
        present(drawable);
    });
}

/// The newest batch's frames as D3DMetal hands them over at 4x: its three
/// generated ones, then its real one.
const WHOLE: [Option<u32>; 4] = [Some(1), Some(2), Some(3), None];

/// Draws and presents `frames` of the newest batch on `layer`, each handed
/// over for its present, None for the real one.
fn draw_batch(
    layer: &CAMetalLayer,
    queue: &ProtocolObject<dyn MTL4CommandQueue>,
    frames: &[Option<u32>],
) {
    draw_older(0, layer, queue, frames);
}

/// [`draw_batch`] of the batch `older` before the newest.
fn draw_older(
    older: u64,
    layer: &CAMetalLayer,
    queue: &ProtocolObject<dyn MTL4CommandQueue>,
    frames: &[Option<u32>],
) {
    for &index in frames {
        pacing::testing::hand(older, index);
        draw(layer, queue);
    }
}

/// Pacing's key for `layer`: its address.
fn key(layer: &CAMetalLayer) -> usize {
    std::ptr::from_ref(layer) as usize
}

/// The place and the count of generated frames the pacer gave each present
/// since the last batch began, in order.
fn places(events: &std::path::Path) -> Vec<String> {
    let text = std::fs::read_to_string(events).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    let from = lines.iter().rposition(|l| l.starts_with("G ")).unwrap_or(0);
    lines[from..]
        .iter()
        .map(|l| l.split(' ').collect::<Vec<_>>())
        .filter(|f| f[0] == "R")
        .map(|f| f[4..6].join(" of "))
        .collect()
}

/// Copies nothing into the kept extra frame, as the generator copies its
/// phase with the batch's last index.
fn copy_extra() {
    let copied = pacing::copy_extra(|_, _| Ok::<(), ()>(()));
    assert_eq!(copied, Some(Ok(())), "{:#?}", log::lines());
}

/// Reports a batch of three generated frames, refilled, as the generator
/// does up to its last index: its extra frame's slot kept, its encodes,
/// and the extra frame copied.
fn refilled_batch() {
    pacing::record_start(BATCH_FRAME);
    pacing::batch(pacing::seen(), 3);
    assert!(pacing::testing::keep_extra(), "{:#?}", log::lines());
    assert!(pacing::testing::refilled());
    pacing::encoded();
    pacing::encoded();
    copy_extra();
}

/// A game's first layer is replaced as it starts. A refilled batch's extra
/// frame is kept on the layer drawn on and presented there after the
/// batch's last generated frame, so the batch's real frame is its fifth
/// present: kept on the first layer, the layer in use would wait for a
/// present that never comes and count every batch after a present late.
#[test]
fn a_refills_extra_frame_is_presented_on_the_layer_drawn_on() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let (_folder, events) = events_file();
    start_with_events(&events);
    let (first, second) = (layer(&device), layer(&device));
    // The first layer shows a frame and is drawn on no more.
    draw(&first, &queue);
    draw(&second, &queue);
    refilled_batch();
    assert_eq!(pacing::testing::extra_layer(), Some(key(&second)));
    draw_batch(&second, &queue, &WHOLE);
    assert_eq!(
        places(&events),
        ["1 of 4", "2 of 4", "3 of 4", "4 of 4", "5 of 4"],
        "{:#?}",
        log::lines()
    );
    let done = copies_completed(&events, 7, COPIED_SOON);
    assert_eq!(done, 7, "the extra frame is copied out too");
}

/// An extra frame let go before its turn does not come: the batch ends on
/// its real frame, its fourth present, and the batch after is counted from
/// its own first present.
#[test]
fn a_refill_whose_extra_frame_is_let_go_ends_on_its_real_frame() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let (_folder, events) = events_file();
    start_with_events(&events);
    let layer = layer(&device);
    draw(&layer, &queue);
    refilled_batch();
    pacing::testing::drop_extra();
    draw_batch(&layer, &queue, &WHOLE);
    assert_eq!(
        places(&events),
        ["1 of 4", "2 of 4", "3 of 4", "4 of 3"],
        "{:#?}",
        log::lines()
    );
    let said = |line: &str| log::lines().iter().any(|l| l.contains(line));
    assert!(
        said("a refill's extra frame was not there to present"),
        "{:#?}",
        log::lines()
    );
    pacing::batch(pacing::seen(), 3);
    pacing::encoded();
    pacing::encoded();
    draw_batch(&layer, &queue, &WHOLE);
    assert_eq!(places(&events), ["1 of 3", "2 of 3", "3 of 3", "4 of 3"]);
}

/// Switched off, frame generation can leave a refilled batch made that is
/// never presented. Its extra frame is a picture of then: it is let go
/// rather than shown among the plain frames that follow.
#[test]
fn a_refilled_batch_that_never_comes_shows_no_extra_frame() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let (_folder, events) = events_file();
    start_with_events(&events);
    let layer = layer(&device);
    draw(&layer, &queue);
    pacing::record_start(BATCH_FRAME);
    pacing::batch(pacing::seen(), 3);
    draw_batch(&layer, &queue, &WHOLE);
    refilled_batch();
    let presents = || {
        let text = std::fs::read_to_string(&events).unwrap_or_default();
        text.lines().filter(|l| l.starts_with("D ")).count()
    };
    let before = presents();
    for _ in 0..MOST_PLAIN {
        draw(&layer, &queue);
    }
    assert!(
        pacing::testing::extra_slot().is_some(),
        "the batch may still come"
    );
    // One more, and it does not.
    draw(&layer, &queue);
    assert_eq!(pacing::testing::extra_slot(), None, "its slot is free");
    draw(&layer, &queue);
    assert_eq!(presents() - before, MOST_PLAIN as usize + 2);
    let places = places(&events);
    assert!(
        places[..=MOST_PLAIN as usize]
            .iter()
            .all(|p| p.starts_with("0 of ")),
        "{places:?}"
    );
}

/// An extra frame is presented in its own batch alone: asked for the batch
/// after before this one's came, it is that one's, and this one ends on its
/// real frame.
#[test]
fn an_extra_frame_is_presented_in_its_own_batch() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let (_folder, events) = events_file();
    start_with_events(&events);
    let layer = layer(&device);
    draw(&layer, &queue);
    // A batch for the ring to grow to the slots of 4x.
    pacing::batch(pacing::seen(), FOUR_X);
    draw_batch(&layer, &queue, &WHOLE);
    refilled_batch();
    refilled_batch();
    draw_older(1, &layer, &queue, &WHOLE);
    draw_batch(&layer, &queue, &WHOLE);
    assert_eq!(
        places(&events),
        [
            "1 of 4", "2 of 4", "3 of 4", "4 of 3", "1 of 4", "2 of 4", "3 of 4", "4 of 4",
            "5 of 4"
        ],
        "{:#?}",
        log::lines()
    );
    let said = |line: &str| log::lines().iter().any(|l| l.contains(line));
    assert!(
        said("a refill's extra frame was not there to present"),
        "{:#?}",
        log::lines()
    );
}

/// An extra frame whose batch is over, as frame generation is let go or
/// another layer is drawn on, is not shown, and gives its slot back at the
/// next present: kept, it held a frame's memory and the layer left with it.
#[test]
fn an_extra_frame_of_a_batch_that_is_over_gives_its_slot_back() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let (_folder, events) = events_file();
    start_with_events(&events);
    let (first, second) = (layer(&device), layer(&device));
    for moves in [false, true] {
        draw(&first, &queue);
        refilled_batch();
        draw_batch(&first, &queue, &WHOLE[..1]);
        assert_eq!(pacing::testing::extra_layer(), Some(key(&first)));
        let next = if moves {
            &second
        } else {
            pacing::ended();
            &first
        };
        draw(next, &queue);
        assert_eq!(pacing::testing::extra_layer(), None, "moves {moves}");
        assert_eq!(places(&events), ["1 of 4", "1 of 0"], "moves {moves}");
    }
}

/// The batches are the layer's D3DMetal draws on: another layer is told
/// nothing of them, and a layer left is told its batch ended.
#[test]
fn batches_go_to_the_layer_drawn_on_alone() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let (_folder, events) = events_file();
    start_with_events(&events);
    let (first, second) = (layer(&device), layer(&device));
    draw(&first, &queue);
    draw(&second, &queue);
    pacing::record_start(BATCH_FRAME);
    pacing::batch(pacing::seen(), 3);
    // The batch's first frame; then the first layer, which knows of no
    // batch; then the second again, whose batch ended when it was left.
    draw_batch(&second, &queue, &WHOLE[..1]);
    draw(&first, &queue);
    draw(&second, &queue);
    assert_eq!(
        places(&events),
        ["1 of 3", "1 of 0", "1 of 0"],
        "{:#?}",
        log::lines()
    );
    let said = |line: &str| log::lines().iter().any(|l| l.contains(line));
    assert!(
        said("D3DMetal draws on another layer"),
        "{:#?}",
        log::lines()
    );
}

/// Generated frames of a 4x batch: enough to drain.
const FOUR_X: u32 = 3;
/// Generated frames of a 2x batch: drained, only its real frame is left.
const TWO_X: u32 = 1;

/// A fixed display's refresh, in seconds: 144 Hz.
const REFRESH: f64 = 1.0 / 144.0;

/// A time on pacing's clock, in seconds, later than any slot the test's own
/// presents are placed at.
const LONG_AFTER: f64 = 1e9;

/// A drain asked of a batch too short for it retimes nothing, and the
/// pacer is told, so it asks the batch after.
#[test]
fn a_batch_too_short_to_drain_is_not_retimed_and_the_next_is_asked() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    start(None);
    // The drain reads lateness in refreshes, so it needs the screen's.
    pacing::testing::screen(REFRESH);
    let layer = layer(&device);
    draw(&layer, &queue);
    // Frames shown a second after their refresh, as many as a round
    // starts from: deeper than any floor.
    for _ in 0..STEADY {
        pacing::testing::shown(key(&layer), LONG_AFTER + 1.0, LONG_AFTER, 0.0);
    }
    pacing::batch(pacing::seen(), TWO_X);
    assert_eq!(pacing::asked(TWO_X), Ask::Nothing, "too short to drain");
    draw(&layer, &queue);
    pacing::batch(pacing::seen(), FOUR_X);
    assert_eq!(pacing::asked(FOUR_X), Ask::Drain, "the next is asked");
}

/// The fields of each event of `kind`, in order.
fn events_of(events: &std::path::Path, kind: &str) -> Vec<Vec<String>> {
    let text = std::fs::read_to_string(events).unwrap_or_default();
    text.lines()
        .map(|l| l.split(' ').map(str::to_owned).collect::<Vec<_>>())
        .filter(|f| f[0] == kind)
        .collect()
}

/// macOS tells nothing of a screen that takes fewer frames than it
/// refreshes, but frames ready long before are shown late there: pacing goes
/// by what the screen takes, and says so. Frames whose copy-outs' ends are
/// not told show nothing.
#[test]
fn a_screen_that_takes_fewer_frames_than_told_is_found_out() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let (_folder, events) = events_file();
    start_with_events(&events);
    pacing::testing::screen(REFRESH);
    let layer = layer(&device);
    draw(&layer, &queue);
    let line =
        "pacing goes by 72.0 frames a second: the screen takes no more of its 144.0 refreshes";
    let said = || log::lines().iter().filter(|l| *l == line).count();
    let mut at = LONG_AFTER;
    for (told, times) in [(false, 0), (true, 1)] {
        for _ in 0..2 * WATCHED {
            let ready = if told { at - 1.5 * REFRESH } else { 0.0 };
            at += 2.0 * REFRESH;
            pacing::testing::shown(key(&layer), at, at, ready);
        }
        assert_eq!(said(), times, "{:#?}", log::lines());
    }
    let paced_by: Vec<String> = events_of(&events, "F")
        .into_iter()
        .map(|f| f[2].clone())
        .collect();
    let refreshes = [REFRESH, 2.0 * REFRESH].map(|refresh| format!("{refresh:.7}"));
    assert_eq!(paced_by, refreshes);
}

/// Core Animation's presented handlers, called when the test says. On a
/// screen a frame that waits for others is shown long after its copy-out is
/// done; off screen it is told just before that is.
mod told_later {
    use std::ptr::NonNull;
    use std::sync::{Mutex, PoisonError};

    use block2::{Block, RcBlock};
    use objc2::Message;
    use objc2_metal::MTLDrawable;

    use super::{CAMetalLayer, Imp, ProtocolObject, Retained, Sel, autoreleasepool, replace, sel};

    type Shown = ProtocolObject<dyn MTLDrawable>;
    type Handler = dyn Fn(NonNull<Shown>);
    type Add = unsafe extern "C-unwind" fn(&Shown, Sel, *mut Block<Handler>);

    /// A handler and the drawable it was added to.
    struct Kept(Retained<Shown>, RcBlock<Handler>);

    // SAFETY: Core Animation calls its handlers on a thread of its own, so
    // pacing's may be called and let go on any; so may a drawable.
    unsafe impl Send for Kept {}

    static KEPT: Mutex<Vec<Kept>> = Mutex::new(Vec::new());

    unsafe extern "C-unwind" fn add(drawable: &Shown, _: Sel, handler: *mut Block<Handler>) {
        // SAFETY: the caller gives a block of the handler's type.
        let Some(handler) = (unsafe { RcBlock::copy(handler) }) else {
            panic!("no handler");
        };
        let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
        kept.push(Kept(drawable.retain(), handler));
    }

    /// Keeps the handlers added to the drawables of layers like `layer`,
    /// from before pacing starts.
    pub(super) fn install(layer: &CAMetalLayer) {
        // SAFETY: a function pointer as the runtime's type for one, called
        // only as its own type.
        let add = unsafe { std::mem::transmute::<Add, Imp>(add) };
        autoreleasepool(|_| {
            let Some(drawable) = layer.nextDrawable() else {
                panic!("no drawable");
            };
            replace(drawable.as_ref(), sel!(addPresentedHandler:), add);
        });
    }

    /// Calls the handlers kept, how many there were.
    pub(super) fn tell() -> usize {
        let kept = std::mem::take(&mut *KEPT.lock().unwrap_or_else(PoisonError::into_inner));
        for Kept(drawable, handler) in &kept {
            handler.call((NonNull::from(&**drawable),));
        }
        kept.len()
    }
}

/// How long a frame waited for the display is told by when its copy-out
/// ended: each is told shown with the end of its own.
#[test]
fn a_frame_shown_is_told_with_the_end_of_its_copy_out() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let (_folder, events) = events_file();
    let layer = layer(&device);
    told_later::install(&layer);
    start_with_events(&events);
    for done in 1..=3 {
        draw(&layer, &queue);
        assert_eq!(copies_completed(&events, done, COPIED_SOON), done);
        assert_eq!(told_later::tell(), 1);
    }
    let ends = |kind: &str| -> Vec<(String, String)> {
        events_of(&events, kind)
            .into_iter()
            .map(|f| (f[1].clone(), f[3].clone()))
            .collect()
    };
    // Each copy-out: its ring drawable and its end on the GPU.
    let done = ends("B");
    assert!(done.iter().all(|(_, end)| end != "0.0000000"), "{done:?}");
    assert_eq!(ends("S"), done);
}

/// What a layer's pacer asked of the next batch is asked no longer once
/// another layer is drawn on: the batch is that layer's.
#[test]
fn a_layer_left_asks_nothing_of_the_next_batch() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    start(None);
    let (first, second) = (layer(&device), layer(&device));
    draw(&first, &queue);
    pacing::testing::ask(Ask::Drain);
    draw(&first, &queue);
    assert_eq!(
        pacing::asked(FOUR_X),
        Ask::Drain,
        "the same layer's ask stands"
    );
    pacing::testing::ask(Ask::Drain);
    draw(&second, &queue);
    assert_eq!(pacing::asked(FOUR_X), Ask::Nothing);
}

/// How long a layer let go may take to be forgotten, in seconds: its last
/// frames' copy-outs hold it until the GPU has done them.
const FORGOTTEN_SOON: f64 = 5.0;

/// Layers made and let go in [`a_layer_the_game_lets_go_is_forgotten`]:
/// several, so one held elsewhere does not hide the others.
const LAYERS_LET_GO: usize = 6;

/// A layer the game lets go is let go by pacing too, with its ring: a
/// game that remakes its window's layer at every change of mode would
/// otherwise keep every ring it ever had.
#[test]
fn a_layer_the_game_lets_go_is_forgotten() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    start(None);
    // Core Animation holds a layer changed on this thread until its
    // transaction is flushed, which a run loop does in a game.
    let flush = || {
        // SAFETY: CATransaction's class method flush takes no argument.
        let () = unsafe { msg_send![objc2::class!(CATransaction), flush] };
    };
    for _ in 0..LAYERS_LET_GO {
        autoreleasepool(|_| draw(&layer(&device), &queue));
    }
    let kept = layer(&device);
    let until = std::time::Instant::now() + std::time::Duration::from_secs_f64(FORGOTTEN_SOON);
    // The look at one layer's screen waits on the main queue, which no
    // test runs, and holds that layer: the layer kept, and at most it.
    let most = 2;
    loop {
        flush();
        draw(&kept, &queue);
        if pacing::testing::layers() <= most || std::time::Instant::now() > until {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let layers = pacing::testing::layers();
    assert!(layers <= most, "{layers} layers kept: {:#?}", log::lines());
}

/// The longest the state is held in
/// [`a_frame_shown_while_the_state_is_held_does_not_wait_for_it`] when
/// nothing lets it go, in seconds: far longer than a handler takes, so a
/// handler that returns only then waited for the state.
const HELD_MOST: f64 = 2.0;

/// Core Animation calls a presented handler holding a lock of the layer's,
/// which a thread holding pacing's state waits for when it sets the layer
/// up again. The handler does not wait for the state, or both threads
/// would stop for good; its frame is taken in when the state is let go.
#[test]
fn a_frame_shown_while_the_state_is_held_does_not_wait_for_it() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    start(None);
    let layer = layer(&device);
    draw(&layer, &queue);
    let (holds, held) = std::sync::mpsc::channel();
    let (done, go) = std::sync::mpsc::channel();
    let holder = std::thread::spawn(move || {
        pacing::testing::hold(|| {
            holds.send(()).unwrap();
            go.recv_timeout(std::time::Duration::from_secs_f64(HELD_MOST))
                .is_ok()
        })
    });
    held.recv().unwrap();
    // A frame shown a second after its refresh, which is said once the
    // state takes it in.
    let late = "a frame was shown +1000.00 ms from its refresh";
    pacing::testing::shown(key(&layer), 100.0, 99.0, 0.0);
    let said = |line: &str| log::lines().iter().any(|l| l.contains(line));
    assert!(!said(late), "taken in with the state held elsewhere");
    let _ = done.send(());
    let let_go = holder.join().unwrap();
    assert!(let_go, "the handler waited for the state");
    assert!(said(late), "{:#?}", log::lines());
}

/// A try for the state that finds it held, as each presented handler makes,
/// takes nothing from the thread that holds it: another let in as well
/// would change it at the same time.
#[test]
fn a_try_for_the_state_leaves_it_with_the_thread_that_holds_it() {
    let (holds, held) = std::sync::mpsc::channel();
    let (done, go) = std::sync::mpsc::channel::<()>();
    let holder = std::thread::spawn(move || {
        pacing::testing::hold(|| {
            holds.send(()).unwrap();
            let _ = go.recv();
        });
    });
    held.recv().unwrap();
    let tries: Vec<bool> = (0..3).map(|_| pacing::testing::state_is_free()).collect();
    done.send(()).unwrap();
    holder.join().unwrap();
    assert_eq!(tries, [false; 3], "free while another thread held it");
    assert!(pacing::testing::state_is_free(), "still held");
}

/// Pixels a side of the textures the hand-over test copies.
const COPIED: usize = 16;

/// A frame D3DMetal copies out of the interpolator's output is handed over
/// once, whichever of Metal's texture copies it uses. The whole-texture
/// copy makes its copy through the one for slices, so both wrapped methods
/// see it.
#[test]
fn each_of_metals_copies_hands_a_frame_over_once() {
    use cuvee_d3dmetal::pacing::handed::Handed;
    use objc2_metal::{
        MTL4CommandBuffer, MTL4CommandEncoder, MTL4ComputeCommandEncoder, MTLOrigin, MTLSize,
        MTLTexture, MTLTextureDescriptor, MTLTextureUsage,
    };
    let Some((device, queue)) = gpu() else {
        return;
    };
    start(Some("paced"));
    first_drawable(&device);
    let texture = || {
        // SAFETY: a plain 2D descriptor of a small, valid size.
        let descriptor = unsafe {
            MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                MTLPixelFormat::BGRA8Unorm,
                COPIED,
                COPIED,
                false,
            )
        };
        descriptor.setUsage(MTLTextureUsage::ShaderRead | MTLTextureUsage::ShaderWrite);
        device.newTextureWithDescriptor(&descriptor).unwrap()
    };
    let (output, screen) = (texture(), texture());
    type Encoder = ProtocolObject<dyn MTL4ComputeCommandEncoder>;
    type Texture = ProtocolObject<dyn MTLTexture>;
    type Copy = fn(&Encoder, &Texture, &Texture);
    let copies: [(&str, Copy); 3] = [
        ("region", |encoder, from, to| {
            let (origin, size) = (
                MTLOrigin { x: 0, y: 0, z: 0 },
                MTLSize {
                    width: COPIED,
                    height: COPIED,
                    depth: 1,
                },
            );
            // SAFETY: both textures have the region, the slice and level.
            unsafe {
                encoder.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                    from, 0, 0, origin, size, to, 0, 0, origin,
                );
            }
        }),
        ("slices", |encoder, from, to| {
            // SAFETY: as above.
            unsafe {
                encoder.copyFromTexture_sourceSlice_sourceLevel_toTexture_destinationSlice_destinationLevel_sliceCount_levelCount(
                    from, 0, 0, to, 0, 0, 1, 1,
                );
            }
        }),
        // SAFETY: both textures have the same size and format.
        ("whole", |encoder, from, to| unsafe {
            encoder.copyFromTexture_toTexture(from, to);
        }),
    ];
    for ((name, copy), batch) in copies.into_iter().zip(1..) {
        let allocator = device.newCommandAllocator().unwrap();
        let buffer = device.newCommandBuffer().unwrap();
        buffer.beginCommandBufferWithAllocator(&allocator);
        let encoder = buffer.computeCommandEncoder().unwrap();
        pacing::watch_copies(&encoder);
        pacing::batch(Seen::default(), 1);
        pacing::made(&buffer, &output, 1);
        copy(&encoder, &output, &screen);
        encoder.endEncoding();
        buffer.endCommandBuffer();
        let buffers = [std::ptr::NonNull::from(&*buffer)];
        // SAFETY: one ended command buffer, alive until the GPU is done
        // with it: the commit below waits for the queue's work so far.
        unsafe { queue.commit_count(std::ptr::NonNull::from(&buffers).cast(), 1) };
        commit_four(&device, &queue);
        assert_eq!(
            pacing::testing::handed(),
            (Some(Handed::Generated { batch, index: 1 }), 0),
            "the {name} copy"
        );
    }
}

/// A Metal 4 command buffer of `device`, begun and ended, as D3DMetal's
/// interpolator buffer is when the generator has encoded into it.
fn ended_four_buffer(
    device: &ProtocolObject<dyn MTLDevice>,
) -> Retained<ProtocolObject<dyn objc2_metal::MTL4CommandBuffer>> {
    use objc2_metal::MTL4CommandBuffer;
    let (Some(allocator), Some(buffer)) = (device.newCommandAllocator(), device.newCommandBuffer())
    else {
        panic!("no Metal 4 command buffer");
    };
    buffer.beginCommandBufferWithAllocator(&allocator);
    buffer.endCommandBuffer();
    buffer
}

/// With pacing never started and no Reflex, the generator's first encode
/// wraps the commits, making the one device there, and its buffer's commit
/// goes through the wrapper, which the error watch needs; later encodes
/// make no device.
#[test]
fn the_generators_first_encode_wraps_the_commits_without_pacing_or_reflex() {
    use objc2_metal::MTLSharedEvent;
    let Some((device, queue)) = gpu() else {
        return;
    };
    let first = ended_four_buffer(&device);
    assert_eq!(pacing::testing::devices_made(), 0);
    pacing::watch_commit(&first);
    assert_eq!(pacing::testing::devices_made(), 1);
    assert!(said_wrapped(), "{:#?}", log::lines());
    let second = ended_four_buffer(&device);
    pacing::watch_commit(&second);
    assert_eq!(pacing::testing::devices_made(), 1, "wrapped again");
    assert!(pacing::testing::watching());
    let Some(done) = device.newSharedEvent() else {
        panic!("no shared event");
    };
    let buffers = [
        std::ptr::NonNull::from(&*first),
        std::ptr::NonNull::from(&*second),
    ];
    // SAFETY: two ended command buffers, alive for the call.
    unsafe { queue.commit_count(std::ptr::NonNull::from(&buffers).cast(), 2) };
    queue.signalEvent_value(ProtocolObject::from_ref(&*done), 1);
    assert!(done.waitUntilSignaledValue_timeoutMS(1, 5_000));
    assert!(
        !pacing::testing::watching(),
        "the wrapper saw both buffers committed"
    );
}

windows! {
    /// The type of NVAPI's `SetLatencyMarker`, the game's device and its
    /// marker, and of `SetAsyncFrameMarker`, a command queue and its.
    type SetMarker = fn(*mut std::ffi::c_void, *const u8) -> cuvee_d3dmetal::nvapi::Status;
}

/// `NV_LATENCY_MARKER_TYPE`'s SIMULATION_START.
const SIMULATION_START: u32 = 0;
/// `NV_LATENCY_MARKER_TYPE`'s PRESENT_START.
const PRESENT_START: u32 = 4;
/// `NV_LATENCY_MARKER_TYPE`'s OUT_OF_BAND_RENDERSUBMIT_START.
const SUBMIT_START: u32 = 9;
/// `NV_LATENCY_MARKER_TYPE`'s OUT_OF_BAND_RENDERSUBMIT_END.
const SUBMIT_END: u32 = 10;

/// Sends marker `kind` of frame `frame` through NVAPI's `id`, as its caller
/// gets it once pacing runs, and gives the answer.
fn mark(id: u32, frame: u64, kind: u32) -> cuvee_d3dmetal::nvapi::Status {
    /// Version 1 of the larger of the two structs, `SetAsyncFrameMarker`'s.
    /// Pacing reads as much of each as they share.
    const BYTES: usize = 88;
    let mut params = [0; BYTES];
    params[0..4].copy_from_slice(&(BYTES as u32 | 1 << 16).to_le_bytes());
    params[8..16].copy_from_slice(&frame.to_le_bytes());
    params[16..20].copy_from_slice(&kind.to_le_bytes());
    let Some(function) = pacing::function(id) else {
        panic!("pacing does not answer {id:#x}");
    };
    // SAFETY: pacing's function for one of the two, which has their type.
    let call = unsafe { std::mem::transmute::<*mut std::ffi::c_void, SetMarker>(function) };
    // SAFETY: a marker's struct, alive for the call; pacing and D3DMetal's
    // stand-in do not read the device or the queue.
    unsafe { call(std::ptr::null_mut(), params.as_ptr()) }
}

/// At 2x Streamline evaluates each batch after the game's next present has
/// begun, between its own markers of the batch's frame and on their
/// thread: the batch goes by the frame they name.
#[test]
fn a_batch_goes_by_the_frame_frame_generation_marks() {
    let (_folder, events) = events_file();
    start_with_events(&events);
    let [first, second, third] = [0, 1, 2].map(|later| BATCH_FRAME + later);
    for frame in [first, second, third] {
        mark(SET_LATENCY_MARKER, frame, PRESENT_START);
    }
    mark(SET_ASYNC_FRAME_MARKER, second, SUBMIT_START);
    let marked = Seen {
        own: Some(2),
        last: Some(3),
    };
    assert_eq!(pacing::seen(), marked);
    // The game's own thread evaluates no batch.
    let unmarked = Seen {
        own: None,
        ..marked
    };
    let elsewhere = std::thread::spawn(pacing::seen).join();
    assert_eq!(elsewhere.ok(), Some(unmarked));
    pacing::batch(pacing::seen(), 1);
    mark(SET_ASYNC_FRAME_MARKER, second, SUBMIT_END);
    assert_eq!(pacing::seen(), unmarked, "past the frame's end marker");
    let text = std::fs::read_to_string(&events).unwrap_or_default();
    let batches: Vec<String> = text
        .lines()
        .filter(|l| l.starts_with("G "))
        .map(|l| l.split(' ').skip(2).collect::<Vec<_>>().join(" "))
        .collect();
    assert_eq!(batches, [format!("{second} 1 2 3 2 1")], "{text}");
}

/// A marker pacing reads goes on to D3DMetal, whose answer the caller gets.
#[test]
fn markers_go_on_to_d3dmetal() {
    use cuvee_d3dmetal::nvapi::Status;
    start(Some("paced"));
    for answer in [Status::OK, Status::ERROR] {
        apple::ANSWER.store(answer.0, std::sync::atomic::Ordering::Relaxed);
        for id in [SET_LATENCY_MARKER, SET_ASYNC_FRAME_MARKER] {
            assert_eq!(mark(id, BATCH_FRAME, SUBMIT_START), answer, "{id:#x}");
        }
    }
}

windows! {
    /// The type of NVAPI's `Sleep`: the game's device.
    type Sleep = fn(*mut std::ffi::c_void) -> cuvee_d3dmetal::nvapi::Status;
}

/// The longest a `Sleep` with nothing to hold the game for may take.
const SLEEP_AT_ONCE: std::time::Duration = std::time::Duration::from_millis(50);

/// Reflex's `Sleep` as the game gets it, once pacing runs.
fn reflex_sleep() -> Sleep {
    let Some(function) = pacing::function(cuvee_d3dmetal::pacing::reflex::SLEEP) else {
        panic!("pacing does not answer Sleep");
    };
    // SAFETY: pacing's `Sleep`, which has NVAPI's type.
    unsafe { std::mem::transmute::<*mut std::ffi::c_void, Sleep>(function) }
}

/// Calls `sleep` as a game does, with a device pacing only passes on.
fn call(sleep: Sleep) -> cuvee_d3dmetal::nvapi::Status {
    // SAFETY: NVAPI's `Sleep` takes the game's device, which pacing and
    // D3DMetal's stand-in do not read.
    unsafe { sleep(std::ptr::null_mut()) }
}

/// Before pacing starts, as with frame generation off, where it never
/// does, the game gets D3DMetal's own `Sleep`.
#[test]
fn sleep_is_d3dmetals_own_while_pacing_is_off() {
    assert!(pacing::function(cuvee_d3dmetal::pacing::reflex::SLEEP).is_none());
}

/// Before the game's first frame there is nothing to hold it for: `Sleep`
/// answers OK at once.
#[test]
fn sleep_answers_ok_at_once_before_the_first_frame() {
    start(Some("paced"));
    let asked = std::time::Instant::now();
    assert_eq!(call(reflex_sleep()), cuvee_d3dmetal::nvapi::Status::OK);
    assert!(asked.elapsed() < SLEEP_AT_ONCE, "{:?}", asked.elapsed());
}

/// `Sleep` answers OK when D3DMetal's fails: Streamline turns Reflex off
/// for good after one failed `Sleep`.
#[test]
fn sleep_answers_ok_when_d3dmetals_fails() {
    apple::ANSWER.store(
        cuvee_d3dmetal::nvapi::Status::ERROR.0,
        std::sync::atomic::Ordering::Relaxed,
    );
    start(Some("paced"));
    assert_eq!(call(reflex_sleep()), cuvee_d3dmetal::nvapi::Status::OK);
}

/// Plays `FRAMES` frames in `mode`, calling `Sleep` before each as a
/// Reflex game does, and checks every `Sleep` answers OK.
fn sleep_between_frames(mode: &str) {
    let Some((device, queue)) = gpu() else {
        return;
    };
    start(Some(mode));
    let layer = layer(&device);
    let sleep = reflex_sleep();
    for frame in 0..FRAMES {
        assert_eq!(
            call(sleep),
            cuvee_d3dmetal::nvapi::Status::OK,
            "{mode} frame {frame}"
        );
        autoreleasepool(|_| {
            let Some(drawable) = layer.nextDrawable() else {
                panic!("{mode} frame {frame}: no drawable");
            };
            let drawable: &AnyObject = drawable.as_ref();
            if class(drawable) == PACED {
                guard(drawable, &queue);
            }
            present(drawable);
        });
    }
}

/// `Sleep` answers OK between paced frames, where it may hold the game.
#[test]
fn sleep_answers_ok_between_paced_frames() {
    sleep_between_frames("paced");
}

/// `Sleep` answers OK between frames generated uncapped.
#[test]
fn sleep_answers_ok_between_uncapped_frames() {
    sleep_between_frames("uncapped");
}

/// A wait as long as the game's in Reflex's `Sleep`, in seconds: about a
/// batch at 3x on 144 Hz.
const HELD: f64 = 0.02;

/// Waits the lateness is read from: a few the machine was busy in do not
/// move the middle one.
const WAITS: usize = 15;

/// The latest the middle wait may end, in seconds. An ordinary timed wait
/// as long as [`HELD`] ends 4 to 10 ms late, put off by macOS to wake the
/// processor less often. One that is not put off ends 0.1 ms late, and
/// 1.5 ms while every core is busy.
const ON_TIME: f64 = 0.003;

/// The middle of `late`, in seconds, with none before its time.
fn middle(mut late: Vec<f64>) -> f64 {
    late.sort_by(f64::total_cmp);
    assert!(late[0] >= 0.0, "let go early: {late:?}");
    late[late.len() / 2]
}

/// The processor time this thread has used, in seconds.
fn processor_time() -> f64 {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: writes the one timespec, which outlives the call.
    let read = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut time) };
    assert_eq!(read, 0);
    time.tv_sec as f64 + time.tv_nsec as f64 * 1e-9
}

/// A thread held for the game's next frame goes on when it is due, asleep
/// until then.
#[test]
fn a_held_thread_goes_on_when_it_is_due() {
    let before = processor_time();
    let late = middle(
        (0..WAITS)
            .map(|_| pacing::testing::hold_for(HELD))
            .collect(),
    );
    let busy = (processor_time() - before) / (HELD * WAITS as f64);
    assert!(late < ON_TIME, "{:.3} ms late", late * 1e3);
    assert!(busy < 0.1, "busy {:.0} % of the wait", busy * 1e2);
}

/// Signals sent to a thread held in
/// [`a_signal_does_not_let_a_held_thread_go_early`].
const SIGNALS: usize = 3;

/// How often that thread is held at most until a signal comes while it is: on
/// a busy Mac the one that sends them may sleep past the whole hold.
const HOLDS: usize = 20;

/// A signal that comes while the game is held, as a game's own timers send
/// them, does not let it go early.
#[test]
fn a_signal_does_not_let_a_held_thread_go_early() {
    static TAKEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    extern "C" fn take(_signal: libc::c_int) {
        TAKEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    // SAFETY: a handler that only counts, for a signal nothing else in this
    // process uses; without SA_RESTART it ends the wait it comes in.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = take as *const () as usize;
        assert_eq!(
            libc::sigaction(libc::SIGUSR1, &raw const action, std::ptr::null_mut()),
            0
        );
    }
    let between = std::time::Duration::from_secs_f64(HELD);
    for _ in 0..HOLDS {
        let (tell, told) = std::sync::mpsc::channel();
        let held = std::thread::spawn(move || {
            // SAFETY: takes nothing; names the calling thread.
            tell.send(unsafe { libc::pthread_self() } as usize).unwrap();
            pacing::testing::hold_for(HELD * (SIGNALS + 1) as f64)
        });
        let thread = told.recv().unwrap() as libc::pthread_t;
        for _ in 0..SIGNALS {
            std::thread::sleep(between);
            // SAFETY: the thread is not joined yet, so its name still stands.
            unsafe { libc::pthread_kill(thread, libc::SIGUSR1) };
        }
        let late = held.join().unwrap();
        assert!(late >= 0.0, "let go {:.3} ms early", late * -1e3);
        if TAKEN.load(std::sync::atomic::Ordering::Relaxed) > 0 {
            return;
        }
    }
    panic!("no signal came while the thread was held");
}

/// A game with no file descriptor left for the timer is held all the same,
/// asleep.
#[test]
fn a_thread_is_held_with_no_file_descriptor_left() {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: reads the limit into, and sets it from, a struct that
    // outlives the calls; the process is this test's own.
    let left = unsafe {
        assert_eq!(libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit), 0);
        limit.rlim_cur = 0;
        assert_eq!(libc::setrlimit(libc::RLIMIT_NOFILE, &raw const limit), 0);
        libc::kqueue()
    };
    assert_eq!(left, -1, "a descriptor was left");
    let before = processor_time();
    let late = pacing::testing::hold_for(HELD);
    let busy = (processor_time() - before) / HELD;
    assert!(late >= 0.0, "let go {:.3} ms early", late * -1e3);
    assert!(busy < 0.1, "busy {:.0} % of the wait", busy * 1e2);
}

/// Tells pacing a frame of `layer` was shown. Off screen Core Animation
/// shows none; a refresh long past tells the display's phase as well as any.
fn show(layer: &CAMetalLayer) {
    pacing::testing::shown(key(layer), REFRESH, REFRESH, 0.0);
}

/// The game's frame `frame` on `layer`, with its 4x batch presented and
/// shown.
fn draw_frame(layer: &CAMetalLayer, queue: &Queue, frame: u64) {
    for kind in [SIMULATION_START, PRESENT_START] {
        mark(SET_LATENCY_MARKER, frame, kind);
    }
    pacing::batch(pacing::seen(), FOUR_X);
    for _ in 1..FOUR_X {
        pacing::encoded();
    }
    for shows in WHOLE {
        draw_batch(layer, queue, &[shows]);
        show(layer);
    }
}

/// A layer whose game pacing holds to the display: its frames shown, and a
/// second 4x batch presented, so the time between two of the game's frames
/// is known.
fn held_layer(device: &ProtocolObject<dyn MTLDevice>, queue: &Queue) -> Retained<CAMetalLayer> {
    pacing::testing::screen(REFRESH);
    let layer = layer(device);
    draw(&layer, queue);
    show(&layer);
    for frame in [BATCH_FRAME, BATCH_FRAME + 1] {
        draw_frame(&layer, queue, frame);
    }
    layer
}

/// Frames [`held_layer`] draws.
const HELD_FRAMES: usize = 1 + 2 * WHOLE.len();

/// Core Animation giving one thread its drawables and the others none. It
/// serves two threads that wait for one in no order, so either may go
/// without for as long as the other keeps asking.
mod unfair {
    use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
    use std::thread::ThreadId;

    use super::{AnyObject, CAMetalLayer, Imp, Sel, replace, sel};

    type Next = unsafe extern "C-unwind" fn(&CAMetalLayer, Sel) -> *mut AnyObject;

    /// Core Animation's own method.
    static THEIRS: OnceLock<Imp> = OnceLock::new();
    /// The thread served, while the others are not.
    static SERVED: Mutex<Option<ThreadId>> = Mutex::new(None);
    static CHANGED: Condvar = Condvar::new();

    unsafe extern "C-unwind" fn next(layer: &CAMetalLayer, selector: Sel) -> *mut AnyObject {
        let Some(theirs) = THEIRS.get() else {
            panic!("no nextDrawable to call");
        };
        let this = std::thread::current().id();
        let served = SERVED.lock().unwrap_or_else(PoisonError::into_inner);
        let waits = |served: &mut Option<ThreadId>| served.is_some_and(|served| served != this);
        drop(CHANGED.wait_while(served, waits));
        // SAFETY: Core Animation's own method, with its own arguments.
        unsafe { std::mem::transmute::<Imp, Next>(*theirs)(layer, selector) }
    }

    /// Stands before Core Animation's method, for a `layer` of any kind,
    /// from before pacing starts.
    pub(super) fn install(layer: &CAMetalLayer) {
        // SAFETY: a function pointer as the runtime's type for one, called
        // only as its own type.
        let next = unsafe { std::mem::transmute::<Next, Imp>(next) };
        let _ = THEIRS.set(replace(layer.as_ref(), sel!(nextDrawable), next));
    }

    /// Serves the calling thread alone, or every thread again.
    pub(super) fn serve_only_this(only: bool) {
        let this = only.then(|| std::thread::current().id());
        *SERVED.lock().unwrap_or_else(PoisonError::into_inner) = this;
        CHANGED.notify_all();
    }
}

/// How long a test keeps the presenter from a drawable: past the refreshes
/// its frames are for, and as long again once a frame waits behind them.
const NO_DRAWABLE: std::time::Duration = std::time::Duration::from_millis(100);

/// Starts pacing, its events written to `events`, and gives a layer with a 4x
/// batch scheduled whose refreshes are past: the presenter has the first of
/// its frames in hand and gets no drawable for it.
fn a_batch_no_drawable_comes_for(
    device: &ProtocolObject<dyn MTLDevice>,
    queue: &Queue,
    events: &std::path::Path,
) -> Retained<CAMetalLayer> {
    unfair::install(&layer(device));
    start_with_events(events);
    let layer = held_layer(device, queue);
    let copied = copies_completed(events, HELD_FRAMES, COPIED_SOON);
    assert_eq!(copied, HELD_FRAMES, "{:#?}", log::lines());
    unfair::serve_only_this(true);
    draw_frame(&layer, queue, BATCH_FRAME + 2);
    std::thread::sleep(NO_DRAWABLE);
    layer
}

/// Has the presenter get its drawable in a while.
fn a_drawable_comes_soon() {
    std::thread::spawn(|| {
        std::thread::sleep(NO_DRAWABLE);
        unfair::serve_only_this(false);
    });
}

/// Said of a frame copied out after one presented later.
const OUT_OF_ORDER: &str = "the picture stepped back";

/// Whether pacing said a line with `words` in it.
fn said(words: &str) -> bool {
    log::lines().iter().any(|line| line.contains(words))
}

/// The ring drawables D3DMetal presented and those copied out, each in
/// order, and the fate of the last.
fn presented_and_copied(events: &std::path::Path) -> (Vec<String>, Vec<String>, Option<String>) {
    let text = std::fs::read_to_string(events).unwrap_or_default();
    let of = |kind: &str| -> Vec<String> {
        text.lines()
            .map(|l| l.split(' ').collect::<Vec<_>>())
            .filter(|f| f[0] == kind)
            .map(|f| f[2].to_owned())
            .collect()
    };
    (of("D"), of("C"), of("R").pop())
}

/// Core Animation shows frames in the order they are presented to it. A frame
/// that goes out at once waits for those scheduled before it, however late
/// the presenter is with them; otherwise old pictures come between new ones.
#[test]
fn a_frame_that_goes_out_at_once_follows_the_frames_scheduled_before_it() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let (_folder, events) = events_file();
    let layer = a_batch_no_drawable_comes_for(&device, &queue, &events);
    // Frame generation ends, and the game's own next frame comes.
    pacing::ended();
    a_drawable_comes_soon();
    let came = std::time::Instant::now();
    draw(&layer, &queue);
    let waited = came.elapsed();
    let (presented, copied, last) = presented_and_copied(&events);
    assert_eq!(last.as_deref(), Some("P"), "it goes out at once");
    assert_eq!(copied, presented, "{:#?}", log::lines());
    assert!(!said(OUT_OF_ORDER), "{:#?}", log::lines());
    assert!(
        waited < 4 * NO_DRAWABLE,
        "{waited:?}: longer than they took"
    );
}

/// A presenter that gets no drawable at all holds the next frame as long as
/// Core Animation holds a thread that asks for one, and no longer.
#[test]
fn a_frame_waits_a_second_at_most_for_those_scheduled_before_it() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let (_folder, events) = events_file();
    let layer = a_batch_no_drawable_comes_for(&device, &queue, &events);
    pacing::ended();
    let came = std::time::Instant::now();
    draw(&layer, &queue);
    let waited = came.elapsed().as_secs_f64();
    let (presented, copied, _) = presented_and_copied(&events);
    assert!(
        (SYNCED_WAIT..1.5 * SYNCED_WAIT).contains(&waited),
        "{waited} s"
    );
    assert_eq!(copied.last(), presented.last(), "it went out all the same");
    assert!(said("it goes out first"), "{:#?}", log::lines());
}

/// Each layer's frames have an order of their own: one that goes out at once
/// on another layer is not shown before those scheduled on this one.
#[test]
fn a_frame_of_another_layer_puts_none_of_this_ones_out_of_order() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let (_folder, events) = events_file();
    let _this = a_batch_no_drawable_comes_for(&device, &queue, &events);
    draw(&layer(&device), &queue);
    let (presented, copied, last) = presented_and_copied(&events);
    assert_eq!(last.as_deref(), Some("P"), "it goes out at once");
    assert_eq!(copied.last(), presented.last(), "and before the others");
    unfair::serve_only_this(false);
    let all = HELD_FRAMES + WHOLE.len() + 1;
    assert_eq!(copies_completed(&events, all, COPIED_SOON), all);
    assert!(!said(OUT_OF_ORDER), "{:#?}", log::lines());
}

/// Generated frames of a batch no ring has the slots for.
const TOO_MANY: u32 = 40;

/// Core Animation's own drawable, handed out where the ring cannot serve,
/// is shown as soon as it is presented: it is not handed out before the
/// frames scheduled earlier are copied out.
#[test]
fn core_animations_own_drawable_follows_the_frames_scheduled_before_it() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let (_folder, events) = events_file();
    let layer = a_batch_no_drawable_comes_for(&device, &queue, &events);
    pacing::batch(pacing::seen(), TOO_MANY);
    a_drawable_comes_soon();
    let own = autoreleasepool(|_| layer.nextDrawable()).expect("a drawable");
    let (presented, copied, _) = presented_and_copied(&events);
    assert_ne!(class(own.as_ref()), PACED);
    assert_eq!(copied, presented, "{:#?}", log::lines());
    assert!(!said(OUT_OF_ORDER), "{:#?}", log::lines());
}

/// Handed out before them after all, it puts them out of order, which is
/// said.
#[test]
fn core_animations_own_drawable_that_had_to_go_first_is_said_to_be_out_of_order() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let (_folder, events) = events_file();
    let layer = a_batch_no_drawable_comes_for(&device, &queue, &events);
    pacing::batch(pacing::seen(), TOO_MANY);
    let own = autoreleasepool(|_| layer.nextDrawable()).expect("a drawable");
    assert_ne!(class(own.as_ref()), PACED);
    unfair::serve_only_this(false);
    let all = HELD_FRAMES + WHOLE.len();
    assert_eq!(copies_completed(&events, all, COPIED_SOON), all);
    assert!(said(OUT_OF_ORDER), "{:#?}", log::lines());
}

/// `Sleep` holds the game a batch long before each frame and lets it go on
/// time, as the trace tells. Let go late, by another amount each time, a
/// game's frames began up to 10 ms from where they were planned.
#[test]
fn sleep_holds_the_game_a_batch_long_and_lets_it_go_on_time() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let (_folder, events) = events_file();
    start_with_events(&events);
    let _layer = held_layer(&device, &queue);
    let sleep = reflex_sleep();
    // The first frame begins at once.
    for frame in 0..=WAITS {
        let answer = call(sleep);
        assert_eq!(answer, cuvee_d3dmetal::nvapi::Status::OK, "frame {frame}");
    }
    let text = std::fs::read_to_string(&events).unwrap_or_default();
    let (slept, late): (Vec<f64>, Vec<f64>) = text
        .lines()
        .filter_map(|l| l.strip_prefix("Z "))
        .map(|l| {
            let of = |n: usize| l.split(' ').nth(n).and_then(|f| f.parse::<f64>().ok());
            (of(1).unwrap_or(-1.0), of(2).unwrap_or(-1.0))
        })
        .unzip();
    assert_eq!(slept.len(), WAITS, "{text}");
    let batch = f64::from(FOUR_X + 1) * REFRESH;
    assert!(slept.iter().all(|&s| s <= batch), "{slept:?}");
    assert!(middle(slept.clone()) > batch - REFRESH, "{slept:?}");
    let late = middle(late);
    assert!(late < ON_TIME, "{:.3} ms late", late * 1e3);
}

/// How long the game is stopped in
/// [`a_game_stopped_before_its_frame_begins_no_burst_after`], in seconds:
/// past the next two frames' times.
const STOPPED: f64 = 0.08;

/// How often it is stopped at most, [`STOPS_APART`]. A machine too busy to
/// let the game go on time stalls it too, and the second of two stalls
/// close together is made up for in full.
const STOPS: u64 = 3;

/// From one stop to the next: longer than two stalls close together are
/// apart.
const STOPS_APART: std::time::Duration = std::time::Duration::from_millis(1500);

/// Runs a game's frames numbered from `first` on, [`WAITS`] of them: it asks
/// in `sleep` before each and marks where the frame begins. Halfway it is
/// stopped for [`STOPPED`] between the two. Gives how long after the frame
/// that came late the next one began, in seconds.
fn next_after_a_stop(sleep: Sleep, first: u64) -> f64 {
    let start = std::time::Instant::now();
    let began: Vec<f64> = (0..WAITS)
        .map(|frame| {
            call(sleep);
            if frame == WAITS / 2 {
                std::thread::sleep(std::time::Duration::from_secs_f64(STOPPED));
            }
            mark(SET_LATENCY_MARKER, first + frame as u64, SIMULATION_START);
            start.elapsed().as_secs_f64()
        })
        .collect();
    began[WAITS / 2 + 1] - began[WAITS / 2]
}

/// A game stopped as its frame is to begin, as the whole game is in a
/// stall, begins the frame after it most of a batch later, not at once.
#[test]
fn a_game_stopped_before_its_frame_begins_no_burst_after() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    start(None);
    let _layer = held_layer(&device, &queue);
    let sleep = reflex_sleep();
    let mut after = Vec::new();
    for stop in 0..STOPS {
        if stop > 0 {
            std::thread::sleep(STOPS_APART);
        }
        // Past the frames the layer began with.
        let first = BATCH_FRAME + 2 + stop * WAITS as u64;
        after.push(next_after_a_stop(sleep, first));
        if after.last().is_some_and(|&a| a > 2.0 * REFRESH) {
            return;
        }
    }
    panic!("the next frame began {after:?} s after the late one");
}

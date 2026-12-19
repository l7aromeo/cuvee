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
// generator's switch (on) and D3DMetal's NVAPI lookup (none).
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
}

mod apple {
    pub(crate) fn look_up(_id: u32) -> *mut std::ffi::c_void {
        std::ptr::null_mut()
    }
}

use cuvee_d3dmetal::pacing::decide::PACING_ENV;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{msg_send, sel};
use objc2_core_foundation::CGSize;
use objc2_metal::{MTL4CommandQueue, MTLCreateSystemDefaultDevice, MTLDevice, MTLPixelFormat};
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

/// The test's GPU: a device with Metal 4's queue, None (said) without.
fn gpu() -> Option<(Device, Queue)> {
    let Some(device) = MTLCreateSystemDefaultDevice() else {
        eprintln!("no Metal device: the pacing test did not run");
        return None;
    };
    let Some(queue) = device.newMTL4CommandQueue() else {
        eprintln!("no Metal 4 queue on this GPU: the pacing test did not run");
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
            Some(mode) => std::env::set_var(PACING_ENV, mode),
            None => std::env::remove_var(PACING_ENV),
        }
    }
    pacing::start();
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

/// Every frame gets a ring slot, rendered, presented or let go, and every
/// slot comes back: none is lost, and none is handed out by Core Animation
/// in its place.
#[test]
fn paced_frames_cycle_through_the_ring_without_losing_a_slot() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    start(None);
    let layer = layer(&device);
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
            }
        });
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

//! The refresh of the screen the game's window is on.
//!
//! AppKit's window and screen may only be asked on the main thread, so a
//! look is sent to the main queue at most once every [`EVERY`] seconds from
//! the layer's `nextDrawable`, and its answer kept here for every thread.
//! Pacing runs only on a fixed refresh: on a display whose refresh varies
//! (VRR) the refresh reads as unknown and frames are shown as they come.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{Message, msg_send, sel};
use objc2_quartz_core::CAMetalLayer;

use super::clock;
use crate::log;

/// How often the screen is looked at, in seconds: a window moved to
/// another display, or a refresh changed in Settings, is caught within it.
const EVERY: f64 = 1.0;

/// How close two refresh intervals are to count as one fixed refresh, in
/// seconds: far below the gap between any two rates a display offers.
const FIXED_WITHIN: f64 = 1e-6;

/// The refresh in seconds, as `f64` bits; 0 while none is known.
static REFRESH: AtomicU64 = AtomicU64::new(0);
/// When the last look was sent, as `f64` bits.
static ASKED: AtomicU64 = AtomicU64::new(0);
/// Whether the window's screen varies its refresh (VRR), as last seen.
static VARIES: AtomicBool = AtomicBool::new(false);
/// Whether a look is on the main queue.
static PENDING: AtomicBool = AtomicBool::new(false);
/// The last line said about the screen, so a change is said once.
static SAID: Mutex<String> = Mutex::new(String::new());

/// The window's screen's refresh, None while unknown or varying.
pub(super) fn refresh() -> Option<f64> {
    let refresh = f64::from_bits(REFRESH.load(Ordering::Relaxed));
    (refresh > 0.0).then_some(refresh)
}

/// Takes `refresh`, in seconds, as the window's screen's, as a look does:
/// a test's layer is in no window.
#[cfg(test)]
#[allow(
    dead_code,
    reason = "for tests/pacing.rs, which builds pacing on its own; the library's tests do not call it"
)]
pub(super) fn set(refresh: f64) {
    REFRESH.store(refresh.to_bits(), Ordering::Relaxed);
}

/// Whether the window's screen varies its refresh (VRR); false while the
/// screen is not known.
pub(super) fn varies() -> bool {
    VARIES.load(Ordering::Relaxed)
}

/// The layer, handed to the main queue.
struct Sent(Retained<CAMetalLayer>);

// SAFETY: a CALayer may be retained and released on any thread; the main
// queue only reads its delegate there.
unsafe impl Send for Sent {}

/// Sends a look at `layer`'s screen to the main queue, when the last one
/// is older than [`EVERY`] and done.
pub(super) fn watch(layer: &CAMetalLayer) {
    let now = clock::now();
    if now - f64::from_bits(ASKED.load(Ordering::Relaxed)) < EVERY
        || PENDING.swap(true, Ordering::AcqRel)
    {
        return;
    }
    ASKED.store(now.to_bits(), Ordering::Relaxed);
    let sent = Sent(layer.retain());
    DispatchQueue::main().exec_async(move || {
        let sent = sent;
        look(&sent.0);
        PENDING.store(false, Ordering::Release);
    });
}

/// On the main thread: the layer's view's window's screen.
fn look(layer: &CAMetalLayer) {
    let screen = screen_of(layer);
    let (fastest, slowest, fps) = match screen.as_deref() {
        // SAFETY: NSScreen's minimumRefreshInterval and
        // maximumRefreshInterval are NSTimeIntervals, and its
        // maximumFramesPerSecond an NSInteger (macOS 12 and later, which
        // D3DMetal needs).
        Some(s) => unsafe {
            let fastest: f64 = msg_send![s, minimumRefreshInterval];
            let slowest: f64 = msg_send![s, maximumRefreshInterval];
            let fps: isize = msg_send![s, maximumFramesPerSecond];
            (fastest, slowest, fps)
        },
        None => (0.0, 0.0, 0),
    };
    let fixed = fastest > 0.0 && (fastest - slowest).abs() < FIXED_WITHIN;
    let refresh = if fixed && fps > 0 {
        1.0 / fps as f64
    } else {
        0.0
    };
    REFRESH.store(refresh.to_bits(), Ordering::Relaxed);
    VARIES.store(screen.is_some() && !fixed, Ordering::Relaxed);
    let line = match (screen.is_some(), fixed) {
        (false, _) => {
            "pacing: the window's screen is not known yet; frames are shown as they come".to_owned()
        }
        (true, true) => format!("pacing: the window's screen refreshes {fps} times a second"),
        (true, false) => format!(
            "pacing: the window's screen varies its refresh ({:.1} to {:.1} ms); frames are shown as they come",
            fastest * 1e3,
            slowest * 1e3
        ),
    };
    if let Ok(mut said) = SAID.lock()
        && *said != line
    {
        log::say(format_args!("{line}"));
        *said = line;
    }
}

/// The screen of the window whose view hosts `layer`, if any.
fn screen_of(layer: &CAMetalLayer) -> Option<Retained<AnyObject>> {
    // SAFETY: a layer's delegate is an object or nil; a view's window and
    // a window's screen likewise; each is asked only where it answers.
    unsafe {
        let view: Option<Retained<AnyObject>> = msg_send![layer, delegate];
        let view = view.filter(|v| v.class().responds_to(sel!(window)))?;
        let window: Option<Retained<AnyObject>> = msg_send![&*view, window];
        let window = window.filter(|w| w.class().responds_to(sel!(screen)))?;
        msg_send![&*window, screen]
    }
}

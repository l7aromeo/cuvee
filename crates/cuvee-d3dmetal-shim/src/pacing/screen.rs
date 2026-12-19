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
use objc2_foundation::NSString;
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
/// The screen's display ID; 0 while none is known.
static SCREEN: AtomicU64 = AtomicU64::new(0);
/// When the last look was sent, as `f64` bits.
static ASKED: AtomicU64 = AtomicU64::new(0);
/// Whether a look is on the main queue.
static PENDING: AtomicBool = AtomicBool::new(false);
/// The last line said about the screen, so a change is said once.
static SAID: Mutex<String> = Mutex::new(String::new());

/// The window's screen's refresh, None while unknown or varying.
pub(super) fn refresh() -> Option<f64> {
    let refresh = f64::from_bits(REFRESH.load(Ordering::Relaxed));
    (refresh > 0.0).then_some(refresh)
}

/// The window's screen's display ID, 0 while unknown: another screen may
/// show frames with another latency.
pub(super) fn number() -> u64 {
    SCREEN.load(Ordering::Relaxed)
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
    SCREEN.store(screen.as_deref().map_or(0, display_id), Ordering::Relaxed);
    let fixed = fastest > 0.0 && (fastest - slowest).abs() < FIXED_WITHIN;
    let refresh = if fixed && fps > 0 {
        1.0 / fps as f64
    } else {
        0.0
    };
    REFRESH.store(refresh.to_bits(), Ordering::Relaxed);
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

/// `screen`'s display ID, from its device description; 0 when it has
/// none.
fn display_id(screen: &AnyObject) -> u64 {
    let key = NSString::from_str("NSScreenNumber");
    // SAFETY: an NSScreen's deviceDescription is an NSDictionary, never
    // nil; its NSScreenNumber, when there, an NSNumber, whose
    // unsignedIntValue is a CGDirectDisplayID.
    unsafe {
        let description: Retained<AnyObject> = msg_send![screen, deviceDescription];
        let number: Option<Retained<AnyObject>> = msg_send![&*description, objectForKey: &*key];
        number.map_or(0, |n| {
            let id: u32 = msg_send![&*n, unsignedIntValue];
            u64::from(id)
        })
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

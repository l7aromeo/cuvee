//! `-[CAMetalLayer nextDrawable]`, replaced: a ring drawable while pacing
//! runs, Core Animation's own otherwise.

use std::mem::transmute;
use std::sync::OnceLock;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, ProtocolObject, Sel};
use objc2::sel;
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};

/// Core Animation's own `nextDrawable`.
static ORIGINAL: OnceLock<Imp> = OnceLock::new();

type Next = unsafe extern "C-unwind" fn(&CAMetalLayer, Sel) -> *mut AnyObject;

/// Replaces the method; false when CAMetalLayer has none.
pub(super) fn install() -> bool {
    let method =
        AnyClass::get(c"CAMetalLayer").and_then(|class| class.instance_method(sel!(nextDrawable)));
    let Some(method) = method else {
        return false;
    };
    // SAFETY: `next_drawable` takes and returns what the method does: the
    // layer and the selector, returning an autoreleased drawable or nil.
    let original = unsafe { method.set_implementation(transmute::<Next, Imp>(next_drawable)) };
    ORIGINAL.set(original).is_ok()
}

/// A real drawable from Core Animation, as the original method gives it.
pub(super) fn real_drawable(
    layer: &CAMetalLayer,
) -> Option<Retained<ProtocolObject<dyn CAMetalDrawable>>> {
    let original = ORIGINAL.get()?;
    // SAFETY: the original implementation, of this type (see `install`),
    // called on a layer with its own selector. It returns an autoreleased
    // drawable or nil, retained here.
    unsafe {
        let made = transmute::<Imp, Next>(*original)(layer, sel!(nextDrawable));
        Retained::retain_autoreleased(made.cast::<ProtocolObject<dyn CAMetalDrawable>>())
    }
}

/// The replacement: a ring drawable, or the layer's own when pacing says
/// so. Returned autoreleased, as `nextDrawable` returns.
unsafe extern "C-unwind" fn next_drawable(layer: &CAMetalLayer, _selector: Sel) -> *mut AnyObject {
    super::commits::ready();
    if let Some(drawable) = super::take(layer) {
        return Retained::autorelease_return(drawable).cast::<AnyObject>();
    }
    // Core Animation's own is shown as soon as D3DMetal presents it, so the
    // frames scheduled before it go first.
    let key = std::ptr::from_ref(layer) as usize;
    if !super::thread::follow(key) {
        super::bypassed(key);
    }
    real_drawable(layer).map_or(std::ptr::null_mut(), |d| {
        Retained::autorelease_return(d).cast::<AnyObject>()
    })
}

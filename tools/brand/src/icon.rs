//! The app icon: one champagne bubble of glass rising over a graphite field,
//! warm light pooled inside it, two smaller bubbles following.
//!
//! Every layer is drawn in the 1024-unit master space inside one box that
//! is scaled to the pixel size as a whole, so clip paths, blurs and offsets
//! keep their share of the icon at 16 px as at 1024.
//!
//! Three behaviours of meo-canvas 0.2.1 shape how it is built:
//!
//! - A path filled with a radial gradient ignores its filter. Soft light is
//!   therefore made of blurred solid discs ([`glow`]).
//! - A filter's lengths ignore an ancestor's scale, so blurs are given in
//!   output pixels ([`blurred`]).
//! - A node's mask is applied before its filter, so a mask that must cut a
//!   blur goes on a box around it ([`clip`]).
//!
//! meo-canvas#268 fixes all three; each workaround can go once a release
//! after 0.2.1 includes it.

use std::f32::consts::TAU;

use meo_canvas::scene::{
    FillRule, Gradient, GradientGeometry, GradientStop, Length, LineCap, LinearDirection, Mask,
    PathPaint, PositionType, Transform,
};
use meo_canvas::{
    Box as BoxNode, ColorValue, Element, Overflow, Path as PathNode, Root, Styled, all, hex, px,
};

/// The side of the square the art is drawn in, in its own units: the size
/// of Apple's app icon master.
pub const MASTER: f32 = 1024.0;

/// The corner radius of the rounded square macOS cuts an app icon to, as a
/// share of its side, from Apple's icon template. Used where the icon is
/// shown outside the system, which does not cut it.
pub const MASK_RADIUS_SHARE: f32 = 0.2237;

/// Where the bubble sits and how large it is.
const BUBBLE_X: f32 = 486.0;
const BUBBLE_Y: f32 = 548.0;
const BUBBLE_R: f32 = 292.0;

/// The two smaller bubbles at rest: centre and radius.
const FOLLOWERS: [(f32, f32, f32); 2] = [(806.0, 262.0, 54.0), (890.0, 146.0, 26.0)];

/// How far, in master units, the bubble lifts at the top of a breath.
const BUBBLE_LIFT: f32 = 10.0;
/// How far each follower moves at the top of a breath: more than the
/// bubble, the higher one most, as a rising bubble speeds up.
const FOLLOWER_DRIFT: [(f32, f32); 2] = [(6.0, -26.0), (9.0, -40.0)];
/// How much wider the pooled light grows at the top of a breath.
const GLOW_SWELL: f32 = 0.08;
/// The highlight's opacity at rest.
const HIGHLIGHT: f32 = 0.8;
/// How much the highlight brightens at the top of a breath.
const HIGHLIGHT_SWELL: f32 = 0.15;
/// How far the higher follower trails the rest, as a share of the loop, so
/// the two small bubbles do not move in lockstep.
const TRAIL: f32 = 0.08;

/// Where in its loop the icon is drawn. [`Motion::REST`] is the still icon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    /// The bubble's breath: 0 at rest, 1 at the top of the loop.
    breath: f32,
    /// The same for the higher follower, a little behind.
    trailing: f32,
}

impl Motion {
    pub const REST: Self = Self {
        breath: 0.0,
        trailing: 0.0,
    };

    /// The icon `cycle` of the way round its loop, 0 up to 1. Each part runs
    /// 0 → 1 → 0 on a cosine, so the loop eases at both ends and its last
    /// frame leads into its first with no seam.
    pub fn at(cycle: f32) -> Self {
        Self {
            breath: swing(cycle),
            trailing: swing(cycle - TRAIL),
        }
    }
}

/// 0 → 1 → 0 once per unit of `cycle`, easing in and out.
fn swing(cycle: f32) -> f32 {
    (1.0 - (TAU * cycle).cos()) / 2.0
}

/// The icon as a picture `size` pixels square; with `masked`, cut to the
/// rounded square the system shows it in.
pub fn draw(size: f32, masked: bool, motion: Motion) -> Root {
    Root::new(size)
        .height(size)
        .children(square(size, masked, motion))
}

/// The icon as an element `size` pixels square, to place in a larger
/// picture.
pub fn square(size: f32, masked: bool, motion: Motion) -> Element {
    let scale = size / MASTER;
    let art = BoxNode::new()
        .position_type(PositionType::Absolute)
        .position(all(Some(px(0.0))))
        .width(px(MASTER))
        .height(px(MASTER))
        .transform(Transform {
            scale_x: scale,
            scale_y: scale,
            origin: (Length::ZERO, Length::ZERO),
            ..Transform::default()
        })
        .children(bubble(scale, motion));
    let mut square = BoxNode::new()
        .width(px(size))
        .height(px(size))
        .position_type(PositionType::Relative)
        .overflow(Overflow::Hidden)
        .children(art);
    if masked {
        square = square.border_radius(size * MASK_RADIUS_SHARE);
    }
    square
}

// MARK: - Building blocks, all in master units

fn colour(value: &str) -> ColorValue {
    ColorValue::Rgba(hex(value))
}

fn stops(colours: &[(&str, f32)]) -> Vec<GradientStop> {
    colours
        .iter()
        .map(|(value, offset)| GradientStop {
            offset: *offset,
            color: colour(value),
        })
        .collect()
}

/// A gradient along `angle` degrees: 180 runs top to bottom.
fn linear(angle: f32, colours: &[(&str, f32)]) -> PathPaint {
    PathPaint::Gradient(Gradient {
        geometry: GradientGeometry::Linear {
            direction: LinearDirection::Angle(angle),
        },
        stops: stops(colours),
    })
}

/// A gradient out from (`x`, `y`), as shares of what it fills.
fn radial(x: f32, y: f32, colours: &[(&str, f32)]) -> Gradient {
    Gradient {
        geometry: GradientGeometry::Radial {
            at: (Length::Percent(x), Length::Percent(y)),
        },
        stops: stops(colours),
    }
}

/// A layer covering the whole master square.
fn layer(node: Element) -> Element {
    node.position_type(PositionType::Absolute)
        .position(all(Some(px(0.0))))
        .width(px(MASTER))
        .height(px(MASTER))
}

fn background(gradient: Gradient) -> Element {
    layer(BoxNode::new().gradient(gradient))
}

/// A filled shape. Its gradient spans the shape's own bounds.
fn shape(d: &str, paint: PathPaint) -> Element {
    layer(
        PathNode::d(d)
            .fill(Some(paint))
            .view_box(Some((0.0, 0.0, MASTER, MASTER))),
    )
}

/// A stroked line, round at its ends.
fn line(d: &str, ink: &str, width: f32) -> Element {
    layer(
        PathNode::d(d)
            .fill(None)
            .stroke(Some(PathPaint::Solid(colour(ink))))
            .line_cap(LineCap::Round)
            .line_width(width)
            .view_box(Some((0.0, 0.0, MASTER, MASTER))),
    )
}

/// Only the inside of `d` shows.
///
/// The mask goes on a box around the node so that it cuts the node's
/// blurred result, as CSS orders a filter and a mask. On the node itself,
/// meo-canvas 0.2.1 blurs after masking and the blur spreads past the edge.
/// Once a release after 0.2.1 includes meo-canvas#268, the mask can go on
/// the node.
fn clip(node: Element, d: &str) -> Element {
    layer(BoxNode::new().children(node)).mask(Mask::Path {
        data: d.to_owned(),
        fill_rule: FillRule::NonZero,
    })
}

/// The node, softened by `radius` master units at pixel scale `k`.
///
/// meo-canvas 0.2.1 does not scale a blur by the transform that scales the
/// art, so it is given in pixels here. Once a release after 0.2.1 includes
/// meo-canvas#268, the radius is given in master units and `k` goes.
fn blurred(node: Element, radius: f32, k: f32) -> Element {
    node.filter(format!("blur({}px)", radius * k))
}

/// Soft light pooled around (`cx`, `cy`) with radius `r`: three blurred
/// discs, wide and deep, middle and gold, small and pale.
///
/// Solid discs, since meo-canvas 0.2.1 ignores the filter on a path filled
/// with a radial gradient. Once a release after 0.2.1 includes
/// meo-canvas#268, one blurred radial gradient can replace them.
fn glow(cx: f32, cy: f32, r: f32, k: f32) -> Vec<Element> {
    [
        (1.0, "#D98E33B3", 0.3),
        (0.7, "#F2BE5CE6", 0.22),
        (0.38, "#FFEDB8", 0.16),
    ]
    .into_iter()
    .map(|(share, ink, soft)| {
        blurred(
            shape(&circle(cx, cy, r * share), PathPaint::Solid(colour(ink))),
            r * soft,
            k,
        )
    })
    .collect()
}

fn circle(cx: f32, cy: f32, r: f32) -> String {
    format!(
        "M{} {cy} a{r} {r} 0 1 0 {} 0 a{r} {r} 0 1 0 {} 0 Z",
        cx - r,
        2.0 * r,
        -2.0 * r
    )
}

// MARK: - The bubble

/// One champagne bubble of glass rising over a graphite field: what shows
/// through it is warm and golden. The cuvée's bubble is the lens through
/// which games see the Mac as something richer than it is.
fn bubble(k: f32, motion: Motion) -> Vec<Element> {
    let cx = BUBBLE_X;
    let cy = BUBBLE_Y - BUBBLE_LIFT * motion.breath;
    let sphere = circle(cx, cy, BUBBLE_R);
    let mut layers = vec![
        background(radial(
            0.5,
            0.3,
            &[("#3A4150", 0.0), ("#1E222C", 0.62), ("#101218", 1.0)],
        )),
        // Clear glass: the field shows through, a shade lighter.
        shape(&sphere, PathPaint::Solid(colour("#FFFFFF0F"))),
        // The light it gathers: gold, pooled in its lower half, as a lit
        // bubble focuses what passes through it. It swells as it breathes.
        clip(
            layer(BoxNode::new().children(glow(
                cx,
                cy + 130.0,
                230.0 * (1.0 + GLOW_SWELL * motion.breath),
                k,
            ))),
            &sphere,
        ),
        // The rim, bright where the glass is seen edge on.
        clip(
            blurred(line(&sphere, "#E9EDF5", 30.0), 14.0, k).opacity(0.55),
            &sphere,
        ),
        // The sky reflected in the upper half.
        clip(
            shape(
                &sphere,
                linear(
                    180.0,
                    &[("#FFFFFF66", 0.0), ("#FFFFFF14", 0.34), ("#FFFFFF00", 0.46)],
                ),
            ),
            &sphere,
        ),
        // One soft highlight, upper left.
        clip(
            blurred(
                line(
                    &format!(
                        "M{} {} C{} {} {} {} {} {}",
                        cx - 210.0,
                        cy - 40.0,
                        cx - 200.0,
                        cy - 150.0,
                        cx - 130.0,
                        cy - 220.0,
                        cx - 30.0,
                        cy - 244.0
                    ),
                    "#FFFFFF",
                    30.0,
                ),
                12.0,
                k,
            )
            .opacity(HIGHLIGHT + HIGHLIGHT_SWELL * motion.breath),
            &sphere,
        ),
        // The edge catching light, thin and soft.
        blurred(line(&sphere, "#FFFFFF", 4.0), 1.0, k).opacity(0.45),
    ];
    // Two smaller bubbles rising after it, made the same way.
    let lifts = [motion.breath, motion.trailing];
    for (((x, y, r), (dx, dy)), lift) in FOLLOWERS.into_iter().zip(FOLLOWER_DRIFT).zip(lifts) {
        let (cx, cy) = (x + dx * lift, y + dy * lift);
        let small = circle(cx, cy, r);
        layers.push(shape(&small, PathPaint::Solid(colour("#FFFFFF0F"))));
        layers.push(clip(
            layer(BoxNode::new().children(glow(cx, cy + r * 0.45, r * 0.8, k))),
            &small,
        ));
        layers.push(clip(
            blurred(line(&small, "#E9EDF5", r * 0.14), r * 0.06, k).opacity(0.6),
            &small,
        ));
        layers.push(shape(
            &circle(cx - r * 0.36, cy - r * 0.4, r * 0.16),
            PathPaint::Solid(colour("#FFFFFFD9")),
        ));
    }
    layers
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render_png;
    use meo_canvas::Renderer;

    #[test]
    fn builds_without_a_diagnostic_at_every_size_and_through_the_loop() {
        for size in [16.0, 32.0, 256.0, MASTER] {
            for masked in [false, true] {
                for motion in [Motion::REST, Motion::at(0.25), Motion::at(0.5)] {
                    let (_, diagnostics) = draw(size, masked, motion).into_scene().unwrap();
                    assert!(
                        diagnostics.is_empty(),
                        "{size} {masked} {motion:?}: {diagnostics:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_loop_rests_at_its_ends_and_peaks_halfway() {
        assert_eq!(Motion::at(0.0).breath, 0.0);
        assert!((Motion::at(0.5).breath - 1.0).abs() < 1e-6);
        // The higher follower is behind: still rising at the bubble's peak,
        // at its own peak a trail later.
        assert!(Motion::at(0.5).trailing < 0.99);
        assert!(Motion::at(0.5 + TRAIL).trailing > 0.999);
    }

    #[test]
    fn the_end_of_the_loop_is_its_start() {
        for cycle in [0.0, 0.1, 0.37, 0.9] {
            let (a, b) = (Motion::at(cycle), Motion::at(cycle + 1.0));
            assert!((a.breath - b.breath).abs() < 1e-5, "{cycle}");
            assert!((a.trailing - b.trailing).abs() < 1e-5, "{cycle}");
        }
    }

    #[test]
    fn the_motion_moves_the_picture() {
        let renderer = Renderer::new();
        let frame = |motion| render_png(&renderer, draw(64.0, true, motion)).unwrap();
        assert_ne!(frame(Motion::REST), frame(Motion::at(0.5)));
    }
}

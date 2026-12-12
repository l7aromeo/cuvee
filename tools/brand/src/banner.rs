//! The README banner: the icon, breathing, beside the name and one line
//! saying what Cuvee does.
//!
//! One drawing in three palettes. GitHub picks the dark or the light one by
//! the reader's colour scheme; anything that ignores `<picture>` shows the
//! neutral one, a mid slate that reads on a white page and on a dark one.

use meo_canvas::scene::{BoxShadow, Gradient, GradientGeometry, GradientStop, Length};
use meo_canvas::{
    Align, Box as BoxNode, ColorValue, Column, Element, Justify, LineHeight, PageInfo, Root, Row,
    Styled, Text, hex, px,
};

use crate::icon::{self, Motion};

pub const WIDTH: f32 = 1280.0;
pub const HEIGHT: f32 = 400.0;
/// The icon's side: large enough that its light reads, small enough that
/// the name leads.
const ICON: f32 = 208.0;
/// The family the name and the line beneath it are set in, registered from
/// `fonts/` under this name. A sans without bracketed serifs, as the app's
/// own text is.
pub const TEXT_FONT: &str = "DM Sans";
/// Tightens the name a little: letters this large read loose at the
/// family's default spacing.
const NAME_TRACKING: f32 = -3.0;
const NAME: &str = "Cuvee";
/// What Cuvee does, in one line.
pub const TAGLINE: &str = "Manage GPTK and DXMT, and patch CrossOver and Yaagl.";

/// The colours one palette draws with.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    field: &'static str,
    /// The warm light behind the icon, translucent over the field. None on
    /// a near-white field, where the few 8-bit steps across so shallow a
    /// gradient show as rings.
    glow: Option<&'static str>,
    ink: &'static str,
    muted: &'static str,
    /// The icon's shadow on the field.
    shadow: &'static str,
}

pub const DARK: Theme = Theme {
    field: "#0E1015",
    glow: Some("#F2BE5C26"),
    ink: "#F2F0EB",
    muted: "#9AA0AE",
    shadow: "#00000099",
};

pub const LIGHT: Theme = Theme {
    field: "#FAF8F4",
    glow: None,
    ink: "#16181E",
    muted: "#5C6270",
    shadow: "#1E222C40",
};

/// Neither end of the range, so it is not a hole in a white page nor a
/// glare on a dark one.
pub const NEUTRAL: Theme = Theme {
    field: "#1B202B",
    glow: Some("#F2BE5C24"),
    ink: "#F2F0EB",
    muted: "#A3AABA",
    shadow: "#00000080",
};

/// The banner `page`'s way round its loop.
pub fn frame(page: PageInfo, theme: Theme) -> Element {
    let mut row = Row::new()
        .width(px(WIDTH))
        .height(px(HEIGHT))
        .padding(meo_canvas::all(px(72.0)))
        .gap(px(56.0))
        .align_items(Align::Center)
        .justify_content(Justify::Center)
        .background_color(hex(theme.field));
    if let Some(glow) = theme.glow {
        row = row.gradient(Gradient {
            geometry: GradientGeometry::Radial {
                at: (Length::Percent(0.3), Length::Percent(0.5)),
            },
            stops: vec![
                GradientStop {
                    offset: 0.0,
                    color: ColorValue::Rgba(hex(glow)),
                },
                GradientStop {
                    offset: 0.7,
                    color: ColorValue::Rgba(hex(&format!("{}00", theme.field))),
                },
            ],
        });
    }
    row.children([
        BoxNode::new()
            .border_radius(ICON * icon::MASK_RADIUS_SHARE)
            .box_shadow(vec![BoxShadow {
                offset_y: 14.0,
                blur: 36.0,
                color: ColorValue::Rgba(hex(theme.shadow)),
                ..BoxShadow::default()
            }])
            .children(icon::square(ICON, true, Motion::at(page.cycle))),
        Column::new().gap(px(14.0)).children([
            Text::new(NAME)
                .font_family(TEXT_FONT.to_owned())
                .bold()
                .letter_spacing(px(NAME_TRACKING))
                .font_size(128.0)
                .line_height(LineHeight::Number(1.0))
                .color(hex(theme.ink)),
            Text::new(TAGLINE)
                .font_family(TEXT_FONT.to_owned())
                .font_size(24.0)
                .max_width(px(680.0))
                .color(hex(theme.muted)),
        ]),
    ])
}

/// The banner as a sequence of `pages` frames round one loop.
pub fn draw(theme: Theme, pages: u32) -> Root {
    Root::new(WIDTH)
        .height(HEIGHT)
        .pages(pages)
        .page_builder(move |page| frame(page, theme))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_palette_builds_without_a_diagnostic() {
        for theme in [DARK, LIGHT, NEUTRAL] {
            let (_, diagnostics) = draw(theme, 3).into_scene().unwrap();
            assert!(diagnostics.is_empty(), "{theme:?}: {diagnostics:?}");
        }
    }
}

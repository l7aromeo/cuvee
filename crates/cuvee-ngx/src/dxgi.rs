//! The texture formats the generator takes, as `dxgiformat.h` numbers them,
//! and how it copies and reads each.

/// `DXGI_FORMAT` values the generator names.
pub mod format {
    pub const R32G32B32A32_TYPELESS: i32 = 1;
    pub const R32G32B32A32_FLOAT: i32 = 2;
    pub const R16G16B16A16_TYPELESS: i32 = 9;
    pub const R16G16B16A16_FLOAT: i32 = 10;
    pub const R32G32_TYPELESS: i32 = 15;
    pub const R32G32_FLOAT: i32 = 16;
    pub const R32G8X24_TYPELESS: i32 = 19;
    pub const D32_FLOAT_S8X24_UINT: i32 = 20;
    pub const R32_FLOAT_X8X24_TYPELESS: i32 = 21;
    pub const R10G10B10A2_TYPELESS: i32 = 23;
    pub const R10G10B10A2_UNORM: i32 = 24;
    pub const R11G11B10_FLOAT: i32 = 26;
    pub const R8G8B8A8_TYPELESS: i32 = 27;
    pub const R8G8B8A8_UNORM: i32 = 28;
    pub const R8G8B8A8_UNORM_SRGB: i32 = 29;
    pub const R16G16_TYPELESS: i32 = 33;
    pub const R16G16_FLOAT: i32 = 34;
    pub const R32_TYPELESS: i32 = 39;
    pub const D32_FLOAT: i32 = 40;
    pub const R32_FLOAT: i32 = 41;
    pub const R24G8_TYPELESS: i32 = 44;
    pub const D24_UNORM_S8_UINT: i32 = 45;
    pub const R24_UNORM_X8_TYPELESS: i32 = 46;
    pub const B8G8R8A8_UNORM: i32 = 87;
    pub const B8G8R8A8_TYPELESS: i32 = 90;
    pub const B8G8R8A8_UNORM_SRGB: i32 = 91;
}

use format::*;

/// A format's copyable family, and the format the passes view it as.
///
/// The generator copies a game's texture into one of its own made in the
/// typeless format, which any format of the family can be copied into, and
/// reads it through `view`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Family {
    pub typeless: i32,
    pub view: i32,
}

const fn family(typeless: i32, view: i32) -> Option<Family> {
    Some(Family { typeless, view })
}

/// The family of a colour format, read as stored: sRGB formats are read as
/// UNORM, and the passes blend the stored values as for every other format.
pub const fn colour(format: i32) -> Option<Family> {
    match format {
        R8G8B8A8_TYPELESS | R8G8B8A8_UNORM | R8G8B8A8_UNORM_SRGB => {
            family(R8G8B8A8_TYPELESS, R8G8B8A8_UNORM)
        }
        B8G8R8A8_UNORM | B8G8R8A8_TYPELESS | B8G8R8A8_UNORM_SRGB => {
            family(B8G8R8A8_TYPELESS, B8G8R8A8_UNORM)
        }
        R10G10B10A2_TYPELESS | R10G10B10A2_UNORM => family(R10G10B10A2_TYPELESS, R10G10B10A2_UNORM),
        R16G16B16A16_TYPELESS | R16G16B16A16_FLOAT => {
            family(R16G16B16A16_TYPELESS, R16G16B16A16_FLOAT)
        }
        R32G32B32A32_TYPELESS | R32G32B32A32_FLOAT => {
            family(R32G32B32A32_TYPELESS, R32G32B32A32_FLOAT)
        }
        R11G11B10_FLOAT => family(R11G11B10_FLOAT, R11G11B10_FLOAT),
        _ => None,
    }
}

/// The family of a depth format. Depth with stencil is two planes: the copy
/// keeps both, and the passes read the depth plane, as a float in [0, 1].
pub const fn depth(format: i32) -> Option<Family> {
    match format {
        R32_TYPELESS | D32_FLOAT | R32_FLOAT => family(R32_TYPELESS, R32_FLOAT),
        R32G8X24_TYPELESS | D32_FLOAT_S8X24_UINT | R32_FLOAT_X8X24_TYPELESS => {
            family(R32G8X24_TYPELESS, R32_FLOAT_X8X24_TYPELESS)
        }
        R24G8_TYPELESS | D24_UNORM_S8_UINT | R24_UNORM_X8_TYPELESS => {
            family(R24G8_TYPELESS, R24_UNORM_X8_TYPELESS)
        }
        _ => None,
    }
}

/// The family of a motion vector format: two channels, 16- or 32-bit float.
pub const fn motion(format: i32) -> Option<Family> {
    match format {
        R16G16_TYPELESS | R16G16_FLOAT => family(R16G16_TYPELESS, R16G16_FLOAT),
        R32G32_TYPELESS | R32G32_FLOAT => family(R32G32_TYPELESS, R32G32_FLOAT),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every member of a family, and what the family is.
    fn members(of: fn(i32) -> Option<Family>) -> Vec<(i32, Family)> {
        (0..=120)
            .filter_map(|f| of(f).map(|family| (f, family)))
            .collect()
    }

    #[test]
    fn colour_families() {
        let rgba8 = family(R8G8B8A8_TYPELESS, R8G8B8A8_UNORM);
        let bgra8 = family(B8G8R8A8_TYPELESS, B8G8R8A8_UNORM);
        let rgb10a2 = family(R10G10B10A2_TYPELESS, R10G10B10A2_UNORM);
        let rgba16 = family(R16G16B16A16_TYPELESS, R16G16B16A16_FLOAT);
        let rgba32 = family(R32G32B32A32_TYPELESS, R32G32B32A32_FLOAT);
        let r11 = family(R11G11B10_FLOAT, R11G11B10_FLOAT);
        let expected = [
            (R32G32B32A32_TYPELESS, rgba32),
            (R32G32B32A32_FLOAT, rgba32),
            (R16G16B16A16_TYPELESS, rgba16),
            (R16G16B16A16_FLOAT, rgba16),
            (R10G10B10A2_TYPELESS, rgb10a2),
            (R10G10B10A2_UNORM, rgb10a2),
            (R11G11B10_FLOAT, r11),
            (R8G8B8A8_TYPELESS, rgba8),
            (R8G8B8A8_UNORM, rgba8),
            (R8G8B8A8_UNORM_SRGB, rgba8),
            (B8G8R8A8_UNORM, bgra8),
            (B8G8R8A8_TYPELESS, bgra8),
            (B8G8R8A8_UNORM_SRGB, bgra8),
        ];
        let expected: Vec<(i32, Family)> = expected
            .iter()
            .map(|&(f, family)| (f, family.unwrap()))
            .collect();
        assert_eq!(members(colour), expected);
    }

    #[test]
    fn depth_families() {
        let r32 = family(R32_TYPELESS, R32_FLOAT).unwrap();
        let r32s8 = family(R32G8X24_TYPELESS, R32_FLOAT_X8X24_TYPELESS).unwrap();
        let r24s8 = family(R24G8_TYPELESS, R24_UNORM_X8_TYPELESS).unwrap();
        assert_eq!(
            members(depth),
            vec![
                (R32G8X24_TYPELESS, r32s8),
                (D32_FLOAT_S8X24_UINT, r32s8),
                (R32_FLOAT_X8X24_TYPELESS, r32s8),
                (R32_TYPELESS, r32),
                (D32_FLOAT, r32),
                (R32_FLOAT, r32),
                (R24G8_TYPELESS, r24s8),
                (D24_UNORM_S8_UINT, r24s8),
                (R24_UNORM_X8_TYPELESS, r24s8),
            ]
        );
    }

    #[test]
    fn motion_families() {
        let rg16 = family(R16G16_TYPELESS, R16G16_FLOAT).unwrap();
        let rg32 = family(R32G32_TYPELESS, R32G32_FLOAT).unwrap();
        assert_eq!(
            members(motion),
            vec![
                (R32G32_TYPELESS, rg32),
                (R32G32_FLOAT, rg32),
                (R16G16_TYPELESS, rg16),
                (R16G16_FLOAT, rg16),
            ]
        );
    }
}

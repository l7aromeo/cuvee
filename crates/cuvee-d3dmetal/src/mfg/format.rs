//! The Metal pixel formats the generator takes, by their `MTLPixelFormat`
//! values, which Apple's headers fix.

pub const R32_FLOAT: u64 = 55;
pub const RG16_FLOAT: u64 = 65;
pub const RGBA8_UNORM: u64 = 70;
pub const RGBA8_UNORM_SRGB: u64 = 71;
pub const BGRA8_UNORM: u64 = 80;
pub const RGB10A2_UNORM: u64 = 90;
pub const RG11B10_FLOAT: u64 = 92;
pub const RG32_FLOAT: u64 = 105;
pub const RGBA16_UNORM: u64 = 110;
pub const RGBA16_FLOAT: u64 = 115;
pub const RGBA32_FLOAT: u64 = 125;

/// Colour the kernels read as float and write back: a format a shader can
/// both read and write. sRGB formats are not among them (Metal writes no
/// sRGB texture from a shader), so a game's sRGB colour stays MetalFX's.
pub fn colour(format: u64) -> bool {
    matches!(
        format,
        RGBA8_UNORM
            | BGRA8_UNORM
            | RGB10A2_UNORM
            | RG11B10_FLOAT
            | RGBA16_UNORM
            | RGBA16_FLOAT
            | RGBA32_FLOAT
    )
}

/// Depth the kernels read as one float. A depth format proper needs another
/// texture type in the kernels; D3DMetal hands depth as R32Float.
pub fn depth(format: u64) -> bool {
    format == R32_FLOAT
}

/// Motion vectors, two floats in pixels (before the game's scale).
pub fn motion(format: u64) -> bool {
    matches!(format, RG16_FLOAT | RG32_FLOAT)
}

/// A UI layer, read as float with its alpha: any colour format, sRGB too,
/// since the kernels only read it.
pub fn ui(format: u64) -> bool {
    colour(format) || format == RGBA8_UNORM_SRGB
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_takes_writable_formats_only() {
        assert!(colour(RGBA8_UNORM));
        assert!(colour(RGBA16_FLOAT));
        assert!(colour(BGRA8_UNORM));
        assert!(colour(RGB10A2_UNORM));
        assert!(colour(RG11B10_FLOAT));
        assert!(colour(RGBA16_UNORM));
        assert!(colour(RGBA32_FLOAT));
        assert!(!colour(RGBA8_UNORM_SRGB));
        assert!(!colour(R32_FLOAT));
    }

    #[test]
    fn depth_is_r32_float() {
        assert!(depth(R32_FLOAT));
        assert!(!depth(RG16_FLOAT));
    }

    #[test]
    fn motion_is_two_floats() {
        assert!(motion(RG16_FLOAT));
        assert!(motion(RG32_FLOAT));
        assert!(!motion(R32_FLOAT));
    }

    #[test]
    fn ui_may_be_srgb() {
        assert!(ui(RGBA8_UNORM_SRGB));
        assert!(ui(RGBA8_UNORM));
        assert!(!ui(R32_FLOAT));
    }
}

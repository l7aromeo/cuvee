//! The Metal pixel formats the generator takes, by their `MTLPixelFormat`
//! values, which Apple's headers fix, and the names of those it refuses.

/// The HUD found in a frame: 1 where found (the generator's own).
pub const R8_UNORM: u64 = 10;
/// The HUD finder's count per pixel (the generator's own).
pub const R8_UINT: u64 = 13;
pub const R16_UNORM: u64 = 20;
pub const R16_FLOAT: u64 = 25;
/// A composited UI's k kept for the next frame (the generator's own).
pub const R16_UINT: u64 = 23;
/// A composited UI kept for the next frame, and its tiles (the generator's
/// own).
pub const R32_UINT: u64 = 53;
pub const R32_FLOAT: u64 = 55;
pub const RG16_UNORM: u64 = 60;
pub const RG16_SNORM: u64 = 62;
pub const RG16_FLOAT: u64 = 65;
pub const RGBA8_UNORM: u64 = 70;
pub const RGBA8_UNORM_SRGB: u64 = 71;
pub const BGRA8_UNORM: u64 = 80;
pub const BGRA8_UNORM_SRGB: u64 = 81;
pub const RGB10A2_UNORM: u64 = 90;
pub const RG11B10_FLOAT: u64 = 92;
pub const RGB9E5_FLOAT: u64 = 93;
pub const BGR10A2_UNORM: u64 = 94;
pub const RG32_FLOAT: u64 = 105;
pub const RGBA16_UNORM: u64 = 110;
pub const RGBA16_SNORM: u64 = 112;
pub const RGBA16_FLOAT: u64 = 115;
pub const RGBA32_FLOAT: u64 = 125;
pub const DEPTH16_UNORM: u64 = 250;
pub const DEPTH32_FLOAT: u64 = 252;
pub const STENCIL8: u64 = 253;
pub const DEPTH24_UNORM_STENCIL8: u64 = 255;
pub const DEPTH32_FLOAT_STENCIL8: u64 = 260;
pub const X32_STENCIL8: u64 = 261;
pub const X24_STENCIL8: u64 = 262;
pub const BGRA10_XR: u64 = 552;
pub const BGRA10_XR_SRGB: u64 = 553;
pub const BGR10_XR: u64 = 554;
pub const BGR10_XR_SRGB: u64 = 555;

/// Colour the kernels read as float and write back, in the values the CPU
/// model works in: unsigned normalised or float formats with alpha, which a
/// shader can both read and write. Refused, so the frame stays MetalFX's:
/// sRGB formats, which a read turns linear, so blends and the composited
/// UI's difference would not be taken on the stored values (a D3D12 swap
/// chain is never sRGB, so games present none); RG11B10Float and RGB9E5,
/// which have no alpha and too few bits to stay within a step of the model;
/// and the extended-range XR formats.
pub fn colour(format: u64) -> bool {
    matches!(
        format,
        RGBA8_UNORM
            | BGRA8_UNORM
            | RGB10A2_UNORM
            | BGR10A2_UNORM
            | RGBA16_UNORM
            | RGBA16_FLOAT
            | RGBA32_FLOAT
    )
}

/// Colour formats of 32 bits a channel. The resolve reads colour through a
/// linear sampler, which on these is defined only where the GPU filters
/// 32-bit float (`MTLDevice.supports32BitFloatFiltering`).
pub fn float32(format: u64) -> bool {
    format == RGBA32_FLOAT
}

/// Depth the generator takes: R32Float, which the kernels read as it is, or
/// a depth format ([`depth_format`]).
pub fn depth(format: u64) -> bool {
    format == R32_FLOAT || depth_format(format)
}

/// A depth format proper, which kernels can read only as a depth texture, so
/// the generator first reads it into an R32Float texture of its own.
/// D3DMetal hands its interpolator Depth32Float_Stencil8, which is also what
/// a D24S8 resource becomes on Apple GPUs. Depth24Unorm_Stencil8 exists on
/// no Apple GPU; the stencil-only formats hold no depth.
pub fn depth_format(format: u64) -> bool {
    matches!(
        format,
        DEPTH16_UNORM | DEPTH32_FLOAT | DEPTH32_FLOAT_STENCIL8
    )
}

/// Motion vectors, two floats in pixels (before the game's scale).
pub fn motion(format: u64) -> bool {
    matches!(format, RG16_FLOAT | RG32_FLOAT)
}

/// A UI layer, or the UI composited over the colour: the colour formats, for
/// the same reasons.
pub fn ui(format: u64) -> bool {
    colour(format)
}

/// The Metal names of the formats the generator takes and of those a game's
/// frame may plausibly hold instead.
const NAMES: [(u64, &str); 30] = [
    (R16_UNORM, "R16Unorm"),
    (R16_FLOAT, "R16Float"),
    (R32_FLOAT, "R32Float"),
    (RG16_UNORM, "RG16Unorm"),
    (RG16_SNORM, "RG16Snorm"),
    (RG16_FLOAT, "RG16Float"),
    (RGBA8_UNORM, "RGBA8Unorm"),
    (RGBA8_UNORM_SRGB, "RGBA8Unorm_sRGB"),
    (BGRA8_UNORM, "BGRA8Unorm"),
    (BGRA8_UNORM_SRGB, "BGRA8Unorm_sRGB"),
    (RGB10A2_UNORM, "RGB10A2Unorm"),
    (RG11B10_FLOAT, "RG11B10Float"),
    (RGB9E5_FLOAT, "RGB9E5Float"),
    (BGR10A2_UNORM, "BGR10A2Unorm"),
    (RG32_FLOAT, "RG32Float"),
    (RGBA16_UNORM, "RGBA16Unorm"),
    (RGBA16_SNORM, "RGBA16Snorm"),
    (RGBA16_FLOAT, "RGBA16Float"),
    (RGBA32_FLOAT, "RGBA32Float"),
    (DEPTH16_UNORM, "Depth16Unorm"),
    (DEPTH32_FLOAT, "Depth32Float"),
    (STENCIL8, "Stencil8"),
    (DEPTH24_UNORM_STENCIL8, "Depth24Unorm_Stencil8"),
    (DEPTH32_FLOAT_STENCIL8, "Depth32Float_Stencil8"),
    (X32_STENCIL8, "X32_Stencil8"),
    (X24_STENCIL8, "X24_Stencil8"),
    (BGRA10_XR, "BGRA10_XR"),
    (BGRA10_XR_SRGB, "BGRA10_XR_sRGB"),
    (BGR10_XR, "BGR10_XR"),
    (BGR10_XR_SRGB, "BGR10_XR_sRGB"),
];

/// The format's Metal name, for the formats the generator takes and those
/// a game's frame may plausibly hold instead; None for the rest.
pub fn name(format: u64) -> Option<&'static str> {
    NAMES
        .iter()
        .find(|(value, _)| *value == format)
        .map(|(_, name)| *name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_takes_writable_formats_in_stored_values() {
        for taken in [
            RGBA8_UNORM,
            BGRA8_UNORM,
            RGB10A2_UNORM,
            BGR10A2_UNORM,
            RGBA16_UNORM,
            RGBA16_FLOAT,
            RGBA32_FLOAT,
        ] {
            assert!(colour(taken), "{taken}");
        }
        for refused in [
            RGBA8_UNORM_SRGB,
            BGRA8_UNORM_SRGB,
            RG11B10_FLOAT,
            RGB9E5_FLOAT,
            BGRA10_XR,
            BGR10_XR,
            RGBA16_SNORM,
            R32_FLOAT,
        ] {
            assert!(!colour(refused), "{refused}");
        }
    }

    #[test]
    fn depth_is_r32_float_or_a_depth_format() {
        assert!(depth(R32_FLOAT));
        assert!(depth(DEPTH16_UNORM));
        assert!(depth(DEPTH32_FLOAT));
        assert!(depth(DEPTH32_FLOAT_STENCIL8));
        for refused in [
            RG16_FLOAT,
            R16_FLOAT,
            R16_UNORM,
            DEPTH24_UNORM_STENCIL8,
            STENCIL8,
            X32_STENCIL8,
            X24_STENCIL8,
        ] {
            assert!(!depth(refused), "{refused}");
        }
    }

    #[test]
    fn only_depth_formats_are_read_into_r32_float() {
        assert!(depth_format(DEPTH16_UNORM));
        assert!(depth_format(DEPTH32_FLOAT));
        assert!(depth_format(DEPTH32_FLOAT_STENCIL8));
        assert!(!depth_format(R32_FLOAT));
    }

    #[test]
    fn motion_is_two_floats() {
        assert!(motion(RG16_FLOAT));
        assert!(motion(RG32_FLOAT));
        assert!(!motion(RG16_UNORM));
        assert!(!motion(RG16_SNORM));
        assert!(!motion(R32_FLOAT));
    }

    #[test]
    fn ui_is_a_colour_format() {
        assert!(ui(RGBA8_UNORM));
        assert!(ui(BGRA8_UNORM));
        assert!(!ui(RGBA8_UNORM_SRGB));
        assert!(!ui(R32_FLOAT));
    }

    #[test]
    fn formats_are_named_as_metal_names_them() {
        assert_eq!(name(DEPTH32_FLOAT_STENCIL8), Some("Depth32Float_Stencil8"));
        assert_eq!(name(DEPTH24_UNORM_STENCIL8), Some("Depth24Unorm_Stencil8"));
        assert_eq!(name(BGRA8_UNORM_SRGB), Some("BGRA8Unorm_sRGB"));
        assert_eq!(name(RG16_SNORM), Some("RG16Snorm"));
        assert_eq!(name(1), None);
    }

    #[test]
    fn every_name_is_one_value_s() {
        for (i, (value, name)) in NAMES.iter().enumerate() {
            assert!(
                NAMES[i + 1..].iter().all(|(v, n)| v != value && n != name),
                "{name}"
            );
        }
    }
}

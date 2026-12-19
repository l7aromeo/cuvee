//! NGX's names and numbers the library uses, from NVIDIA's public NGX
//! headers (`nvsdk_ngx.h`, `nvsdk_ngx_defs.h`).

/// `NVSDK_NGX_Result_Success`.
pub const SUCCESS: u32 = 1;

/// Whether an NGX result is a success: NGX sets the high bits on failures.
pub fn succeeded(result: u32) -> bool {
    /// `NVSDK_NGX_Result_FAIL_Flag`, which every failure carries.
    const FAIL_FLAG: u32 = 0xBAD0_0000;
    result & FAIL_FLAG != FAIL_FLAG
}

/// The `DLSSG.*` parameters the library reads or answers, as the C strings
/// NGX's parameter object takes.
pub mod key {
    use std::ffi::CStr;

    /// Most frames generated per real frame; D3DMetal does not answer it,
    /// so Streamline offers 2x only until the library does.
    pub const MULTI_FRAME_COUNT_MAX: &CStr = c"DLSSG.MultiFrameCountMax";
    pub const MULTI_FRAME_COUNT: &CStr = c"DLSSG.MultiFrameCount";
    pub const MULTI_FRAME_INDEX: &CStr = c"DLSSG.MultiFrameIndex";
    pub const RESET: &CStr = c"DLSSG.Reset";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_carry_the_fail_flag() {
        assert!(succeeded(SUCCESS));
        assert!(!succeeded(0xBAD0_0000));
        assert!(!succeeded(0xBAD0_0005));
        assert!(succeeded(0));
    }
}

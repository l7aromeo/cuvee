//! NGX's names and numbers the layer uses, from NVIDIA's public NGX
//! headers (`nvsdk_ngx.h`, `nvsdk_ngx_defs.h`) and the exports of the Game
//! Porting Toolkit's `nvngx.dll`.

/// `NVSDK_NGX_Result_Success`.
pub const SUCCESS: u32 = 1;
/// `NVSDK_NGX_Result_Fail`: the answer of an export the real file lacks.
pub const FAIL: u32 = 0xBAD0_0000;

/// The exports the layer passes straight to the real `nvngx.dll`: each is a
/// jump to the same export there, whatever its arguments.
pub const FORWARDED: [&str; 24] = [
    "NVSDK_NGX_D3D11_AllocateParameters",
    "NVSDK_NGX_D3D11_CreateFeature",
    "NVSDK_NGX_D3D11_DestroyParameters",
    "NVSDK_NGX_D3D11_EvaluateFeature",
    "NVSDK_NGX_D3D11_GetCapabilityParameters",
    "NVSDK_NGX_D3D11_GetFeatureRequirements",
    "NVSDK_NGX_D3D11_GetParameters",
    "NVSDK_NGX_D3D11_GetScratchBufferSize",
    "NVSDK_NGX_D3D11_Init",
    "NVSDK_NGX_D3D11_Init_Ext",
    "NVSDK_NGX_D3D11_Init_ProjectID",
    "NVSDK_NGX_D3D11_ReleaseFeature",
    "NVSDK_NGX_D3D11_Shutdown",
    "NVSDK_NGX_D3D11_Shutdown1",
    "NVSDK_NGX_D3D12_AllocateParameters",
    "NVSDK_NGX_D3D12_CreateFeature",
    "NVSDK_NGX_D3D12_DestroyParameters",
    "NVSDK_NGX_D3D12_GetCapabilityParameters",
    "NVSDK_NGX_D3D12_GetFeatureRequirements",
    "NVSDK_NGX_D3D12_GetParameters",
    "NVSDK_NGX_D3D12_GetScratchBufferSize",
    "NVSDK_NGX_D3D12_Init",
    "NVSDK_NGX_D3D12_Init_Ext",
    "NVSDK_NGX_D3D12_Init_ProjectID",
];

/// The exports the layer answers itself, calling the real one where it
/// passes the call on: Evaluate routes frames, and the others wait for the
/// generator's GPU work before the feature or NGX goes.
pub const OWN: [&str; 4] = [
    "NVSDK_NGX_D3D12_EvaluateFeature",
    "NVSDK_NGX_D3D12_ReleaseFeature",
    "NVSDK_NGX_D3D12_Shutdown",
    "NVSDK_NGX_D3D12_Shutdown1",
];

/// Every export of the real file, which the layer exports too.
pub const EXPORTS: usize = FORWARDED.len() + OWN.len();

/// The `DLSSG.*` parameters the layer reads, as the C strings NGX's
/// parameter object takes.
pub mod key {
    use std::ffi::CStr;

    pub const MULTI_FRAME_COUNT: &CStr = c"DLSSG.MultiFrameCount";
    pub const MULTI_FRAME_INDEX: &CStr = c"DLSSG.MultiFrameIndex";
    pub const RESET: &CStr = c"DLSSG.Reset";
    pub const BACKBUFFER: &CStr = c"DLSSG.Backbuffer";
    pub const HUDLESS: &CStr = c"DLSSG.HUDLess";
    pub const UI: &CStr = c"DLSSG.UI";
    pub const DEPTH: &CStr = c"DLSSG.Depth";
    pub const MOTION: &CStr = c"DLSSG.MVecs";
    pub const MOTION_SCALE_X: &CStr = c"DLSSG.MvecScaleX";
    pub const MOTION_SCALE_Y: &CStr = c"DLSSG.MvecScaleY";
    pub const DEPTH_INVERTED: &CStr = c"DLSSG.DepthInverted";
    pub const OUTPUT: &CStr = c"DLSSG.OutputInterpolated";
    pub const QUEUE: &CStr = c"DLSSG.CmdQueue";
}

/// Which colour the generator works from. The HUD-less colour only with a
/// UI layer to lay back over every phase: without one the HUD would be
/// missing from generated frames, so the backbuffer, HUD drawn in, is used.
/// Returns the colour and the UI layer to composite, either may be absent.
pub fn colour_and_ui<T: Copy>(
    backbuffer: Option<T>,
    hudless: Option<T>,
    ui: Option<T>,
) -> (Option<T>, Option<T>) {
    match (hudless, ui) {
        (Some(hudless), Some(ui)) => (Some(hudless), Some(ui)),
        _ => (backbuffer, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layer_exports_the_real_file_s_28_names_once() {
        let mut all: Vec<&str> = FORWARDED.iter().chain(&OWN).copied().collect();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), 28);
        assert_eq!(EXPORTS, 28);
        assert!(all.iter().all(|n| n.starts_with("NVSDK_NGX_D3D1")));
    }

    #[test]
    fn hudless_colour_only_with_a_ui_layer() {
        assert_eq!(colour_and_ui(Some(1), Some(2), Some(3)), (Some(2), Some(3)));
        assert_eq!(colour_and_ui(Some(1), Some(2), None), (Some(1), None));
        assert_eq!(colour_and_ui(Some(1), None, Some(3)), (Some(1), None));
        assert_eq!(colour_and_ui(None, None, None), (None::<u8>, None));
    }
}

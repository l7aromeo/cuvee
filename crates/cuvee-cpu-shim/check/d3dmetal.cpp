// Stands for D3DMetal behind the library in front of it, in
// `just check-d3dmetal-library`: what a game asks of NVIDIA's interfaces gets
// the answer it gets from D3DMetal alone.
#include "ngx.h"
#include <string.h>

extern "C" int D3D12CreateDevice(void) { return 0; }

static WINDOWS int answer(void) { return 0; }

// NVAPI finds its functions by a number (nvapi_interface.h). D3DMetal has
// these two for ray tracing, and none for opacity micromaps.
extern "C" WINDOWS void *nvapi_QueryInterface(unsigned id) {
    const unsigned get_prebuild_info = 0x8d025b77; // NvAPI_D3D12_GetRaytracingAccelerationStructurePrebuildInfoEx
    const unsigned build = 0xe24ead45;             // NvAPI_D3D12_BuildRaytracingAccelerationStructureEx
    return id == get_prebuild_info || id == build ? (void *)answer : nullptr;
}

// One frame between two of the game's: 2x.
static int most_frames = 1;
static NVSDK_NGX_Parameter parameters;

void NVSDK_NGX_Parameter::Set(const char *name, int value) {
    if (strcmp(name, MOST_FRAMES) == 0) most_frames = value;
}

unsigned NVSDK_NGX_Parameter::Get(const char *name, int *value) const {
    const unsigned success = 1, unknown = 0xbad00000;
    if (strcmp(name, MOST_FRAMES) != 0) return unknown;
    *value = most_frames;
    return success;
}

extern "C" WINDOWS unsigned NVSDK_NGX_D3D12_GetCapabilityParameters(NVSDK_NGX_Parameter **out) {
    *out = &parameters;
    return 1;
}

// Does what a game does first with D3DMetal, in `just check-d3dmetal-library`:
// opens it through the libd3dshared it is given, makes a device, presents a
// frame and asks NVIDIA's interfaces what it may use. Prints the GPU on one
// line, and on the next the file that answered and what it got. Ends with 2
// where something failed.
#import <Metal/Metal.h>
#import <QuartzCore/CAMetalLayer.h>
#include <dlfcn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "ngx.h"

// NvAPI_D3D12_GetRaytracingOpacityMicromapArrayPrebuildInfo, by which a game
// finds out whether it may use opacity micromaps (nvapi_interface.h).
static const unsigned micromap_arrays = 0x4726d180;

static void fail(const char *what) {
    fprintf(stderr, "%s\n", what);
    exit(2);
}

static void *open_d3dmetal(const char *shared) {
    void *library = dlopen(shared, RTLD_NOW);
    if (library == nullptr) fail(dlerror());
    void *d3dmetal = ((void *(*)(void))dlsym(library, "open_d3dmetal"))();
    if (d3dmetal == nullptr) fail(dlerror());
    return d3dmetal;
}

static void *function(void *d3dmetal, const char *name) {
    void *found = dlsym(d3dmetal, name);
    if (found == nullptr) fail(dlerror());
    return found;
}

static void describe(id<MTLDevice> device) {
    int family = 0;
    while ([device supportsFamily:(MTLGPUFamily)(MTLGPUFamilyApple1 + family)]) family++;
    bool metal_4 = false;
    if (@available(macOS 26, *)) metal_4 = [device supportsFamily:MTLGPUFamilyMetal4];
    printf("%s, Apple family %d, %s\n", device.name.UTF8String, family, metal_4 ? "Metal 4" : "no Metal 4");
}

static void present(id<MTLDevice> device) {
    CAMetalLayer *layer = [CAMetalLayer layer];
    layer.device = device;
    layer.drawableSize = CGSizeMake(640, 360);
    id<CAMetalDrawable> drawable = [layer nextDrawable];
    if (drawable == nil) fail("the layer has no drawable");
    MTLRenderPassDescriptor *clear = [MTLRenderPassDescriptor renderPassDescriptor];
    clear.colorAttachments[0].texture = drawable.texture;
    clear.colorAttachments[0].loadAction = MTLLoadActionClear;
    clear.colorAttachments[0].storeAction = MTLStoreActionStore;
    id<MTLCommandBuffer> frame = [[device newCommandQueue] commandBuffer];
    [[frame renderCommandEncoderWithDescriptor:clear] endEncoding];
    [frame presentDrawable:drawable];
    [frame commit];
    [frame waitUntilCompleted];
    if (frame.status != MTLCommandBufferStatusCompleted) fail(frame.error.description.UTF8String);
}

int main(int count, char **arguments) {
    @autoreleasepool {
        if (count != 2) fail("usage: game <libd3dshared.dylib>");
        void *d3dmetal = open_d3dmetal(arguments[1]);
        ((int (*)(void))function(d3dmetal, "D3D12CreateDevice"))();
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        if (device == nil) fail("this Mac has no Metal device");
        describe(device);
        present(device);

        auto nvapi = (WINDOWS void *(*)(unsigned))function(d3dmetal, "nvapi_QueryInterface");
        auto ngx = (WINDOWS unsigned (*)(NVSDK_NGX_Parameter **))function(
            d3dmetal, "NVSDK_NGX_D3D12_GetCapabilityParameters");
        NVSDK_NGX_Parameter *parameters = nullptr;
        ngx(&parameters);
        int between = 0;
        parameters->Get(MOST_FRAMES, &between);
        Dl_info answering;
        if (!dladdr((const void *)nvapi, &answering)) fail("no file holds NVAPI's functions");
        printf("%s: %s, up to %dx\n", strrchr(answering.dli_fname, '/') + 1,
            nvapi(micromap_arrays) ? "opacity micromaps" : "no opacity micromaps", between + 1);
    }
    return 0;
}

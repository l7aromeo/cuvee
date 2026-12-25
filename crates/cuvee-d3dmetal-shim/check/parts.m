// Says which parts of the library named by the first argument are on once it
// is loaded: "ray tracing" when it answers NVAPI's calls for micromap arrays,
// which the D3DMetal behind it does not, and "frame generation" when it has
// put a method of its own in place of MetalFX's. "no interpolator" stands for
// the second where MetalFX has no Metal 4 one to replace. Exits 2 when the
// library cannot be loaded.
#import <MetalFX/MetalFX.h>
#include <dlfcn.h>
#include <objc/runtime.h>
#include <stdio.h>

// The id NVAPI finds the size query for a micromap array by.
static const unsigned array_size_query = 0x4726d180;

#if defined(__x86_64__)
#define WINDOWS __attribute__((ms_abi))
#else
#define WINDOWS
#endif

static IMP interpolator(void) {
    Class descriptor = objc_getClass("MTLFXFrameInterpolatorDescriptor");
    Method method = class_getInstanceMethod(descriptor, sel_registerName("newFrameInterpolatorWithDevice:compiler:"));
    return method == NULL ? NULL : method_getImplementation(method);
}

int main(int argc, char **argv) {
    if (argc != 2) {
        fprintf(stderr, "usage: parts <library>\n");
        return 2;
    }
    IMP before = interpolator();
    void *library = dlopen(argv[1], RTLD_NOW);
    if (library == NULL) {
        fprintf(stderr, "%s\n", dlerror());
        return 2;
    }
    WINDOWS void *(*look_up)(unsigned) = dlsym(library, "nvapi_QueryInterface");
    printf("ray tracing %s, ", look_up(array_size_query) != NULL ? "on" : "off");
    if (before == NULL) {
        printf("no interpolator\n");
    } else {
        printf("frame generation %s\n", interpolator() != before ? "on" : "off");
    }
    return 0;
}

// For `just check-cpu-dylib`: a stand-in for Wine's Mac driver, winemac.so,
// which lists the GPUs through Metal as the display is set up and so makes
// the process's first Metal device.
#include <stddef.h>

extern void *MTLCopyAllDevices(void);
extern void *MTLCreateSystemDefaultDevice(void);

void *gpus(void) {
    return MTLCopyAllDevices() ? MTLCreateSystemDefaultDevice() : NULL;
}

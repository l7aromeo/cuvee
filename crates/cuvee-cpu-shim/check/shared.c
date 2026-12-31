// Stands for Apple's libd3dshared.dylib, in `just check-d3dmetal-library`:
// opens D3DMetal where it is told to, or else in its own place.
#include <dlfcn.h>
#include <stdlib.h>

void *open_d3dmetal(void) {
    const char *told = getenv("D3DMETAL_FRAMEWORK_PATH");
    return dlopen(told ? told : "@rpath/D3DMetal.framework/D3DMetal", RTLD_NOW);
}

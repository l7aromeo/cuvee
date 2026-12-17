// Stands for a library that asks getenv, in `just check-cpu-dylib`: built
// under the names of Apple's libd3dshared.dylib and D3DMetal, and of another.
#include <stdlib.h>

// Written on every call, so that a page left read-only ends the program:
// D3DMetal keeps its own data beside its pointers.
int asked;

const char *ask(const char *name) {
    asked++;
    return getenv(name);
}

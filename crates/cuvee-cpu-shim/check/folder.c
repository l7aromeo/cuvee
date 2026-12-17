// For `just check-cpu-dylib`: a program named as its first argument says,
// on standard output, the folder of Metal's shader cache after loading the
// library given second, a stand-in named winemac.so whose `gpus` makes the
// first Metal device as Wine's Mac driver does. Cuvee's library, inserted
// with DYLD_INSERT_LIBRARIES, may set the folder as the stand-in loads.
#include <CoreFoundation/CoreFoundation.h>
#include <dlfcn.h>
#include <stdio.h>
#include <stdlib.h>

// Metal's own functions; the program links Metal, as a launcher app has it
// loaded from its start.
extern CFStringRef MTLGetShaderCachePath(void);

int main(int argc, char **argv) {
    if (argc != 3) {
        fprintf(stderr, "usage: folder <program name> <winemac.so>\n");
        return 2;
    }
    setprogname(argv[1]);
    void *driver = dlopen(argv[2], RTLD_NOW);
    void *(*gpus)(void) = driver ? (void *(*)(void))dlsym(driver, "gpus") : NULL;
    if (!gpus || !gpus()) {
        fprintf(stderr, "the stand-in made no Metal device: %s\n", dlerror());
        return 2;
    }
    char path[1024] = "-";
    CFStringRef folder = MTLGetShaderCachePath();
    if (folder && !CFStringGetCString(folder, path, sizeof path, kCFStringEncodingUTF8)) {
        return 2;
    }
    printf("%s\n", path);
    return 0;
}

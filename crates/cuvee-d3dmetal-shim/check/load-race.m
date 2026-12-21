// Loads the library named by the first argument while another thread makes
// the process's first Metal device. A library whose constructor makes a
// device can hang here: dyld holds its lock while the constructor waits for
// Metal's registration, which the other thread holds while it waits for
// dyld to load Metal's GPU plugin. Exits 0 once both are done, 2 when the
// library cannot be loaded.
#import <Metal/Metal.h>
#include <dlfcn.h>
#include <pthread.h>
#include <stdio.h>

static void *make_device(void *unused) {
    (void)unused;
    (void)MTLCreateSystemDefaultDevice();
    return NULL;
}

int main(int argc, char **argv) {
    if (argc != 2) {
        fprintf(stderr, "usage: load-race <library>\n");
        return 2;
    }
    pthread_t maker;
    pthread_create(&maker, NULL, make_device, NULL);
    if (dlopen(argv[1], RTLD_NOW) == NULL) {
        fprintf(stderr, "%s\n", dlerror());
        return 2;
    }
    pthread_join(maker, NULL);
    return 0;
}

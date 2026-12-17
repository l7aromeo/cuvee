// Loads Wine's Mac driver's stand-in, the first argument, in the order the
// second names, then prints whether Metal's HUD is loaded, waiting up to a
// second for the library's own load:
// - launcher: Metal lists the GPUs, then MTL_HUD_ENABLED is set, as in a
//   CrossOver launcher app;
// - at-start: the variable is set first, so Metal loads the HUD itself;
// - no-variable: Metal lists the GPUs and the variable is never set;
// - before-gpus: the variable is set and Metal has not listed the GPUs.
#include <dlfcn.h>
#include <mach-o/dyld.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static int hud_loaded(void) {
  static const char file[] = "/libMTLHud.dylib";
  for (uint32_t i = 0; i < _dyld_image_count(); i++) {
    const char *name = _dyld_get_image_name(i);
    size_t length = name ? strlen(name) : 0;
    if (length >= sizeof file - 1 && !strcmp(name + length - (sizeof file - 1), file)) return 1;
  }
  return 0;
}

int main(int argc, char **argv) {
  if (argc != 3) return 2;
  const char *order = argv[2];
  void *metal = dlopen("/System/Library/Frameworks/Metal.framework/Metal", RTLD_NOW);
  void *(*list_gpus)(void) = metal ? (void *(*)(void))dlsym(metal, "MTLCreateSystemDefaultDevice") : NULL;
  if (!list_gpus) return 2;
  if (!strcmp(order, "at-start") || !strcmp(order, "before-gpus")) setenv("MTL_HUD_ENABLED", "1", 1);
  if (strcmp(order, "before-gpus")) list_gpus();
  if (!strcmp(order, "launcher")) setenv("MTL_HUD_ENABLED", "1", 1);
  if (!dlopen(argv[1], RTLD_NOW)) return 2;
  // The library loads the HUD on a thread of its own.
  for (int waited = 0; waited < 20 && !hud_loaded(); waited++) usleep(50000);
  printf("hud:%d\n", hud_loaded());
  return 0;
}

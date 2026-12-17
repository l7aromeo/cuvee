// Loads the libraries it is given, in order, and prints what each is told for
// the two variables the ray tracing part answers, then what the program itself
// and its environment hold, which the part must leave alone.
#include <dlfcn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern char **environ;

static const char *const names[] = {"D3DMETAL_FRAMEWORK_PATH", "MPL_ALLOW_ENCODERS_OVERLAP"};

static void print(const char *who, const char *path, const char *overlap) {
    printf("%s:%s,%s ", who, path ? path : "-", overlap ? overlap : "-");
}

int main(int count, char **libraries) {
    for (int i = 1; i < count; i++) {
        void *library = dlopen(libraries[i], RTLD_NOW);
        const char *(*ask)(const char *) = library ? dlsym(library, "ask") : NULL;
        if (!ask) {
            fprintf(stderr, "%s\n", dlerror());
            return 2;
        }
        print(strrchr(libraries[i], '/') + 1, ask(names[0]), ask(names[1]));
    }
    print("program", getenv(names[0]), getenv(names[1]));
    int held = 0;
    for (char **entry = environ; *entry; entry++)
        for (int i = 0; i < 2; i++)
            held += !strncmp(*entry, names[i], strlen(names[i]));
    printf("environ:%d\n", held);
    return 0;
}

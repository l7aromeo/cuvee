// A stand-in for D3DMetal, so that cuvee-d3dmetal.dylib loads outside Wine:
// the one symbol the library binds (D3DMetal.tbd), and NVAPI's lookup, which
// answers as D3DMetal's does for what the ray tracing part needs: it has the
// two calls that carry geometry and none of those for micromap arrays.
#if defined(__x86_64__)
#define WINDOWS __attribute__((ms_abi))
#else
#define WINDOWS
#endif

int D3D12CreateDevice(void) { return 0; }

static WINDOWS int answer(void *first, void *second) {
    (void)first;
    (void)second;
    return 0;
}

WINDOWS void *nvapi_QueryInterface(unsigned id) {
    const unsigned build = 0xe24ead45, size_query = 0x8d025b77;
    return id == build || id == size_query ? (void *)answer : 0;
}

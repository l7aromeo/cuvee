// What a game asks NVIDIA's NGX for how many frames it may have between two of
// its own, as NVIDIA's headers name it (nvsdk_ngx.h, nvsdk_ngx_params.h).

// D3DMetal's functions are called as Windows calls them.
#if defined(__x86_64__)
#define WINDOWS __attribute__((ms_abi))
#else
#define WINDOWS
#endif

// NVSDK_NGX_DLSSG_Parameter_MultiFrameCountMax
#define MOST_FRAMES "DLSSG.MultiFrameCountMax"

struct NVSDK_NGX_Parameter {
    WINDOWS virtual void Set(const char *name, int value);
    WINDOWS virtual unsigned Get(const char *name, int *value) const;
};

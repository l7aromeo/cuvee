// Cuvee's frame generator: every generated phase between two real frames at once (up to three:
// 4x's 1/4, 1/2 and 3/4), as six compute passes:
//
// 1. splat_depth: each thread reads one pixel of the newest frame and the same pixel of the
//    previous frame once, and lands each in every phase (atomic min on the depth bits);
// 2. splat_index: the same landings; the source pixel whose depth won writes its index;
// 3. resolve: per phase, blend the two candidates by t where their depths agree, else take the
//    nearer, and write the scene colour straight into the phase's output (the game's format). It
//    also empties the depth planes it read, so the next frame needs no clear pass;
// 4. fill: only holes do work. Each takes the farthest valid pixel of the nearest ring (radius 1
//    to kFillRadius) that has one;
// 5. composite: only pixels under the HUD do work.
// clear empties the depth and index planes once, before the first frame.
//
// Motion vectors point from a pixel to where it was in the previous frame; scaled by mvScale to
// pixels. Each entry point is compiled with -T cs_6_0 -E <entry> -HV 2021 -O3 (`just ngx-shaders`).

#define RS3 "RootConstants(num32BitConstants=12, b0), " \
            "DescriptorTable(SRV(t0, numDescriptors=8), UAV(u0, numDescriptors=3)), " \
            "UAV(u3), UAV(u4), UAV(u5), UAV(u6), UAV(u7), UAV(u8), UAV(u9), UAV(u10)"

struct Args {
    float3 t;         // the phases, between the previous real frame (0) and the newest (1)
    uint phases;      // how many of t are used
    uint width, height;
    float depthTol;   // relative depth gap under which two candidates are the same surface
    uint confPhase;   // 1 + the phase whose confidence the resolve records; 0 for none
    float2 mvScale;   // motion vector units to pixels
    uint depthInverted;  // 1 when the game's depth is larger nearer (DLSSG.DepthInverted)
    uint pad1;
};
ConstantBuffer<Args> a : register(b0);

Texture2D<float4> prevColor : register(t0);
Texture2D<float4> curColor : register(t1);
Texture2D<float> prevDepth : register(t2);
Texture2D<float> curDepth : register(t3);
Texture2D<float2> prevMotion : register(t4);
Texture2D<float2> curMotion : register(t5);
Texture2D<float4> ui : register(t6);
RWTexture2D<float4> out0 : register(u0);
RWTexture2D<float4> out1 : register(u1);
RWTexture2D<float4> out2 : register(u2);
// Two planes per phase (phase * 2 + 0: from the newest frame, + 1: from the previous one), each
// width * height uints: the nearest depth landing on a pixel, as float bits; kEmpty where none.
RWByteAddressBuffer best : register(u3);
RWByteAddressBuffer index : register(u4);     // same planes: which source pixel won
RWByteAddressBuffer outDepth : register(u5);  // one plane per phase: the resolved depth, kHole where none
RWByteAddressBuffer conf : register(u6);      // one plane: how far the vectors explain this pixel, 0 to 1
// One plane per phase: the colour gap (largest channel) between the two real frames' candidates
// where both land on one surface; kGapHole where none landed; kGapOther otherwise.
RWByteAddressBuffer gap : register(u7);
// u8 to u10 are bound by the root signature but no pass here uses them.

/// No source landed on this pixel.
static const uint kEmpty = 0xffffffffu;
/// Depth of a pixel still empty after the resolve (depth is 0 to 1).
static const float kHole = 2.0f;
/// Holes are below this depth once filled.
static const float kFilled = 1.5f;
/// Colour gap (largest of r, g, b) between the two real frames' candidates on one surface below
/// which the vectors explain the pixel fully, and above which not at all: content the vectors do not
/// carry (particles, transparency, lighting) changes colour between the frames.
static const float kConfLo = 0.04f, kConfHi = 0.12f;
/// gap: no candidate landed here.
static const float kGapHole = -1.0f;
/// gap: only one frame landed, or two surfaces: the gap says nothing about the vectors.
static const float kGapOther = -2.0f;

/// How far a hole looks for a valid pixel, in pixels: as far as four 3x3 dilations would reach.
static const int kFillRadius = 4;

// Depth as the splat compares it: smaller is nearer, whichever way the game stores it.
float depthKey(float d) { return a.depthInverted != 0 ? 1.0f - d : d; }

/// Missing vectors: a source pixel whose partner in the other real frame (where its vector
/// points, nearest depth in 3x3) lies farther away by more than this share of its depth is
/// foreground the vectors do not carry, such as foliage whose wind sway writes no vectors. It
/// splats only into the phases nearer its own frame, so it shows once instead of at both places.
/// 0.005 keeps a margin above the same-surface tolerance (0.002) for depth noise.
static const float kMissTol = 0.005;

bool inside(int2 p) { return p.x >= 0 && p.y >= 0 && p.x < int(a.width) && p.y < int(a.height); }
uint lin(uint2 p) { return p.y * a.width + p.x; }
uint plane(uint i) { return i * a.width * a.height; }

float phaseT(uint i) { return i == 0 ? a.t.x : i == 1 ? a.t.y : a.t.z; }

float4 load(uint i, uint2 q) { return i == 0 ? out0[q] : i == 1 ? out1[q] : out2[q]; }
void store(uint i, uint2 q, float4 c) {
    if (i == 0) out0[q] = c;
    else if (i == 1) out1[q] = c;
    else out2[q] = c;
}

// Empties every depth and index plane once; afterwards the resolve keeps them empty.
[RootSignature(RS3)]
[numthreads(8, 8, 1)]
void clear(uint2 p : SV_DispatchThreadID) {
    if (!inside(int2(p))) return;
    for (uint i = 0; i < 6; i++) { best.Store((plane(i) + lin(p)) * 4, kEmpty); index.Store((plane(i) + lin(p)) * 4, kEmpty); }
}

// Whether a source sample at p (depth key z, its vector v into the other real frame) is
// foreground whose vector misses: nothing as near as it in a 3x3 around where v points.
bool missing(int2 p, float z, float2 v, bool fromCur) {
    if (kMissTol <= 0) return false;
    int2 c = int2(round(float2(p) + v));
    float nearest = 2;
    for (int j = -1; j <= 1; j++)
        for (int k = -1; k <= 1; k++) {
            int2 n = c + int2(k, j);
            if (!inside(n)) return false;  // leaves the screen: no evidence
            nearest = min(nearest, depthKey(fromCur ? prevDepth[n] : curDepth[n]));
        }
    return nearest > z * (1 + kMissTol);
}

// The newest frame's sample lands at p + vc at t = 0 (its place in the older frame); the older
// frame's at p + vp at t = 1. Source flags for both frames: whether each sample's vector misses (see kMissTol).
void sourceFlags(int2 p, float2 vc, float2 vp, out bool mc, out bool mp) {
    mc = missing(p, depthKey(curDepth[p]), vc, true);
    mp = missing(p, depthKey(prevDepth[p]), vp, false);
}

// Both splat passes' view of the two source samples at p: where each goes (vc, vp), its depth key
// (zc, zp), and whether it keeps only the phases nearer its own frame (mc, mp).
void sources(int2 p, out float2 vc, out float2 vp, out uint zc, out uint zp, out bool mc, out bool mp) {
    vc = curMotion[p] * a.mvScale;
    vp = -prevMotion[p] * a.mvScale;
    float fc = depthKey(curDepth[p]), fp = depthKey(prevDepth[p]);
    sourceFlags(p, vc, vp, mc, mp);
    zc = asuint(fc);
    zp = asuint(fp);
}

[RootSignature(RS3)]
[numthreads(8, 8, 1)]
void splat_depth(uint2 p : SV_DispatchThreadID) {
    if (!inside(int2(p))) return;
    float2 vc, vp;
    uint zc, zp;
    bool mc, mp;
    sources(int2(p), vc, vp, zc, zp, mc, mp);
    uint old;
    for (uint i = 0; i < a.phases; i++) {
        float t = phaseT(i);
        int2 qc = int2(round(float2(p) + vc * (1 - t))), qp = int2(round(float2(p) + vp * t));
        if (mc && t < 0.5) qc = int2(-1, -1);  // shown only in the phases nearer its own frame
        if (mp && t >= 0.5) qp = int2(-1, -1);
        if (inside(qc)) best.InterlockedMin((plane(i * 2) + lin(uint2(qc))) * 4, zc, old);
        if (inside(qp)) best.InterlockedMin((plane(i * 2 + 1) + lin(uint2(qp))) * 4, zp, old);
    }
}

[RootSignature(RS3)]
[numthreads(8, 8, 1)]
void splat_index(uint2 p : SV_DispatchThreadID) {
    if (!inside(int2(p))) return;
    float2 vc, vp;
    uint zc, zp, me = lin(p), old;
    bool mc, mp;
    sources(int2(p), vc, vp, zc, zp, mc, mp);
    for (uint i = 0; i < a.phases; i++) {
        float t = phaseT(i);
        int2 qc = int2(round(float2(p) + vc * (1 - t))), qp = int2(round(float2(p) + vp * t));
        if (mc && t < 0.5) qc = int2(-1, -1);
        if (mp && t >= 0.5) qp = int2(-1, -1);
        // Sources that land at the same depth (a flat background) take the lowest index, so the
        // frame does not depend on which thread writes last.
        if (inside(qc)) { uint o = (plane(i * 2) + lin(uint2(qc))) * 4; if (best.Load(o) == zc) index.InterlockedMin(o, me, old); }
        if (inside(qp)) { uint o = (plane(i * 2 + 1) + lin(uint2(qp))) * 4; if (best.Load(o) == zp) index.InterlockedMin(o, me, old); }
    }
}

[RootSignature(RS3)]
[numthreads(8, 8, 1)]
void resolve(uint2 q : SV_DispatchThreadID) {
    if (!inside(int2(q))) return;
    for (uint i = 0; i < a.phases; i++) {
        uint oc = (plane(i * 2) + lin(q)) * 4, op = (plane(i * 2 + 1) + lin(q)) * 4;
        uint bc = best.Load(oc), bp = best.Load(op);
        best.Store(oc, kEmpty);
        best.Store(op, kEmpty);
        uint ic = index.Load(oc), ip = index.Load(op);
        index.Store(oc, kEmpty);
        index.Store(op, kEmpty);
        bool hc = bc != kEmpty, hp = bp != kEmpty;
        float dc = asfloat(bc), dp = asfloat(bp), d = kHole;
        if (hp || hc) {
            float4 cc = hc ? curColor[uint2(ic % a.width, ic / a.width)] : 0;
            float4 cp = hp ? prevColor[uint2(ip % a.width, ip / a.width)] : 0;
            float4 c;
            float k = 1, gp = kGapOther;
            bool same = hp && hc && abs(dp - dc) <= a.depthTol * max(dp, dc);
            if (same) {
                c = lerp(cp, cc, phaseT(i)); d = min(dp, dc);
                float3 g = abs(cp.rgb - cc.rgb);
                gp = max(g.r, max(g.g, g.b));
                k = 1 - smoothstep(kConfLo, kConfHi, gp);
            }
            else if (hp && (!hc || dp < dc)) { c = cp; d = dp; }
            else { c = cc; d = dc; }
            store(i, q, float4(c.rgb, 1));
            if (i + 1 == a.confPhase) conf.Store(lin(q) * 4, asuint(k));
            gap.Store((plane(i) + lin(q)) * 4, asuint(gp));
        } else {
            if (i + 1 == a.confPhase) conf.Store(lin(q) * 4, asuint(0.0f));
            gap.Store((plane(i) + lin(q)) * 4, asuint(kGapHole));
        }
        outDepth.Store((plane(i) + lin(q)) * 4, asuint(d));
    }
}

[RootSignature(RS3)]
[numthreads(8, 8, 1)]
void fill(uint2 q : SV_DispatchThreadID) {
    if (!inside(int2(q))) return;
    for (uint i = 0; i < a.phases; i++) {
        if (asfloat(outDepth.Load((plane(i) + lin(q)) * 4)) <= kFilled) continue;
        float bestD = -1;
        int2 bestN = int2(q);
        for (int r = 1; r <= kFillRadius && bestD < 0; r++)
            for (int j = -r; j <= r; j++)
                for (int k = -r; k <= r; k++) {
                    if (max(abs(j), abs(k)) != r) continue;  // the ring only
                    int2 n = int2(q) + int2(k, j);
                    if (!inside(n)) continue;
                    float nd = asfloat(outDepth.Load((plane(i) + lin(uint2(n))) * 4));
                    if (nd <= kFilled && nd > bestD) { bestD = nd; bestN = n; }
                }
        store(i, q, bestD >= 0 ? load(i, uint2(bestN)) : float4(0, 0, 0, 1));
    }
}

[RootSignature(RS3)]
[numthreads(8, 8, 1)]
void composite(uint2 q : SV_DispatchThreadID) {
    if (!inside(int2(q))) return;
    float4 u = ui[q];
    if (u.a <= 0) return;
    for (uint i = 0; i < a.phases; i++) store(i, q, float4(lerp(load(i, q).rgb, u.rgb, u.a), 1));
}

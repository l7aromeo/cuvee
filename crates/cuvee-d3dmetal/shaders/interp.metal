// Cuvee's frame generator: every generated phase between two real frames at once (up to three:
// 4x's 1/4, 1/2 and 3/4), as twenty compute kernels:
//
// H. hud_clear, hud_evidence and hud_mask, only when the game gives no UI layer (kFoundHud): the
//    HUD drawn into the colour is found where a pixel kept its colour while the scene's vector
//    there moved it and the colour that vector points at disagrees, for kHudPersistence frames in a
//    row, grown into its own colour (the model's `hud`); hud_clear empties the counts and the kept
//    HUD when the finder starts afresh. hud_evidence marks each group's tile that holds a seed, so
//    that hud_mask reads no counts far from every seed, and hud_mask each tile that holds any HUD
//    found, so that a gather far from every HUD reads one tile texel, not the HUD's, and kHudAny
//    when any tile does, so that a frame without a HUD reads none of it. Masked pixels are not
//    splatted, a gather leaves them out, and the fill lays the newest colour over them;
// 0. near_rows: each real frame's nearest depth within kMissReach along its rows, from which the
//    splats' miss test reads the square around a landing as one column;
//    invert_depth and invert_index, with prevStep only: each pixel of the newest frame lands where
//    its vector points in the previous frame, nearest depth winning, ties to the lowest index, so
//    that each previous pixel learns which newest pixel it became (the chain plane), and so its
//    exact place in the newest frame, the winner's vector reversed;
// 1. splat_depth: each thread reads one pixel of the newest frame and the same pixel of the
//    previous frame once, and lands each in every phase (atomic min on the depth bits). It also
//    empties its own pixel's index planes, which the fill of the frame before read. A previous
//    pixel whose place in the newest frame is known (its chain winner is its own surface) moves on
//    the quadratic through its places in the frame before, the previous frame and the newest
//    (previousShift); any other on its vector, reversed (first order). It keeps each pixel's
//    miss tests and HUD for the passes up to the resolve (keptBits);
// 2. splat_index: the same landings; the source pixel whose depth won writes its index;
// 3. footprint: only pixels no sample landed on in a plane do work. Each takes the surface two
//    neighbouring samples stretched over it, found through the real winners within kFootReach;
// 4. resolve: per phase, blend the two candidates by t where their depths agree, else take the
//    nearer, and write the scene colour straight into the phase's output (the output's format).
//    Each candidate's colour is gathered: read at the point its vector carries exactly onto the
//    pixel (Catmull-Rom, clamped), so the landing's rounding to a pixel stays out of the colour. It
//    empties the depth planes it read, so the next frame needs no clear pass, and leaves in the
//    index planes only the winners it took;
// 5. fill: only holes do work. Each takes the winners of the farthest valid pixel of the nearest
//    ring (radius 1 to kFillRadius) that has one, else of the first valid pixels along kFillRays
//    out to kFillReach past the rings, and gathers them at its own place, leaving out texels of
//    another surface (in that frame the hole's place may be what covered it). Where neither
//    frame shows the winner's surface there, it reads each frame where the winner's own move
//    carries the hole (`revealed`), refusing reads on what covered it; with all refused, it
//    blends the rays' hits on the farthest surface (`rayBlend`). With none in reach, the colour at
//    its own place of whichever real frame is farther there, never black. With kFoundHud it also
//    lays the newest colour over the HUD found, in every phase;
// 6. composite, with a UI only: only pixels under it do work. The UI is a layer with its own
//    alpha, or the newest frame with the UI composited over the colour (uiComposited), where the
//    UI is every pixel that differs from the colour.
// 7. scale or scale_ui, when the output is larger than the colour (a game that scales its upscaled
//    colour once more before laying its UI over it): each output pixel reads every phase as the
//    game scales its own frames (scaledAt). With a UI, scale_ui runs in place of composite and lays
//    it there, a composited UI being every pixel that differs from the newest colour scaled alike;
//    without one, scale runs after the fill, which lays the HUD found at the colour's size.
// clear empties the depth and index planes once, before the first frame. read_depth runs first
// on every frame whose depth is a depth format (D3DMetal's is Depth32Float_Stencil8), which a
// kernel can read only as depth2d: it copies the depth into the generator's own R32Float texture,
// which the other kernels read as kCurDepth. When the game renders below the size it shows and
// upscales only the colour, upsample (or upsample_depth, for a depth format) runs first instead:
// it brings the depth and vectors up to the colour's size into the generator's own textures,
// which the other kernels read as kCurDepth and kCurMotion.
//
// Motion vectors point from a pixel to where it was in the previous frame; scaled by mvScale to
// pixels. The CPU model in cuvee-d3dmetal's model.rs mirrors every kernel; a change here changes
// it there. `just mfg-shaders` builds interp.metallib from this file.

#include <metal_stdlib>
using namespace metal;

/// The kernels' arguments, at buffer index 0. Layout shared with the generator (18 words).
struct Args {
    float t0, t1, t2;   // the phases, between the previous real frame (0) and the newest (1)
    uint phases;        // how many of t are used
    uint width, height;
    float depthTol;     // relative depth gap under which two candidates are the same surface
    float prevStep;     // the previous interval over the newest, in the game's time; 0: first order
    float2 mvScale;     // motion vector units to pixels
    uint depthInverted; // 1 when the game's depth is larger nearer
    uint uiComposited;  // 1 when the UI texture is the UI composited over the newest colour
    uint inWidth, inHeight; // the game's depth and vectors' size: width and height, or smaller
    float2 jitter;      // where in its pixel each of those was sampled, in their pixels
    uint outWidth, outHeight; // the output's size: width and height, or larger (scale)
    uint hudTurn;       // the half of the tiles' checkerboard hud_evidence looks at where they hold no count
    uint uiStep;        // what a composited UI does with what was kept of it: kUiAfresh, kUiFollows or kUiAgain
};
// The generator writes Args as 20 words in this order: a float2 that Metal padded would shift
// every word after it.
static_assert(sizeof(Args) == 20 * 4, "Args is 20 words");
static_assert(__builtin_offsetof(Args, mvScale) == 8 * 4, "mvScale is words 8 and 9");
static_assert(__builtin_offsetof(Args, jitter) == 14 * 4, "jitter is words 14 and 15");

/// Texture indexes: the six inputs, the UI, up to three phase outputs, then the game's depth and
/// vectors, which only read_depth and the upsample read when the generator keeps its own, then
/// the HUD finder's count (kept across frames), the HUD found in the newest and the previous
/// frame, their tiles, the counts' tiles, and whether each frame has any HUD (kFoundHud only), then
/// a composited UI kept for the next frame and the last frame's, with their tiles, then up to three
/// phases at the output's size, which only the scale passes write.
enum : uint { kPrevColor, kCurColor, kPrevDepth, kCurDepth, kPrevMotion, kCurMotion, kUi, kOut0, kGameDepth = kOut0 + 3, kGameMotion, kHudCount, kHud, kPrevHud, kHudTiles, kPrevHudTiles, kHudCountTiles, kHudAny, kPrevHudAny, kUiKept, kUiEstimates, kUiTiles, kScaled0 };
/// Buffer indexes: the arguments, then the planes. `best` and `index` hold two planes per phase
/// (phase * 2 + 0: from the newest frame, + 1: from the previous one), each width * height uints:
/// the nearest depth landing on a pixel, as float bits, and which source pixel won; kEmpty where
/// none. `outDepth` holds one plane per phase: the resolved depth, kHole where none; before resolve
/// writes it, its first plane holds the bits splat_depth keeps of each source (keptBits). `hudLists`
/// holds the HUD finder's tile lists (kFoundHud only). `near` holds the miss test's rows
/// (near_rows): plane 0 the previous frame's, 1 the newest's, floats.
enum : uint { kArgs, kBest, kIndex, kOutDepth, kHudLists, kNear };
/// Words of kHudLists: the dispatch arguments (threadgroups across, down, deep) of hud_evidence,
/// then of hud_mask, each list's length the first, then hud_evidence's tiles, then hud_mask's, each
/// tile its index row by row. The generator sets both lists' down and deep to 1 once.
constant uint kLookArgs = 0, kMaskArgs = 4, kLists = 8;

/// The index and depth plane of the chain (invert_depth, after the three phases' two planes each):
/// per previous pixel, the newest pixel that became it.
constant uint kChain = 6;
/// Threads per group in each direction the kernels are dispatched with (the generator's GROUP), and
/// most phases one generate makes (MAX_PHASES): the footprint pass lists a group's work by them.
constant uint kTile = 8;
constant uint kMaxPhases = 3;
/// Largest share of the chord between a previous-frame sample's places in the previous and the newest
/// frame by which its curve through the frame before may part from it: half, a turn of up to 180
/// degrees between the two intervals. A curve that bends more comes from a bad vector, such as one
/// across a hitch or a cut the game did not report.
constant float kCurveLimit = 0.5f;
/// No source landed on this pixel.
constant uint kEmpty = 0xffffffffu;
/// Depth of a pixel still empty after the resolve (depth is 0 to 1).
constant float kHole = 2.0f;
/// Holes are below this depth once filled.
constant float kFilled = 1.5f;
/// How far a hole looks for a valid pixel, in pixels: as far as four 3x3 dilations would reach.
constant int kFillRadius = 4;
/// How far past kFillRadius a hole looks along kFillRays, in pixels (the model's FILL_REACH says
/// why), and those directions: both axes and both diagonals, each way, in the model's order.
constant int kFillReach = 64;
/// kFillRays before this one are along an axis, the rest diagonal.
constant int kFillStraight = 4;
constant int2 kFillRays[8] = {int2(1, 0), int2(-1, 0), int2(0, 1), int2(0, -1),
                              int2(1, 1), int2(-1, 1), int2(1, -1), int2(-1, -1)};
/// Missing vectors: a source pixel nearer by more than this share of distance than everything
/// around where its vector points in the other real frame is foreground the vectors do not
/// carry, such as foliage whose wind sway writes no vectors. It splats only into the phases
/// nearer its own frame, so it shows once instead of at both places. Taken on nearness (1 - key)
/// like kSurfaceShare, so it means the same at any range; 10 % is above the depth a surface
/// really changes by between two frames (the model's MISS_SHARE).
constant float kMissShare = 0.1f;
/// How far around where a source's vector points the miss test looks, in pixels each way: a fast
/// surface's landing can miss its own outline by 2 to 4 pixels while its vector is right, and 5
/// keeps those samples in both frames (the model's MISS_REACH).
constant int kMissReach = 5;
// Share of distance within which two depth keys are one surface (the model's SURFACE_SHARE), for
// the tests that must hold at any range: whether the newest frame's pixel landing on a previous
// one is that pixel's own surface. Keys bunch up with distance, so a gap in the key itself merges
// far surfaces; nearness (1 - key) is proportional to 1 / distance in both depth conventions.
constant float kSurfaceShare = 0.05f;
// The footprint (the model's FOOT_*): the pixels a surface stretched between frames left bare
// between two neighbouring samples' landings, which the gates below leave at most kFootMax px apart
// along either axis (the model's FOOT_MAX says why). kFootSteps points mark a span, every half
// pixel of the longest. Neighbours whose game vectors differ by more than kFootVector px are not
// spanned: one surface's vectors are continuous, while a thin object 2 % before the surface behind
// it passes the surface test yet moves apart from it. Neighbours whose second-order deviations (how
// far each lands from where its own vector takes it: none in the newest frame's plane) differ by
// more than kFootDeviation px are not spanned either: ends placed along different paths part by the
// paths' difference, not by a stretch. kFootBit is set on a footprint's depth bits: above every
// key's (at most 0x3F800000) and below kEmpty, it orders footprints after every real landing and
// keeps their keys' order among them. The footprint pass looks kFootReach px around a bare pixel
// for the real winners whose pairs may mark it: a span of kFootMax has its exact ends less than
// kFootMax apart, so every point it marks lands within kFootMax / 2 px of its nearer end's.
constant int kFootMax = 2;
constant int kFootSteps = 2 * kFootMax;
constant int kFootReach = kFootMax / 2;
constant float kFootVector = 0.5f;
constant float kFootDeviation = 0.25f;
constant uint kFootBit = 0x40000000u;
/// A composited UI covers a pixel where a channel differs from the colour's by more than this:
/// one and a half 8-bit steps, so that a rounding of one step is not taken for UI.
constant float kUiDifference = 1.5f / 255.0f;
// A composited UI pixel is c = p + k s: the UI's own part p (its colour by its alpha, premultiplied
// or not alike) over the share k = 1 - alpha of the scene s behind it. Where the UI held still
// between two frames and the scene behind changed, c2 - c1 = k (s2 - s1) tells k and p = c2 - k s2
// (unmix), and the UI goes back over each generated scene by its own alpha. k is kept per pixel in UI
// tiles (kUiKept, kUiEstimates) and fit by least squares over the pairs the UI holds still in; it is
// laid once a later pair confirms it. Where no confirmed k is known the UI is laid whole.
// The scene behind the UI must change by more than this in some channel between the frames for the
// pair to tell k: three and a half 8-bit steps. Under it the frames' roundings, a step or so, are a
// large share of the change, and k errs by that share; the half step keeps a change of whole 8-bit
// steps off it.
constant float kSceneChange = 3.5f / 255.0f;
/// Under this share of the scene showing through, the UI is laid whole: four 8-bit steps of the
/// scene's range, which is all that laying it whole can err by there.
constant float kSeeThrough = 4.0f / 255.0f;
/// Most a channel of c2 - c1 may stray from k (s2 - s1) for the UI to count as held still: half an
/// 8-bit step of rounding in each UI value and in each scaled colour, and a quarter step for the
/// kept UI's 10 bits. A UI that fades, moves or changes strays further, and is laid whole.
constant float kFitTolerance = 2.5f / 255.0f;
/// Largest 10-bit value: a frame's UI and k are kept at 10 bits (kUiKept, kUiEstimates).
constant float kTenBits = 1023.0f;
// Codes a step of the weight's base-2 log: the weight k was fit with, the sum of |s2 - s1|^2 in 8-bit
// steps squared, is kept to within a fifth of itself, which is all it needs to share an update.
constant float kWeightSteps = 4.0f;
// Largest weight code: 6 bits beside k's 10. It stands for 2^(63/4), about 55,000: once there, each
// pair still moves k by its share of that.
constant float kWeightCodes = 63.0f;
// Largest value of a byte: the weight counts 8-bit steps.
constant float kByte = 255.0f;
// uiStep: no UI kept that follows (the first frame with one, or after a reset); the last frame's
// kept, to fit and keep this frame's; this frame's kept already, by an earlier run, to read only.
enum : uint { kUiAfresh, kUiFollows, kUiAgain };

/// Whether the generator found the HUD itself (the game gives no UI layer): set per pipeline, so
/// that with a UI layer every read of the HUD finder's textures compiles out. Unset is false.
constant bool kFoundHudSet [[function_constant(0)]];
constant bool kFoundHud = is_function_constant_defined(kFoundHudSet) && kFoundHudSet;
// The HUD finder's values, as the model's `hud` names and explains them.
/// PERSISTENCE: frames in a row the evidence must hold before a pixel is HUD.
constant uint kHudPersistence = 4;
/// The count's largest value (R8Uint): it saturates there.
constant uint kHudCountMax = 255;
/// STATIC_STEPS: the largest 8-bit step a channel may change in place for a static pixel.
constant int kStaticSteps = 2;
/// WARP_STEPS: the smallest 8-bit step that makes the colour along the vector disagree.
constant int kWarpSteps = 8;
/// MIN_MOTION: the shortest vector, in pixels, that counts as the scene moving.
constant float kMinMotion = 1.0f;
/// SAME_MOTION: the largest gap, in pixels, between two vectors of one surface.
constant float kSameMotion = 1.0f;
/// GROW: how far, in pixels, hud_mask grows into static pixels of its own colour.
constant int kHudGrow = 4;
/// GROW_STEPS: the largest 8-bit step between a grown pixel and the pixel it grows from.
constant int kGrowSteps = 2;
/// GROUP: threads per group in each direction the kernels are dispatched with (mfg.rs).
constant int kGroup = 8;
/// The mask's tile: a group's pixels and every pixel within kHudGrow of them.
constant int kHudTile = kGroup + 2 * kHudGrow;
static_assert(kHudGrow <= kGroup, "a group's grow reaches only the tiles around its own");
/// What a tile of kHudCountTiles holds: no count above 0, some count above 0 but no seed, a seed.
enum : uint { kTileEmpty, kTileCounted, kTileSeeded };

// Sources: read texel by texel, and colour also sampled by the filtering hardware (catmullRom).
typedef texture2d<float, access::sample> In;
typedef texture2d<float, access::read_write> Out;

struct Frames {
    In prevColor, curColor, prevDepth, curDepth, prevMotion, curMotion;
    // The HUD found in each frame (kFoundHud only): 1 where found; and per kGroup x kGroup tile,
    // 1 where any pixel of it is.
    In prevHud, curHud, prevHudTiles, curHudTiles;
    // Whether each frame has any HUD found: where not, none of the above is read.
    bool prevAny, curAny;
};

// Whether a frame has any HUD found (kHudAny's single texel), always false without kFoundHud.
static bool anyHud(In any) { return kFoundHud && any.read(uint2(0)).r > 0; }

// Depth as the splat compares it: smaller is nearer, whichever way the game stores it.
static float depthKey(constant Args& a, float d) { return a.depthInverted != 0 ? 1.0f - d : d; }
// Whether depth keys a and b lie within kSurfaceShare of each other's distance.
static bool sameSurface(float a, float b) {
    float na = 1.0f - a, nb = 1.0f - b;
    return abs(na - nb) <= kSurfaceShare * max(na, nb);
}
static bool inside(constant Args& a, int2 p) { return p.x >= 0 && p.y >= 0 && p.x < int(a.width) && p.y < int(a.height); }
static uint lin(constant Args& a, uint2 p) { return p.y * a.width + p.x; }
static uint plane(constant Args& a, uint i) { return i * a.width * a.height; }
static float phaseT(constant Args& a, uint i) { return i == 0 ? a.t0 : i == 1 ? a.t1 : a.t2; }
// A place's pixel: the nearest, halves up, as the model's land. One rounding for every place, so
// a uniform motion moves every pixel alike; halves to even would land a half-pixel pan on every
// other pixel twice.
static int2 land(float2 p) { return int2(floor(p + 0.5f)); }

// Catmull-Rom's weights for the four taps at -1, 0, 1 and 2 around a point f of the way from tap 0
// to tap 1.
static float4 catmullRomWeights(float f) {
    float f2 = f * f, f3 = f * f * f;
    return float4((-f3 + 2 * f2 - f) / 2, (3 * f3 - 5 * f2 + 2) / 2, (-3 * f3 + 4 * f2 + f) / 2, (f3 - f2) / 2);
}

// Catmull-Rom over the 4x4 around (x, y), a point inside the frame, taps past an edge taking the
// edge's pixel; each channel clamped to the range of the 2x2 around the point. The model's
// `catmull_rom` sums the 16 taps one by one; here each axis's two middle taps are one hardware
// bilinear fetch at the point between them that their weights give, so 9 fetches do the 16 taps'
// work, and the 2x2's 4 texels are read for the range.
static float4 catmullRom(constant Args& a, In color, float x, float y) {
    constexpr sampler linear(coord::pixel, address::clamp_to_edge, filter::linear);
    int wi = int(a.width), hi = int(a.height);
    float x0 = floor(x), y0 = floor(y);
    float4 wx = catmullRomWeights(x - x0), wy = catmullRomWeights(y - y0);
    // Texel centres sit at i + 0.5 in pixel coordinates.
    float3 px = float3(x0 - 0.5f, x0 + wx.z / (wx.y + wx.z) + 0.5f, x0 + 2.5f);
    float3 py = float3(y0 - 0.5f, y0 + wy.z / (wy.y + wy.z) + 0.5f, y0 + 2.5f);
    float3 kx = float3(wx.x, wx.y + wx.z, wx.w), ky = float3(wy.x, wy.y + wy.z, wy.w);
    float4 sum = float4(0);
    for (int j = 0; j < 3; j++)
        for (int i = 0; i < 3; i++) sum += color.sample(linear, float2(px[i], py[j])) * (kx[i] * ky[j]);
    uint ix0 = uint(x0), iy0 = uint(y0), ix1 = uint(min(int(x0) + 1, wi - 1)), iy1 = uint(min(int(y0) + 1, hi - 1));
    float4 c00 = color.read(uint2(ix0, iy0)), c10 = color.read(uint2(ix1, iy0));
    float4 c01 = color.read(uint2(ix0, iy1)), c11 = color.read(uint2(ix1, iy1));
    return clamp(sum, min(min(c00, c10), min(c01, c11)), max(max(c00, c10), max(c01, c11)));
}

// Whether any texel of the 4x4 catmullRom reads around (x, y) is HUD (the model's `touches`): four
// gathers of 2x2, at the corners between texels x0 - 1 and x0, and x0 + 1 and x0 + 2 (texel centres
// sit at i + 0.5), clamped to the edge as catmullRom's taps are. Gather takes normalised places;
// a corner lies half a texel from any centre, so rounding cannot move it to another 2x2.
// The texels span 3 pixels on each axis, fewer than a tile's kGroup, so they lie in the tile of the
// first and the one after it: one gather of those 2x2 tiles first, and only where one holds HUD
// the texels themselves.
static bool touchesHud(In hud, In tiles, float x, float y) {
    constexpr sampler corners(coord::normalized, address::clamp_to_edge, filter::nearest);
    float2 first = float2(max(int2(floor(x), floor(y)) - 1, 0) / kGroup + 1);
    if (!any(tiles.gather(corners, first / float2(tiles.get_width(), tiles.get_height())) > 0)) return false;
    float2 size = float2(hud.get_width(), hud.get_height());
    float2 c = float2(floor(x), floor(y)) / size, two = 2 / size;
    float4 g = hud.gather(corners, c) + hud.gather(corners, c + float2(two.x, 0));
    g += hud.gather(corners, c + float2(0, two.y)) + hud.gather(corners, c + two);
    return any(g > 0);
}

// The colour of source pixel `winner` at the point its move by the phase (`shift`, as in the
// landing) carries exactly onto q: Catmull-Rom, or with ownSurface (the fill) bilinear, texels
// whose depth is not the winner's surface (zw, its depth key as the splat kept it) left out and
// the rest weighted anew; false with none left. Without ownSurface, a read left with no texel off
// the HUD takes the winner's own. The model's `gather` says why, and does the same in the same
// order.
static bool gather(constant Args& a, In color, In depth, In hud, In hudTiles, bool anyHud, uint winner, float2 shift,
                   float zw, uint2 q, bool ownSurface, thread float4& c) {
    int wi = int(a.width), hi = int(a.height);
    float x = clamp(float(q.x) - shift.x, 0.0f, float(wi - 1));
    float y = clamp(float(q.y) - shift.y, 0.0f, float(hi - 1));
    // A HUD found in this frame's colour is no part of the scene: a read whose 4x4 touches it would
    // pull the HUD's colour out beside it, so it is bilinear over the 2x2 with the HUD left out.
    bool nearHud = anyHud && touchesHud(hud, hudTiles, x, y);
    if (!ownSurface && !nearHud) {
        c = catmullRom(a, color, x, y);
        return true;
    }
    // The read is inside the frame, so the pixel at or before it is too; the one after it stops at
    // the last.
    int x0 = int(floor(x)), y0 = int(floor(y));
    int x1 = min(x0 + 1, wi - 1), y1 = min(y0 + 1, hi - 1);
    float fx = x - float(x0), fy = y - float(y0);
    uint2 t00 = uint2(x0, y0), t10 = uint2(x1, y0), t01 = uint2(x0, y1), t11 = uint2(x1, y1);
    float4 z = float4(depth.read(t00).r, depth.read(t10).r, depth.read(t01).r, depth.read(t11).r);
    if (a.depthInverted != 0) z = 1.0f - z;
    // A tap counts with its bilinear weight where it is the winner's surface, else with none; with
    // the HUD found, none on it either (the taps are among the 4x4's, so only nearHud finds one).
    float4 same = select(float4(0), float4(1),
                         ownSurface ? abs(z - zw) <= a.depthTol * max(z, float4(zw)) : bool4(true));
    if (nearHud) same *= 1 - float4(hud.read(t00).r, hud.read(t10).r, hud.read(t01).r, hud.read(t11).r);
    float4 w = float4((1 - fx) * (1 - fy), fx * (1 - fy), (1 - fx) * fy, fx * fy) * same;
    float4 sum = color.read(t00) * w.x;
    sum += color.read(t10) * w.y;
    sum += color.read(t01) * w.z;
    sum += color.read(t11) * w.w;
    float weight = ((w.x + w.y) + w.z) + w.w;
    if (weight > 0) {
        c = sum / weight;
        return true;
    }
    c = color.read(uint2(winner % a.width, winner / a.width));
    return !ownSurface;
}

// One frame's read for `revealed` at r: false off the frame, on the HUD found or on a surface nearer
// than the winner's (zw, by kSurfaceShare: what covered it); else its depth key z, whether that is
// the winner's surface, and its colour. The model's `revealed_read`.
static bool revealedRead(constant Args& a, In color, In depth, In hud, In hudTiles, bool anyHud, float2 r, float zw,
                         thread bool& on, thread float& z, thread float4& c) {
    if (any(r < 0) || r.x > float(a.width - 1) || r.y > float(a.height - 1)) return false;
    if (anyHud && touchesHud(hud, hudTiles, r.x, r.y)) return false;
    z = depthKey(a, depth.read(uint2(r + 0.5f)).r);
    on = sameSurface(z, zw);
    if (z < zw && !on) return false;
    c = catmullRom(a, color, r.x, r.y);
    return true;
}

// The fill's colour for q where neither winner's surface shows at its own read (the model's
// `revealed`): the hole lies where that surface was covered, so each frame is read where the
// winner's own move carries q, the previous at q + t v and the newest at q - (1 - t) v, v its
// vector into the previous frame. Of the reads `revealedRead` keeps, one on the winner's surface
// first, then the farther, the newest among equals; with none, refused, and the winner's own texel.
static float4 revealed(constant Args& a, thread const Frames& f, uint kc, uint kp, float zc, float zp, uint2 q, float t,
                       thread bool& refused) {
    bool hc = kc != kEmpty;
    uint k = hc ? kc : kp;
    uint2 at = uint2(k % a.width, k / a.width);
    float2 v = (hc ? f.curMotion : f.prevMotion).read(at).rg * a.mvScale;
    float zw = hc ? zc : zp;
    bool onA = false, onC = false;
    float zA = 0, zC = 0;
    float4 cA, cC;
    bool okA = revealedRead(a, f.prevColor, f.prevDepth, f.prevHud, f.prevHudTiles, f.prevAny, fma(v, float2(t), float2(q)),
                            zw, onA, zA, cA);
    bool okC = revealedRead(a, f.curColor, f.curDepth, f.curHud, f.curHudTiles, f.curAny, fma(v, float2(t - 1), float2(q)),
                            zw, onC, zC, cC);
    refused = !okA && !okC;
    if (okA && okC) return (onA != onC ? onA : zA > zC) ? cA : cC;
    if (okA) return cA;
    if (okC) return cC;
    return (hc ? f.curColor : f.prevColor).read(at);
}

// The newest pixel previous pixel k became, as splat_depth left the chain; kEmpty without prevStep.
static uint chainOf(constant Args& a, device const uint* index, uint k) {
    return a.prevStep > 0 ? index[plane(a, kChain) + k] : kEmpty;
}

// How far the previous frame's sample at pixel `at` has moved by phase t (the model's
// `previous_shift`). With its place in the newest frame known (chain winner w), the quadratic through
// its places in the frame before (its vector), the previous frame and the newest, at the times
// -prevStep, 0 and 1; its departure from the chord between the last two is held to kCurveLimit of
// that chord. Without, first order: its vector reversed, by t.
static float2 previousShift(constant Args& a, thread const Frames& f, uint at, uint w, float t) {
    float2 back = f.prevMotion.read(uint2(at % a.width, at / a.width)).rg * a.mvScale;
    if (w == kEmpty) return -back * t;
    float2 ahead = -f.curMotion.read(uint2(w % a.width, w / a.width)).rg * a.mvScale;
    // Lagrange's weights at t; the previous frame's place, at 0, is the origin.
    float r = a.prevStep;
    float before = t * (t - 1) / (r * (r + 1));
    float after = t * (t + r) / (1 + r);
    float2 chord = ahead * t;
    float2 dev = before * back + after * ahead - chord;
    float bent = dev.x * dev.x + dev.y * dev.y;
    float cap = kCurveLimit * kCurveLimit * (ahead.x * ahead.x + ahead.y * ahead.y);
    float k = bent > cap ? sqrt(cap / bent) : 1.0f;
    return chord + dev * k;
}

// How far the newest frame's sample at pixel k has moved by phase t: its vector by 1 - t.
static float2 currentShift(constant Args& a, thread const Frames& f, uint k, float t) {
    return f.curMotion.read(uint2(k % a.width, k / a.width)).rg * a.mvScale * (1 - t);
}

// The newest frame's winner kc and the previous frame's kp (kEmpty for a side not taken), at
// depth keys zc and zp, gathered onto q in phase t (ownSurface as in gather): both blended by t,
// or the one taken; for the fill, the gathers that found the winner's surface, else `revealed`,
// which may be refused. False with neither.
static bool keptColour(constant Args& a, thread const Frames& f, device const uint* index, uint kc, uint kp, float zc, float zp,
                       uint2 q, float t, bool ownSurface, thread float4& c, thread bool& refused) {
    bool hc = kc != kEmpty, hp = kp != kEmpty;
    float4 cc, cp;
    bool okc = hc && gather(a, f.curColor, f.curDepth, f.curHud, f.curHudTiles, f.curAny, kc, currentShift(a, f, kc, t), zc, q,
                            ownSurface, cc);
    bool okp = hp && gather(a, f.prevColor, f.prevDepth, f.prevHud, f.prevHudTiles, f.prevAny, kp,
                            previousShift(a, f, kp, chainOf(a, index, kp), t), zp, q, ownSurface, cp);
    if (okc && okp) c = cp + t * (cc - cp);  // HLSL's lerp, as the model does it
    else if (okp) c = cp;
    else if (okc) c = cc;
    else if (hc || hp) c = revealed(a, f, kc, kp, zc, zp, q, t, refused);
    return hc || hp;
}

static float4 load(Out o0, Out o1, Out o2, uint i, uint2 q) { return i == 0 ? o0.read(q) : i == 1 ? o1.read(q) : o2.read(q); }

// The first resolved pixel along each of kFillRays from hole q, out to kFillRadius + kFillReach:
// its step count (0 for none) and depth. The first kFillRadius steps lie in the rings.
static void rayHits(constant Args& a, device const float* outDepth, uint i, uint2 q, thread int* hitS,
                    thread float* hitD) {
    for (int d = 0; d < 8; d++) {
        hitS[d] = 0;
        hitD[d] = -1;
        for (int s = 1; s <= kFillRadius + kFillReach; s++) {
            int2 n = int2(q) + kFillRays[d] * s;
            if (!inside(a, n)) break;
            float nd = outDepth[plane(a, i) + lin(a, uint2(n))];
            if (nd <= kFilled) {
                hitS[d] = s;
                hitD[d] = nd;
                break;
            }
        }
    }
}

// A hole whose revealed reads were all refused: the resolved colours of its rays' first hits that
// are the farthest one's surface, weighted by the inverse of their distance (a diagonal step is
// sqrt 2 long), so that no one pixel is drawn out along a ray. A hit under the HUD found in the newest frame is left out: the fill
// lays the newest colour there, maybe before this reads it. Unchanged with none.
static void rayBlend(Frames f, Out o0, Out o1, Out o2, uint i, uint2 q, thread int* hitS,
                     thread const float* hitD, thread float4& c) {
    float far = -1;
    for (int d = 0; d < 8; d++) {
        if (hitS[d] == 0) continue;
        if (f.curAny && f.curHud.read(uint2(int2(q) + kFillRays[d] * hitS[d])).r > 0) hitS[d] = 0;
        else far = max(far, hitD[d]);
    }
    float4 sum = 0;
    float weight = 0;
    for (int d = 0; d < 8; d++) {
        if (hitS[d] == 0 || !sameSurface(hitD[d], far)) continue;
        float w = 1.0f / (float(hitS[d]) * (d >= kFillStraight ? M_SQRT2_F : 1.0f));
        sum += load(o0, o1, o2, i, uint2(int2(q) + kFillRays[d] * hitS[d])) * w;
        weight += w;
    }
    if (weight > 0) c = sum / weight;
}

static void store(Out o0, Out o1, Out o2, uint i, uint2 q, float4 c) {
    if (i == 0) o0.write(c, q);
    else if (i == 1) o1.write(c, q);
    else o2.write(c, q);
}

// Copies the game's depth, a depth format, into the generator's own R32Float texture.
kernel void read_depth(constant Args& a [[buffer(kArgs)]], depth2d<float, access::read> game [[texture(kGameDepth)]],
                       texture2d<float, access::write> depth [[texture(kCurDepth)]], uint2 p [[thread_position_in_grid]]) {
    if (!inside(a, int2(p))) return;
    depth.write(float4(game.read(p)), p);
}

// Where output pixel p's centre falls among the render texels, along one axis of n render and m
// output pixels: floor(c) of its texel coordinate c = (p + 0.5) n / m - 0.5 - j, as render
// texel i samples the scene at i + 0.5 + j, and whether c is that texel exactly. Exact
// itself: the integer part is integer arithmetic and the rest compares products, which round the
// same on any IEEE float unit, so a GPU and the model agree. The generator holds |j| <= 1
// (MAX_JITTER in shape.rs), which keeps floor(rest / d - j) within -1 to 2.
static int texel(uint p, uint n, uint m, float j, thread bool& exact) {
    int d = int(2 * m);
    int num = int((2 * p + 1) * n) + int(m); // (2p + 1) n - m, plus d to keep it non-negative
    int whole = num / d - 1;
    float rest = float(num % d);
    int k = -1;
    while (k < 2 && (float(k + 1) + j) * float(d) <= rest) k++;
    exact = (float(k) + j) * float(d) == rest;
    return whole + k;
}

static uint2 clampTexel(int2 q, uint2 size) { return uint2(clamp(q, int2(0), int2(size) - 1)); }

static float depthOf(texture2d<float, access::read> d, uint2 q) { return d.read(q).x; }
static float depthOf(depth2d<float, access::read> d, uint2 q) { return d.read(q); }

// One output pixel of the upsample: depth and vector of the nearest-depth texel of those the
// centre lies between (2x2, fewer on a texel's line), so a pixel next to a mover's edge moves with
// the mover, as the colour's upscaler blends that edge in from the mover's pixels. Both come from
// the one texel, so no pixel pairs one surface's vector with another's depth.
template <typename D>
static void upsampleAt(constant Args& a, D game, texture2d<float, access::read> gameMotion,
                       texture2d<float, access::write> depth, texture2d<float, access::write> motion, uint2 p) {
    uint2 size = uint2(a.inWidth, a.inHeight);
    bool onX, onY;
    int2 base = int2(texel(p.x, a.inWidth, a.width, a.jitter.x, onX), texel(p.y, a.inHeight, a.height, a.jitter.y, onY));
    int2 reach = int2(onX ? 0 : 1, onY ? 0 : 1);
    uint2 best = clampTexel(base, size);
    float bestKey = depthKey(a, depthOf(game, best));
    for (int i = 1; i < 4; i++) {
        uint2 q = clampTexel(base + int2(i & 1, i >> 1) * reach, size);
        float k = depthKey(a, depthOf(game, q));
        if (k < bestKey) { bestKey = k; best = q; }
    }
    depth.write(float4(depthOf(game, best)), p);
    motion.write(gameMotion.read(best), p);
}

kernel void upsample(constant Args& a [[buffer(kArgs)]], texture2d<float, access::read> game [[texture(kGameDepth)]],
                     texture2d<float, access::read> gameMotion [[texture(kGameMotion)]],
                     texture2d<float, access::write> depth [[texture(kCurDepth)]],
                     texture2d<float, access::write> motion [[texture(kCurMotion)]], uint2 p [[thread_position_in_grid]]) {
    if (!inside(a, int2(p))) return;
    upsampleAt(a, game, gameMotion, depth, motion, p);
}

kernel void upsample_depth(constant Args& a [[buffer(kArgs)]], depth2d<float, access::read> game [[texture(kGameDepth)]],
                           texture2d<float, access::read> gameMotion [[texture(kGameMotion)]],
                           texture2d<float, access::write> depth [[texture(kCurDepth)]],
                           texture2d<float, access::write> motion [[texture(kCurMotion)]], uint2 p [[thread_position_in_grid]]) {
    if (!inside(a, int2(p))) return;
    upsampleAt(a, game, gameMotion, depth, motion, p);
}

// Empties every depth and index plane once; afterwards the resolve and splat_depth keep them empty.
// The largest 8-bit step between two colours' RGB channels (the model's `difference`, on 8-bit
// values: an 8-bit colour reads back as exactly k / 255).
static int difference(float4 a, float4 b) {
    int3 d = abs(int3(rint(a.rgb * 255.0f)) - int3(rint(b.rgb * 255.0f)));
    return max(d.x, max(d.y, d.z));
}

// How the colour `to` compares with the texels `at` lies between (floor and ceiling on each axis,
// one where it is whole) whose own vector is v's surface, as the model's `closest` reads it:
// kAgrees where one is within kWarpSteps of it, kDisagrees where some are and none is, kNone where
// none is of the surface. The first texel that agrees settles it, so a flat area reads one.
enum Look { kNone, kAgrees, kDisagrees };
static Look lookAlong(constant Args& a, In color, In motion, float2 at, float2 v, float4 to) {
    int2 lo = int2(floor(at)), hi = int2(ceil(at));
    Look look = kNone;
    for (int j = 0; j < 2; j++)
        for (int i = 0; i < 2; i++) {
            int2 t = int2(i == 0 ? lo.x : hi.x, j == 0 ? lo.y : hi.y);
            if (!inside(a, t)) continue;
            float2 d = motion.read(uint2(t)).rg * a.mvScale - v;
            if (dot(d, d) > kSameMotion * kSameMotion) continue;
            if (difference(to, color.read(uint2(t))) <= kWarpSteps) return kAgrees;
            look = kDisagrees;
        }
    return look;
}

// Whether every pixel up to `reach` from p along both axes carries v's vector (the model's
// `smooth`): where the field has an edge, p's own vector may be the other surface's.
static bool smoothAt(constant Args& a, In motion, int2 p, float2 v, int reach) {
    for (int r = 1; r <= reach; r++)
        for (int k = 0; k < 4; k++) {
            int2 n = p + (k == 0 ? int2(r, 0) : k == 1 ? int2(-r, 0) : k == 2 ? int2(0, r) : int2(0, -r));
            if (!inside(a, n)) continue;
            float2 d = motion.read(uint2(n)).rg * a.mvScale - v;
            if (dot(d, d) > kSameMotion * kSameMotion) return false;
        }
    return true;
}

// hud_clear (the model's `Hud::reset`, and no HUD kept): empties the counts, both frames' HUD, the
// lists' lengths, and the counts' tiles, each by its first pixel's thread: those choose which tiles hud_evidence looks
// at, as the model's counts do. It also runs on the generator's first frame: Metal does not promise
// that a new texture reads as zero, even where it happens to. From then on a tile of 0 holds only
// 0s, which lets hud_mask leave such a tile unwritten while it finds nothing there. The HUD's tiles
// and kHudAny may stay as they are: hud_mask writes the newest frame's before anything reads them,
// and a 1 over 0s costs reads and writes, never a different HUD.
kernel void hud_clear(constant Args& a [[buffer(kArgs)]],
                      texture2d<uint, access::write> count [[texture(kHudCount)]],
                      texture2d<float, access::write> hud [[texture(kHud)]],
                      texture2d<float, access::write> prevHud [[texture(kPrevHud)]],
                      texture2d<uint, access::write> countTiles [[texture(kHudCountTiles)]],
                      device atomic_uint* lists [[buffer(kHudLists)]], uint2 p [[thread_position_in_grid]]) {
    if (!inside(a, int2(p))) return;
    count.write(uint4(0), p);
    hud.write(float4(0), p);
    prevHud.write(float4(0), p);
    if (all(p % kGroup == 0)) countTiles.write(uint4(kTileEmpty), p / kGroup);
    if (all(p == 0)) {
        atomic_store_explicit(&lists[kLookArgs], 0, memory_order_relaxed);
        atomic_store_explicit(&lists[kMaskArgs], 0, memory_order_relaxed);
    }
}

// A tile of kHudLists, row by row in a grid `across` tiles wide, and back.
static uint packTile(uint2 t, uint across) { return t.y * across + t.x; }
static uint2 unpackTile(uint t, uint across) { return uint2(t % across, t / across); }
// Appends tile t of a grid `across` tiles wide to the list at word `at`, whose length is at word
// `length`.
static void append(device atomic_uint* lists, uint length, uint at, uint2 t, uint across) {
    uint i = atomic_fetch_add_explicit(&lists[length], 1, memory_order_relaxed);
    atomic_store_explicit(&lists[at + i], packTile(t, across), memory_order_relaxed);
}

// hud_look, one thread per tile: lists the tiles hud_evidence looks at, every tile with a count
// above 0 (kTileCounted or kTileSeeded in countTiles), and the half of the others in a checkerboard
// that hudTurn says. hud_evidence runs on these alone. It also empties hud_mask's list, which the
// frame before's hud_mask read last, and marks the frame as having no HUD found yet: hud_mask,
// which runs after, marks it where it finds one.
kernel void hud_look(constant Args& a [[buffer(kArgs)]], device atomic_uint* lists [[buffer(kHudLists)]],
                     texture2d<uint, access::read> countTiles [[texture(kHudCountTiles)]],
                     texture2d<float, access::write> any [[texture(kHudAny)]],
                     uint2 t [[thread_position_in_grid]]) {
    if (t.x >= countTiles.get_width() || t.y >= countTiles.get_height()) return;
    if (all(t == 0)) {
        atomic_store_explicit(&lists[kMaskArgs], 0, memory_order_relaxed);
        any.write(float4(0), uint2(0));
    }
    if (countTiles.read(t).r != kTileEmpty || (t.x + t.y) % 2 == a.hudTurn)
        append(lists, kLookArgs, kLists, t, countTiles.get_width());
}

// hud_evidence (the model's `evidence`): each pixel's count of frames in a row it looked like HUD.
// The reach is how far the upsample can carry one surface's vector past its edge: the colour's
// pixels per render pixel, rounded up, on the wider axis.
// Each look along the vector is read only where the rules need it: a static pixel that does not
// move holds its count whatever the looks say, a changed one needs only the look back and only
// with a count above 0 (0 stays 0 either way), and a look back that disagrees settles it without the
// look forth. The count is the model's either way.
// Each group is one tile of hud_look's list, dispatched by its length: a tile with a count above 0
// every frame, and otherwise only every other frame, the half of a checkerboard of tiles that
// hudTurn says. A count there could only start, so the HUD is found at most a frame later. It is
// released as fast: each pixel found is a seed or grown from one, whose tile has a count. The group
// then marks its tile in countTiles: kTileSeeded where any of its pixels is a seed (a count of kHudPersistence or
// more), kTileCounted where any count is above 0. Groups are whole, and every thread takes part in
// each barrier.
static uint evidence(constant Args& a, In prevColor, In curColor, In prevMotion, In curMotion,
                     texture2d<uint, access::read_write> count, uint2 p) {
    uint was = count.read(p).r, n = was;
    float2 v = curMotion.read(p).rg * a.mvScale;
    bool moves = dot(v, v) >= kMinMotion * kMinMotion;
    // A count of 0 where the scene does not move stays 0 whatever the colours say: neither is read.
    if (n == 0 && !moves) return 0;
    float4 c = curColor.read(p), prev = prevColor.read(p);
    if (difference(c, prev) <= kStaticSteps) {
        if (moves) {
            bool disagrees = lookAlong(a, prevColor, prevMotion, float2(p) + v, v, c) == kDisagrees ||
                             lookAlong(a, curColor, curMotion, float2(p) - v, v, prev) == kDisagrees;
            int reach = max(int(max((a.width + a.inWidth - 1) / a.inWidth, (a.height + a.inHeight - 1) / a.inHeight)), 1);
            if (disagrees && smoothAt(a, curMotion, int2(p), v, reach)) n = min(n + 1, kHudCountMax);
        }
    } else if (n > 0) {
        n = lookAlong(a, prevColor, prevMotion, float2(p) + v, v, c) == kAgrees ? 0 : min(n, kHudPersistence - 1);
    }
    if (n != was) count.write(uint4(n), p);
    return n;
}
kernel void hud_evidence(constant Args& a [[buffer(kArgs)]], In prevColor [[texture(kPrevColor)]],
                         In curColor [[texture(kCurColor)]], In prevMotion [[texture(kPrevMotion)]],
                         In curMotion [[texture(kCurMotion)]],
                         texture2d<uint, access::read_write> count [[texture(kHudCount)]],
                         texture2d<uint, access::write> countTiles [[texture(kHudCountTiles)]],
                         device atomic_uint* lists [[buffer(kHudLists)]],
                         uint2 local [[thread_position_in_threadgroup]], uint2 listed [[threadgroup_position_in_grid]]) {
    threadgroup atomic_uint anyCount, anySeed;
    bool first = all(local == 0);
    uint2 group = unpackTile(atomic_load_explicit(&lists[kLists + listed.x], memory_order_relaxed),
                             countTiles.get_width());
    uint2 p = group * kGroup + local;
    if (first) {
        atomic_store_explicit(&anyCount, 0, memory_order_relaxed);
        atomic_store_explicit(&anySeed, 0, memory_order_relaxed);
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);
    uint n = inside(a, int2(p)) ? evidence(a, prevColor, curColor, prevMotion, curMotion, count, p) : 0;
    if (n > 0) atomic_store_explicit(&anyCount, 1, memory_order_relaxed);
    if (n >= kHudPersistence) atomic_store_explicit(&anySeed, 1, memory_order_relaxed);
    threadgroup_barrier(mem_flags::mem_threadgroup);
    uint tile = atomic_load_explicit(&anySeed, memory_order_relaxed) != 0    ? kTileSeeded
                : atomic_load_explicit(&anyCount, memory_order_relaxed) != 0 ? kTileCounted
                                                                             : kTileEmpty;
    if (first) countTiles.write(uint4(tile), group);
}

// hud_near, one thread per tile: lists the tiles hud_mask runs on, those with a seed in them or in
// a tile around them (kTileSeeded in countTiles), and those whose HUD, from two frames before, is
// not yet all 0. hud_mask leaves every other tile as it is. It also empties hud_look's list, which
// hud_evidence read last.
kernel void hud_near(device atomic_uint* lists [[buffer(kHudLists)]],
                     texture2d<uint, access::read> countTiles [[texture(kHudCountTiles)]],
                     In hudTiles [[texture(kHudTiles)]], uint2 t [[thread_position_in_grid]]) {
    uint2 tiles = uint2(countTiles.get_width(), countTiles.get_height());
    if (any(t >= tiles)) return;
    if (all(t == 0)) atomic_store_explicit(&lists[kLookArgs], 0, memory_order_relaxed);
    bool near = hudTiles.read(t).r > 0;
    for (int j = -1; j <= 1; j++)
        for (int k = -1; k <= 1; k++) {
            int2 u = int2(t) + int2(k, j);
            near = near || (all(u >= 0) && all(uint2(u) < tiles) && countTiles.read(uint2(u)).r == kTileSeeded);
        }
    if (near) append(lists, kMaskArgs, kLists + tiles.x * tiles.y, t, tiles.x);
}

// hud_mask (the model's `masked`): a pixel with the evidence kHudPersistence frames in a row, or a
// static one within kHudGrow of such a pixel and of its colour. Where neither the group's own tile
// nor one around it holds a seed (kTileSeeded in hud_evidence's countTiles), nothing here is HUD
// and no count is read. Otherwise the group first reads its tile's counts once into threadgroup
// memory: which pixels are seeds; a tile with no seed grows nothing, so its pixels skip the search,
// and a search reads the colour of seeds only. The group then marks its own tile in hudTiles: 1
// where any of its pixels is HUD. Each group is one tile of hud_near's list, dispatched by its
// length, and every thread takes part in each barrier.
kernel void hud_mask(constant Args& a [[buffer(kArgs)]], In prevColor [[texture(kPrevColor)]],
                     In curColor [[texture(kCurColor)]],
                     texture2d<uint, access::read> count [[texture(kHudCount)]],
                     texture2d<uint, access::read> countTiles [[texture(kHudCountTiles)]],
                     texture2d<float, access::write> hud [[texture(kHud)]],
                     texture2d<float, access::read_write> hudTiles [[texture(kHudTiles)]],
                     texture2d<float, access::write> any [[texture(kHudAny)]],
                     device atomic_uint* lists [[buffer(kHudLists)]],
                     uint2 local [[thread_position_in_threadgroup]], uint2 listed [[threadgroup_position_in_grid]],
                     uint2 groupSize [[threads_per_threadgroup]]) {
    threadgroup bool seed[kHudTile * kHudTile];
    threadgroup atomic_uint anySeed, anyFound;
    uint tiles = countTiles.get_width() * countTiles.get_height();
    uint2 group = unpackTile(atomic_load_explicit(&lists[kLists + tiles + listed.x], memory_order_relaxed),
                             countTiles.get_width());
    uint2 p = group * kGroup + local;
    // The tile's first pixel: the group's own first, less the grow.
    int2 origin = int2(group) * kGroup - kHudGrow;
    uint me = local.y * groupSize.x + local.x, threads = groupSize.x * groupSize.y;
    bool in = inside(a, int2(p)), near = false;
    for (int j = -1; j <= 1; j++)
        for (int k = -1; k <= 1; k++) {
            int2 t = int2(group) + int2(k, j);
            near = near || (all(t >= 0) && t.x < int(countTiles.get_width()) &&
                            t.y < int(countTiles.get_height()) && countTiles.read(uint2(t)).r == kTileSeeded);
        }
    // What this texture's tile held, from two frames before (the two trade places each frame): a 0
    // there means its pixels are all 0 already. Every thread reads it before the barrier, and only
    // after it may the tile be written.
    bool held = hudTiles.read(group).r > 0;
    if (me == 0) {
        atomic_store_explicit(&anySeed, 0, memory_order_relaxed);
        atomic_store_explicit(&anyFound, 0, memory_order_relaxed);
    }
    threadgroup_barrier(mem_flags::mem_threadgroup | mem_flags::mem_texture);
    // The same for every thread of the group, so all of it leaves before the next barrier.
    if (!near) {
        if (held) {
            if (in) hud.write(float4(0), p);
            if (me == 0) hudTiles.write(float4(0), group);
        }
        return;
    }
    for (uint i = me; i < uint(kHudTile * kHudTile); i += threads) {
        int2 t = origin + int2(i % kHudTile, i / kHudTile);
        bool s = inside(a, t) && count.read(uint2(t)).r >= kHudPersistence;
        seed[i] = s;
        if (s) atomic_store_explicit(&anySeed, 1, memory_order_relaxed);
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);
    int2 at = int2(p) - origin;
    bool found = in && seed[at.y * kHudTile + at.x];
    if (in && !found && atomic_load_explicit(&anySeed, memory_order_relaxed) != 0) {
        float4 c = curColor.read(p);
        if (difference(c, prevColor.read(p)) <= kStaticSteps)
            for (int j = -kHudGrow; j <= kHudGrow && !found; j++)
                for (int k = -kHudGrow; k <= kHudGrow && !found; k++) {
                    int2 t = at + int2(k, j);
                    found = seed[t.y * kHudTile + t.x] &&
                            difference(c, curColor.read(uint2(origin + t))) <= kGrowSteps;
                }
    }
    if (in) hud.write(float4(found ? 1.0f : 0.0f), p);
    if (found) atomic_store_explicit(&anyFound, 1, memory_order_relaxed);
    threadgroup_barrier(mem_flags::mem_threadgroup);
    bool tile = atomic_load_explicit(&anyFound, memory_order_relaxed) != 0;
    if (me == 0) hudTiles.write(float4(tile ? 1.0f : 0.0f), group);
    // Every group that finds some writes the same 1.
    if (me == 0 && tile) any.write(float4(1), uint2(0));
}

kernel void clear(constant Args& a [[buffer(kArgs)]], device atomic_uint* best [[buffer(kBest)]],
                  device atomic_uint* index [[buffer(kIndex)]], uint2 p [[thread_position_in_grid]]) {
    if (!inside(a, int2(p))) return;
    for (uint i = 0; i <= kChain; i++) {
        atomic_store_explicit(&best[plane(a, i) + lin(a, p)], kEmpty, memory_order_relaxed);
        atomic_store_explicit(&index[plane(a, i) + lin(a, p)], kEmpty, memory_order_relaxed);
    }
}

// Whether a source sample at p (depth key z, its vector v into the other real frame) is
// foreground whose vector misses: nothing within kMissShare of its distance in the square of
// kMissReach around where v points. The square's nearest is that of its column of near_rows' rows.
static bool missing(constant Args& a, device const float* near, int2 p, float z, float2 v, bool fromCur) {
    int2 c = land(float2(p) + v);
    if (!inside(a, c - kMissReach) || !inside(a, c + kMissReach)) return false;  // leaves the screen: no evidence
    uint other = plane(a, fromCur ? 0 : 1);
    float nearest = 2;
    for (int j = -kMissReach; j <= kMissReach; j++) nearest = min(nearest, near[other + lin(a, uint2(c.x, c.y + j))]);
    return 1 - z > (1 - nearest) * (1 + kMissShare);
}

// near_rows: per pixel, each real frame's nearest depth key within kMissReach pixels along its
// row, for the miss test: the square it looks at is then one column of these, 2 * kMissReach + 1
// reads per sample instead of that squared. Columns off the screen are left out; a square that
// leaves the screen is not tested.
kernel void near_rows(constant Args& a [[buffer(kArgs)]], device float* near [[buffer(kNear)]],
                      In prevDepth [[texture(kPrevDepth)]], In curDepth [[texture(kCurDepth)]],
                      uint2 p [[thread_position_in_grid]]) {
    if (!inside(a, int2(p))) return;
    float np = 2, nc = 2;
    for (int k = max(int(p.x) - kMissReach, 0); k <= min(int(p.x) + kMissReach, int(a.width) - 1); k++) {
        np = min(np, depthKey(a, prevDepth.read(uint2(k, p.y)).r));
        nc = min(nc, depthKey(a, curDepth.read(uint2(k, p.y)).r));
    }
    near[plane(a, 0) + lin(a, p)] = np;
    near[plane(a, 1) + lin(a, p)] = nc;
}

// Both splat kernels' view of the two source samples at p: where each goes (vc, vp), its depth
// key bits (zc, zp), whether it keeps only the phases nearer its own frame (mc, mp), and the
// previous sample's chain winner. The newest frame's sample lands at p + vc at t = 0 (its place in
// the older frame); the older frame's at p + vp at t = 1, or on its curve. A previous sample whose
// place in the newest frame is known found its partner there, so it does not miss.
struct Sources { float2 vc, vp; uint zc, zp; bool mc, mp, hc, hp; uint chain; };
// What splat_depth keeps of a source pixel's Sources for the passes after it, a bit each: whether
// each sample misses (mc, mp) and is HUD found (hc, hp). Reading them costs one load where the miss
// test scans 2 * kMissReach + 1 near rows, and splat_index and the footprint ask them of the same
// pixels again and again. kOutDepth's first plane holds them from splat_depth until resolve writes
// it; the fill of the frame before was the last to read it.
enum : uint { kMissCur = 1, kMissPrev = 2, kHudCur = 4, kHudPrev = 8 };
static uint keptBits(thread const Sources& s) {
    return (s.mc ? kMissCur : 0) | (s.mp ? kMissPrev : 0) | (s.hc ? kHudCur : 0) | (s.hp ? kHudPrev : 0);
}
static Sources sources(constant Args& a, thread const Frames& f, device const float* near, int2 p, uint chain) {
    Sources s;
    s.chain = chain;
    s.vc = f.curMotion.read(uint2(p)).rg * a.mvScale;
    s.vp = -f.prevMotion.read(uint2(p)).rg * a.mvScale;
    float fc = depthKey(a, f.curDepth.read(uint2(p)).r), fp = depthKey(a, f.prevDepth.read(uint2(p)).r);
    s.mc = missing(a, near, p, fc, s.vc, true);
    s.mp = chain == kEmpty && missing(a, near, p, fp, s.vp, false);
    s.zc = as_type<uint>(fc);
    s.zp = as_type<uint>(fp);
    // Whether each sample is HUD found (kFoundHud only), read once for all the phases.
    s.hc = f.curAny && f.curHud.read(uint2(p)).r > 0;
    s.hp = f.prevAny && f.prevHud.read(uint2(p)).r > 0;
    return s;
}
// The same Sources with the bits splat_depth kept, in place of the miss tests and HUD reads.
static Sources keptSources(constant Args& a, thread const Frames& f, int2 p, uint chain, uint bits) {
    Sources s;
    s.chain = chain;
    s.vc = f.curMotion.read(uint2(p)).rg * a.mvScale;
    s.vp = -f.prevMotion.read(uint2(p)).rg * a.mvScale;
    s.zc = as_type<uint>(depthKey(a, f.curDepth.read(uint2(p)).r));
    s.zp = as_type<uint>(depthKey(a, f.prevDepth.read(uint2(p)).r));
    s.mc = (bits & kMissCur) != 0;
    s.mp = (bits & kMissPrev) != 0;
    s.hc = (bits & kHudCur) != 0;
    s.hp = (bits & kHudPrev) != 0;
    return s;
}

// Where the two samples land in phase i; (-1, -1) for one shown only in the phases nearer its own frame.
static void landings(constant Args& a, thread const Frames& f, thread const Sources& s, uint i, int2 p, thread int2& qc,
                     thread int2& qp) {
    float t = phaseT(a, i);
    qc = land(float2(p) + s.vc * (1 - t));
    qp = land(float2(p) + previousShift(a, f, lin(a, uint2(p)), s.chain, t));
    if (s.mc && t < 0.5) qc = int2(-1, -1);
    if (s.mp && t >= 0.5) qp = int2(-1, -1);
    // A HUD found is not splatted; the previous frame's at its own pixel, wherever its curve goes.
    if (s.hc) qc = int2(-1, -1);
    if (s.hp) qp = int2(-1, -1);
}

// invert_depth: the newest frame's pixel p lands where its vector points in the previous frame,
// nearest depth winning (atomic min on the chain's depth plane). It also empties its own pixel's
// chain index, which the fill of the frame before read; invert_index, which writes it, runs after.
kernel void invert_depth(constant Args& a [[buffer(kArgs)]], device atomic_uint* best [[buffer(kBest)]],
                         device atomic_uint* index [[buffer(kIndex)]], In curDepth [[texture(kCurDepth)]],
                         In curMotion [[texture(kCurMotion)]], uint2 p [[thread_position_in_grid]]) {
    if (!inside(a, int2(p)) || a.prevStep <= 0) return;
    atomic_store_explicit(&index[plane(a, kChain) + lin(a, p)], kEmpty, memory_order_relaxed);
    int2 q = land(float2(p) + curMotion.read(p).rg * a.mvScale);
    uint z = as_type<uint>(depthKey(a, curDepth.read(p).r));
    if (inside(a, q)) atomic_fetch_min_explicit(&best[plane(a, kChain) + lin(a, uint2(q))], z, memory_order_relaxed);
}

// invert_index: the winners of invert_depth write their index, the lowest among equals, where
// the winning depth is the previous pixel's own surface; elsewhere that pixel was covered or
// uncovered between the two frames, its place in the newest unknown. Every winner has the same
// depth, so all agree, and the chain is final when this pass ends.
kernel void invert_index(constant Args& a [[buffer(kArgs)]], device atomic_uint* best [[buffer(kBest)]],
                         device atomic_uint* index [[buffer(kIndex)]], In prevDepth [[texture(kPrevDepth)]],
                         In curDepth [[texture(kCurDepth)]], In curMotion [[texture(kCurMotion)]],
                         uint2 p [[thread_position_in_grid]]) {
    if (!inside(a, int2(p)) || a.prevStep <= 0) return;
    int2 q = land(float2(p) + curMotion.read(p).rg * a.mvScale);
    float key = depthKey(a, curDepth.read(p).r);
    uint z = as_type<uint>(key);
    if (!inside(a, q)) return;
    uint o = plane(a, kChain) + lin(a, uint2(q));
    if (atomic_load_explicit(&best[o], memory_order_relaxed) == z && sameSurface(depthKey(a, prevDepth.read(uint2(q)).r), key))
        atomic_fetch_min_explicit(&index[o], lin(a, p), memory_order_relaxed);
}

kernel void splat_depth(constant Args& a [[buffer(kArgs)]], device atomic_uint* best [[buffer(kBest)]],
                        device atomic_uint* index [[buffer(kIndex)]], device const float* near [[buffer(kNear)]],
                        In prevColor [[texture(kPrevColor)]], In curColor [[texture(kCurColor)]],
                        In prevDepth [[texture(kPrevDepth)]], In curDepth [[texture(kCurDepth)]],
                        In prevMotion [[texture(kPrevMotion)]], In curMotion [[texture(kCurMotion)]],
                        In prevHud [[texture(kPrevHud)]], In curHud [[texture(kHud)]],
                    In prevHudTiles [[texture(kPrevHudTiles)]], In curHudTiles [[texture(kHudTiles)]],
                    In prevHudAny [[texture(kPrevHudAny)]], In curHudAny [[texture(kHudAny)]],
                        device uint* kept [[buffer(kOutDepth)]], uint2 p [[thread_position_in_grid]]) {
    if (!inside(a, int2(p))) return;
    // The fill of the frame before read these; splat_index, which writes them, runs after.
    for (uint i = 0; i < a.phases * 2; i++) atomic_store_explicit(&index[plane(a, i) + lin(a, p)], kEmpty, memory_order_relaxed);
    // invert_depth's depths are read; the next frame's invert_depth needs them empty. Each thread
    // empties its own pixel, which nothing else reads in this pass.
    if (a.prevStep > 0) atomic_store_explicit(&best[plane(a, kChain) + lin(a, p)], kEmpty, memory_order_relaxed);
    Frames f = {prevColor, curColor, prevDepth, curDepth, prevMotion, curMotion, prevHud, curHud, prevHudTiles, curHudTiles,
                anyHud(prevHudAny), anyHud(curHudAny)};
    Sources s = sources(a, f, near, int2(p), chainOf(a, (device const uint*)index, lin(a, p)));
    kept[lin(a, p)] = keptBits(s);
    for (uint i = 0; i < a.phases; i++) {
        int2 qc, qp;
        landings(a, f, s, i, int2(p), qc, qp);
        if (inside(a, qc)) atomic_fetch_min_explicit(&best[plane(a, i * 2) + lin(a, uint2(qc))], s.zc, memory_order_relaxed);
        if (inside(a, qp)) atomic_fetch_min_explicit(&best[plane(a, i * 2 + 1) + lin(a, uint2(qp))], s.zp, memory_order_relaxed);
    }
}

kernel void splat_index(constant Args& a [[buffer(kArgs)]], device atomic_uint* best [[buffer(kBest)]],
                        device atomic_uint* index [[buffer(kIndex)]], device const float* near [[buffer(kNear)]],
                        In prevColor [[texture(kPrevColor)]], In curColor [[texture(kCurColor)]],
                        In prevDepth [[texture(kPrevDepth)]], In curDepth [[texture(kCurDepth)]],
                        In prevMotion [[texture(kPrevMotion)]], In curMotion [[texture(kCurMotion)]],
                        In prevHud [[texture(kPrevHud)]], In curHud [[texture(kHud)]],
                    In prevHudTiles [[texture(kPrevHudTiles)]], In curHudTiles [[texture(kHudTiles)]],
                    In prevHudAny [[texture(kPrevHudAny)]], In curHudAny [[texture(kHudAny)]],
                        device const uint* kept [[buffer(kOutDepth)]], uint2 p [[thread_position_in_grid]]) {
    if (!inside(a, int2(p))) return;
    Frames f = {prevColor, curColor, prevDepth, curDepth, prevMotion, curMotion, prevHud, curHud, prevHudTiles, curHudTiles,
                anyHud(prevHudAny), anyHud(curHudAny)};
    uint me = lin(a, p);
    Sources s = keptSources(a, f, int2(p), chainOf(a, (device const uint*)index, me), kept[me]);
    for (uint i = 0; i < a.phases; i++) {
        int2 qc, qp;
        landings(a, f, s, i, int2(p), qc, qp);
        // Tie rule: among sources that land at the winning depth (a flat background), the lowest
        // pixel index wins, so the frame does not depend on which thread writes last. The CPU
        // model in model.rs applies the same rule; a change here changes it there.
        if (inside(a, qc)) {
            uint o = plane(a, i * 2) + lin(a, uint2(qc));
            if (atomic_load_explicit(&best[o], memory_order_relaxed) == s.zc) atomic_fetch_min_explicit(&index[o], me, memory_order_relaxed);
        }
        if (inside(a, qp)) {
            uint o = plane(a, i * 2 + 1) + lin(a, uint2(qp));
            if (atomic_load_explicit(&best[o], memory_order_relaxed) == s.zp) atomic_fetch_min_explicit(&index[o], me, memory_order_relaxed);
        }
    }
}

// One end of a pair the footprint pass spans, in one plane (k: 0 the newest frame, 1 the previous)
// of phase t: its exact landing x, that rounded (q), its depth key z, its game vector v, and its
// chain (the previous plane's only), and how far that landing lies from where v alone takes it
// (dev, the model's `deviation`: none in the newest frame's plane). Whether it is shown is
// `shownOf`, asked last, as most pairs fail the other tests first.
struct End { float2 x; int2 q; float z; float2 v; uint chain; float2 dev; };
static End endOf(constant Args& a, thread const Frames& f, device const uint* index, int2 p, uint k, float t) {
    End e;
    uint at = lin(a, uint2(p));
    if (k == 0) {
        e.v = f.curMotion.read(uint2(p)).rg * a.mvScale;
        e.z = depthKey(a, f.curDepth.read(uint2(p)).r);
        e.x = float2(p) + e.v * (1 - t);
        e.chain = kEmpty;
        e.dev = float2(0);
    } else {
        e.chain = chainOf(a, index, at);
        e.v = -f.prevMotion.read(uint2(p)).rg * a.mvScale;
        e.z = depthKey(a, f.prevDepth.read(uint2(p)).r);
        float2 shift = previousShift(a, f, at, e.chain, t);
        e.x = float2(p) + shift;
        e.dev = fma(-e.v, float2(t), shift);
    }
    e.q = land(e.x);
    return e;
}

// Whether the sample at p is shown in plane k of phase t, as `sources` and `landings` decide, from
// the bits splat_depth kept: not a HUD found, and not a miss in the phases farther from its own frame.
static bool shownOf(constant Args& a, device const uint* kept, int2 p, uint k, float t) {
    uint bits = kept[lin(a, uint2(p))];
    return k == 0 ? (bits & kHudCur) == 0 && !(t < 0.5 && (bits & kMissCur) != 0)
                  : (bits & kHudPrev) == 0 && !(t >= 0.5 && (bits & kMissPrev) != 0);
}

// The pair (pa, pb), pb right of or below pa, through its end that won (`won`, 0 for pa, 1 for pb,
// whose End is given): where both ends are shown, one surface, their game vectors within
// kFootVector, their deviations within kFootDeviation and their landings 2 px apart (kFootMax), the
// marks of the segment between the exact landings that land on q compete with (key, end): the
// nearest key, then the lowest nearer end. Whether an end is shown is asked last, once a mark lands
// on q, and the winner's answer is kept in `shown` (kUnknown until asked) for its other pairs.
enum : int { kUnknown = -1 };
static void pairAt(constant Args& a, thread const Frames& f, device const uint* index, device const uint* kept, int2 pa,
                   int2 pb, uint won, thread const End& winner, thread int& shown, uint k, float t, int2 q,
                   thread uint& key, thread uint& end) {
    if (!inside(a, pa) || !inside(a, pb)) return;
    int2 po = won == 0 ? pb : pa;
    End other = endOf(a, f, index, po, k, t);
    End ea = won == 0 ? winner : other, eb = won == 0 ? other : winner;
    if (!inside(a, other.q)) return;
    int span = max(abs(eb.q.x - ea.q.x), abs(eb.q.y - ea.q.y));
    float2 dv = ea.v - eb.v, dd = ea.dev - eb.dev;
    if (span <= 1 || !sameSurface(ea.z, eb.z) || fma(dv.x, dv.x, dv.y * dv.y) > kFootVector * kFootVector ||
        fma(dd.x, dd.x, dd.y * dd.y) > kFootDeviation * kFootDeviation)
        return;
    // land is monotonic, so every mark lands within the box of the two exact ends' landings.
    if (any(q < min(ea.q, eb.q)) || any(q > max(ea.q, eb.q))) return;
    uint mk = kEmpty, me = kEmpty;
    for (int j = 1; j < kFootSteps; j++) {
        float s = float(j) / float(kFootSteps);
        if (any(land(fma(eb.x - ea.x, float2(s), ea.x)) != q)) continue;
        uint z = as_type<uint>(fma(eb.z - ea.z, s, ea.z)) | kFootBit;
        uint e = s < 0.5 ? lin(a, uint2(pa)) : lin(a, uint2(pb));
        if (z < mk || (z == mk && e < me)) { mk = z; me = e; }
    }
    if (mk == kEmpty || !shownOf(a, kept, po, k, t)) return;
    if (shown == kUnknown) shown = shownOf(a, kept, won == 0 ? pa : pb, k, t);
    if (shown == 0) return;
    if (mk < key || (mk == key && me < end)) { key = mk; end = me; }
}

// The footprint of bare pixel q in plane k of phase i (the model's `footprint`): the nearest mark
// there, the lowest nearer end's index among equals, of the pairs q finds through the real winners
// within kFootReach of it: each winner's pairs with its four neighbours. A winner counts only where
// it really landed, so a footprint another thread writes in this pass, whose end landed elsewhere,
// is never one. A pair both of whose ends a nearer surface covers leaves its pixels to the fill.
static void footprintAt(constant Args& a, thread const Frames& f, device atomic_uint* best, device atomic_uint* index,
                        device const uint* kept, uint i, uint k, int2 q) {
    // The chain plane, which this pass does not write, read as the splats read it.
    device const uint* chains = (device const uint*)index;
    float t = phaseT(a, i);
    uint key = kEmpty, end = kEmpty;
    for (int dy = -kFootReach; dy <= kFootReach; dy++)
        for (int dx = -kFootReach; dx <= kFootReach; dx++) {
            int2 w = q + int2(dx, dy);
            if (!inside(a, w)) continue;
            uint s = atomic_load_explicit(&index[plane(a, i * 2 + k) + lin(a, uint2(w))], memory_order_relaxed);
            if (s == kEmpty) continue;
            int2 p = int2(s % a.width, s / a.width);
            End e = endOf(a, f, chains, p, k, t);
            if (any(e.q != w)) continue;
            int shown = kUnknown;
            pairAt(a, f, chains, kept, p, p + int2(1, 0), 0, e, shown, k, t, q, key, end);
            pairAt(a, f, chains, kept, p, p + int2(0, 1), 0, e, shown, k, t, q, key, end);
            pairAt(a, f, chains, kept, p - int2(1, 0), p, 1, e, shown, k, t, q, key, end);
            pairAt(a, f, chains, kept, p - int2(0, 1), p, 1, e, shown, k, t, q, key, end);
        }
    if (key == kEmpty) return;
    uint o = plane(a, i * 2 + k) + lin(a, uint2(q));
    atomic_store_explicit(&best[o], key, memory_order_relaxed);
    atomic_store_explicit(&index[o], end, memory_order_relaxed);
}

// footprint: each group first lists its bare pixels (a plane of a phase no sample landed on), then
// its threads share the list, so that a group's search costs its share of bare pixels rather than
// its slowest thread's; most groups list none. Each item is found alike whichever thread takes it,
// and each writes only its own pixel. Every thread of the padded grid reaches both barriers.
kernel void footprint(constant Args& a [[buffer(kArgs)]], device atomic_uint* best [[buffer(kBest)]],
                      device atomic_uint* index [[buffer(kIndex)]], device const uint* kept [[buffer(kOutDepth)]],
                      In prevColor [[texture(kPrevColor)]], In curColor [[texture(kCurColor)]],
                      In prevDepth [[texture(kPrevDepth)]], In curDepth [[texture(kCurDepth)]],
                      In prevMotion [[texture(kPrevMotion)]], In curMotion [[texture(kCurMotion)]],
                      In prevHud [[texture(kPrevHud)]], In curHud [[texture(kHud)]],
                      In prevHudTiles [[texture(kPrevHudTiles)]], In curHudTiles [[texture(kHudTiles)]],
                      In prevHudAny [[texture(kPrevHudAny)]], In curHudAny [[texture(kHudAny)]],
                      uint2 q [[thread_position_in_grid]], uint2 group [[threadgroup_position_in_grid]],
                      uint me [[thread_index_in_threadgroup]]) {
    // An item: the thread's place in the group, then the phase, then the plane, in 3 bits.
    threadgroup ushort bare[kTile * kTile * kMaxPhases * 2];
    threadgroup atomic_uint count;
    if (me == 0) atomic_store_explicit(&count, 0, memory_order_relaxed);
    threadgroup_barrier(mem_flags::mem_threadgroup);
    if (inside(a, int2(q)))
        for (uint i = 0; i < a.phases; i++)
            for (uint k = 0; k < 2; k++)
                if (atomic_load_explicit(&best[plane(a, i * 2 + k) + lin(a, q)], memory_order_relaxed) == kEmpty)
                    bare[atomic_fetch_add_explicit(&count, 1, memory_order_relaxed)] = ushort(me << 3 | i << 1 | k);
    threadgroup_barrier(mem_flags::mem_threadgroup);
    uint n = atomic_load_explicit(&count, memory_order_relaxed);
    Frames f = {prevColor, curColor, prevDepth, curDepth, prevMotion, curMotion, prevHud, curHud, prevHudTiles, curHudTiles,
                anyHud(prevHudAny), anyHud(curHudAny)};
    for (uint h = me; h < n; h += kTile * kTile) {
        uint item = bare[h], at = item >> 3;
        int2 p = int2(group * kTile + uint2(at % kTile, at / kTile));
        footprintAt(a, f, best, index, kept, (item >> 1) & 3, item & 1, p);
    }
}

kernel void resolve(constant Args& a [[buffer(kArgs)]], device atomic_uint* best [[buffer(kBest)]],
                    device atomic_uint* index [[buffer(kIndex)]], device float* outDepth [[buffer(kOutDepth)]],
                    In prevColor [[texture(kPrevColor)]], In curColor [[texture(kCurColor)]],
                    In prevDepth [[texture(kPrevDepth)]], In curDepth [[texture(kCurDepth)]],
                    In prevMotion [[texture(kPrevMotion)]], In curMotion [[texture(kCurMotion)]],
                    In prevHud [[texture(kPrevHud)]], In curHud [[texture(kHud)]],
                    In prevHudTiles [[texture(kPrevHudTiles)]], In curHudTiles [[texture(kHudTiles)]],
                    In prevHudAny [[texture(kPrevHudAny)]], In curHudAny [[texture(kHudAny)]],
                    Out out0 [[texture(kOut0)]], Out out1 [[texture(kOut0 + 1)]], Out out2 [[texture(kOut0 + 2)]],
                    uint2 q [[thread_position_in_grid]]) {
    if (!inside(a, int2(q))) return;
    Frames f = {prevColor, curColor, prevDepth, curDepth, prevMotion, curMotion, prevHud, curHud, prevHudTiles, curHudTiles,
                anyHud(prevHudAny), anyHud(curHudAny)};
    for (uint i = 0; i < a.phases; i++) {
        uint oc = plane(a, i * 2) + lin(a, q), op = plane(a, i * 2 + 1) + lin(a, q);
        uint bc = atomic_load_explicit(&best[oc], memory_order_relaxed), bp = atomic_load_explicit(&best[op], memory_order_relaxed);
        atomic_store_explicit(&best[oc], kEmpty, memory_order_relaxed);
        atomic_store_explicit(&best[op], kEmpty, memory_order_relaxed);
        uint ic = atomic_load_explicit(&index[oc], memory_order_relaxed), ip = atomic_load_explicit(&index[op], memory_order_relaxed);
        bool hc = bc != kEmpty, hp = bp != kEmpty;
        float dc = as_type<float>(bc & ~kFootBit), dp = as_type<float>(bp & ~kFootBit), d = kHole;
        if (hp || hc) {
            bool same = hp && hc && abs(dp - dc) <= a.depthTol * max(dp, dc);
            // A footprint from the frame farther in time yields to the other frame's real landing
            // of another surface.
            bool fc = hc && (bc & kFootBit) != 0, fp = hp && (bp & kFootBit) != 0;
            float t = phaseT(a, i);
            bool previous = fp && !fc && t >= 0.5 ? false : fc && !fp && t <= 0.5 ? true : dp < dc;
            if (same) d = min(dp, dc);
            else if (hp && (!hc || previous)) { d = dp; ic = kEmpty; }
            else { d = dc; ip = kEmpty; }
            // The fill reads which winners this pixel took.
            atomic_store_explicit(&index[oc], ic, memory_order_relaxed);
            atomic_store_explicit(&index[op], ip, memory_order_relaxed);
            float4 c;
            bool refused = false;  // only the fill's reads are refused
            keptColour(a, f, (device const uint*)index, ic, ip, dc, dp, q, phaseT(a, i), false, c, refused);
            store(out0, out1, out2, i, q, float4(c.rgb, 1));
        }
        outDepth[plane(a, i) + lin(a, q)] = d;
    }
}

kernel void fill(constant Args& a [[buffer(kArgs)]], device const uint* index [[buffer(kIndex)]],
                 device const float* outDepth [[buffer(kOutDepth)]],
                 In prevColor [[texture(kPrevColor)]], In curColor [[texture(kCurColor)]],
                 In prevDepth [[texture(kPrevDepth)]], In curDepth [[texture(kCurDepth)]],
                 In prevMotion [[texture(kPrevMotion)]], In curMotion [[texture(kCurMotion)]],
                 In prevHud [[texture(kPrevHud)]], In curHud [[texture(kHud)]],
                    In prevHudTiles [[texture(kPrevHudTiles)]], In curHudTiles [[texture(kHudTiles)]],
                    In prevHudAny [[texture(kPrevHudAny)]], In curHudAny [[texture(kHudAny)]],
                 Out out0 [[texture(kOut0)]], Out out1 [[texture(kOut0 + 1)]], Out out2 [[texture(kOut0 + 2)]],
                 uint2 q [[thread_position_in_grid]]) {
    if (!inside(a, int2(q))) return;
    // The newest colour over a HUD found, whatever the splat wrote (the model's composite).
    if (anyHud(curHudAny) && curHud.read(q).r > 0) {
        float4 u = float4(curColor.read(q).rgb, 1);
        for (uint i = 0; i < a.phases; i++) store(out0, out1, out2, i, q, u);
        return;
    }
    Frames f = {prevColor, curColor, prevDepth, curDepth, prevMotion, curMotion, prevHud, curHud, prevHudTiles, curHudTiles,
                anyHud(prevHudAny), anyHud(curHudAny)};
    for (uint i = 0; i < a.phases; i++) {
        if (outDepth[plane(a, i) + lin(a, q)] <= kFilled) continue;
        float bestD = -1;
        int2 bestN = int2(q);
        for (int r = 1; r <= kFillRadius && bestD < 0; r++)
            for (int j = -r; j <= r; j++)
                for (int k = -r; k <= r; k++) {
                    if (max(abs(j), abs(k)) != r) continue;  // the ring only
                    int2 n = int2(q) + int2(k, j);
                    if (!inside(a, n)) continue;
                    float nd = outDepth[plane(a, i) + lin(a, uint2(n))];
                    if (nd <= kFilled && nd > bestD) { bestD = nd; bestN = n; }
                }
        // Past the rings: the first valid pixel along each ray, the farthest of those, the first
        // ray's among equals. Only holes the rings left do this work; the blend reuses the walk.
        int hitS[8];
        float hitD[8];
        bool walked = bestD < 0;
        if (walked) {
            rayHits(a, outDepth, i, q, hitS, hitD);
            for (int d = 0; d < 8; d++)
                if (hitS[d] > 0 && hitD[d] > bestD) { bestD = hitD[d]; bestN = int2(q) + kFillRays[d] * hitS[d]; }
        }
        // With nothing in reach, the colour at the hole's own place of whichever real frame is
        // farther there (the background; the other may show the object that moved), the newest
        // among equals: never black.
        bool prevBehind = depthKey(a, prevDepth.read(q).r) > depthKey(a, curDepth.read(q).r);
        float4 c = float4((prevBehind ? prevColor.read(q) : curColor.read(q)).rgb, 1);
        if (bestD >= 0) {
            uint n = lin(a, uint2(bestN));
            uint kc = index[plane(a, i * 2) + n], kp = index[plane(a, i * 2 + 1) + n];
            // The winners' depth keys, as the splat kept them (read only where a side was taken).
            float zc = kc != kEmpty ? depthKey(a, curDepth.read(uint2(kc % a.width, kc / a.width)).r) : 0;
            float zp = kp != kEmpty ? depthKey(a, prevDepth.read(uint2(kp % a.width, kp / a.width)).r) : 0;
            bool refused = false;
            keptColour(a, f, index, kc, kp, zc, zp, q, phaseT(a, i), true, c, refused);
            if (refused) {
                if (!walked) rayHits(a, outDepth, i, q, hitS, hitD);
                rayBlend(f, out0, out1, out2, i, q, hitS, hitD, c);
            }
        }
        store(out0, out1, out2, i, q, float4(c.rgb, 1));
    }
}

// A phase at output pixel q, as the game takes its colour to the output: from the two texels its
// centre lies between in each direction, edges clamped, the fraction eased by smoothstep
// (3f^2 - 2f^3). Fitted on a game's frames, this gives its output from its colour to within one
// 10-bit step on every pixel the UI leaves alone, where plain bilinear misses one pixel in ten
// by seven steps or more.
static float4 scaledAt(constant Args& a, In t, uint2 q) {
    float2 size = float2(a.width, a.height);
    float2 at = (float2(q) + 0.5f) * size / float2(a.outWidth, a.outHeight) - 0.5f;
    float2 base = floor(at);
    float2 f = at - base;
    float2 w = f * f * (3.0f - 2.0f * f);
    uint2 lo = clampTexel(int2(base), uint2(size)), hi = clampTexel(int2(base) + 1, uint2(size));
    float4 top = t.read(uint2(lo.x, lo.y)), topRight = t.read(uint2(hi.x, lo.y));
    float4 bottom = t.read(uint2(lo.x, hi.y)), bottomRight = t.read(uint2(hi.x, hi.y));
    top = top + w.x * (topRight - top);
    bottom = bottom + w.x * (bottomRight - bottom);
    return top + w.y * (bottom - top);
}

// What a composited UI lays over a pixel: nothing (ui false), its own part p over the share k of the
// generated scene (unmixed), or the newest frame's UI whole.
struct Laid {
    bool ui, unmixed;
    float3 p;
    float k;
    float3 whole;
};

static float3 over(Laid l, float3 g) { return l.unmixed ? l.p + l.k * g : l.whole; }

// A frame's UI at a pixel as kept for the next (kUiKept): 10 bits a channel, kKeptConfirmed above.
static uint packUi(float3 c) {
    uint3 v = uint3(floor(saturate(c) * kTenBits + 0.5f));
    return v.r | v.g << 10 | v.b << 20;
}
static float3 unpackUi(uint v) { return float3(v & 1023u, (v >> 10) & 1023u, (v >> 20) & 1023u) / kTenBits; }

// Whether k tells the pair: each channel of the UI's change within kFitTolerance of k times the scene's.
static bool predicts(float3 dc, float3 ds, float k) { return all(abs(dc - k * ds) <= kFitTolerance); }

// k and weight w as kUiEstimates keeps them: k at 10 bits, the weight's code above.
static uint estimate(float k, float w) {
    uint kept = uint(floor(saturate(k) * kTenBits + 0.5f));
    return kept | uint(clamp(floor(log2(w) * kWeightSteps + 0.5f), 1.0f, kWeightCodes)) << 10;
}

// Bit 16 of an estimate as fit, and kept in kUiKept's bit 30: a later pair confirmed its k.
constant uint kConfirmed = 1u << 16;
constant uint kKeptConfirmed = 1u << 30;

// k from the UI and the scene in two frames and the k kept (0 for none), as kUiEstimates keeps it,
// with kConfirmed: the pair's own where it tells k (the scene changed and the UI held still) and the
// kept k does not predict it, the two fit together by least squares where it does, which confirms
// it; the kept k where the pair cannot tell it but the kept k predicts it; else none. A pair's own k
// waits for a later pair to confirm it, as a UI that fades while the scene changes along its own
// colour fits a pair with a k it does not have.
static uint fit(float3 c2, float3 s2, float3 c1, float3 s1, uint kept) {
    float3 ds = s2 - s1, dc = c2 - c1;
    bool has = ((kept & 0xffffu) >> 10) != 0;
    float keptK = float(kept & 1023u) / kTenBits, keptW = exp2(float((kept & 0xffffu) >> 10) / kWeightSteps);
    if (all(abs(ds) <= kSceneChange)) return has && predicts(dc, ds, keptK) ? kept : 0u;
    float dsds = ds.x * ds.x + ds.y * ds.y + ds.z * ds.z;
    float k = clamp((dc.x * ds.x + dc.y * ds.y + dc.z * ds.z) / dsds, 0.0f, 1.0f);
    float w = dsds * kByte * kByte;
    if (!predicts(dc, ds, k)) return 0u;
    if (has && predicts(dc, ds, keptK))
        return estimate(max(keptW * keptK + w * k, 0.0f) / (keptW + w), keptW + w) | kConfirmed;
    return estimate(k, w);
}

// The UI over generated colours by kept k: its own part p = c2 - k s2 and k, where k is kept,
// confirmed and at least kSeeThrough; else whole.
static Laid byEstimate(Laid l, float3 s2, uint e) {
    float k = float(e & 1023u) / kTenBits;
    if (((e & 0xffffu) >> 10) != 0 && (e & kConfirmed) != 0 && k >= kSeeThrough) {
        l.unmixed = true;
        l.k = k;
        l.p = l.whole - k * s2;
    }
    return l;
}

// What composited UI c2 lays over pixel q, whose newest colour is s2. Every thread of the group
// calls it, in or out of the picture: the group is one of kUiTiles' tiles. In the tiles with any UI
// it keeps this frame's UI and k for the next, every pixel, as faint edges of it can lie within
// kUiDifference of the colour; each pixel reads and writes only its own, and the tile's flag is read
// before the barriers and written after. The last frame's tells where the UI held still: a tile the
// UI did not cover then was its colour (s1, scaled from prev when scaled), to within kUiDifference,
// with no k.
static Laid layUi(constant Args& a, bool in, bool scaled, uint2 q, uint2 tile, bool first, float3 c2, float3 s2,
                  In prev, texture2d<uint, access::read_write> kept, texture2d<uint, access::read_write> estimates,
                  texture2d<uint, access::read_write> tiles, threadgroup atomic_uint* anyUi) {
    Laid l = {in && any(abs(c2 - s2) > kUiDifference), false, float3(0), 0, c2};
    bool wasKept = a.uiStep == kUiFollows && tiles.read(tile).r != 0;
    if (first) atomic_store_explicit(anyUi, 0, memory_order_relaxed);
    threadgroup_barrier(mem_flags::mem_threadgroup);
    if (l.ui) atomic_store_explicit(anyUi, 1, memory_order_relaxed);
    threadgroup_barrier(mem_flags::mem_threadgroup);
    bool now = atomic_load_explicit(anyUi, memory_order_relaxed) != 0;
    // An estimate with its kConfirmed from the kept UI's word.
    auto keptEstimate = [&](uint word) { return estimates.read(q).r | ((word & kKeptConfirmed) != 0 ? kConfirmed : 0u); };
    if (a.uiStep == kUiAgain) return l.ui ? byEstimate(l, s2, keptEstimate(kept.read(q).r)) : l;
    if (first) tiles.write(uint4(now ? 1u : 0u), tile);
    if (!now || !in) return l;
    // k is fit where the UI is not told from the colour too: a faint edge that one frame shows within
    // kUiDifference of the colour keeps its k for the next.
    uint e = 0u;
    if (a.uiStep == kUiFollows) {
        float3 s1 = scaled ? scaledAt(a, prev, q).rgb : prev.read(q).rgb;
        uint word = wasKept ? kept.read(q).r : 0u;
        float3 c1 = wasKept ? unpackUi(word) : s1;
        e = fit(c2, s2, c1, s1, wasKept ? keptEstimate(word) : 0u);
    }
    kept.write(uint4(packUi(c2) | ((e & kConfirmed) != 0 ? kKeptConfirmed : 0u)), q);
    estimates.write(uint4(e & 0xffffu), q);
    return l.ui ? byEstimate(l, s2, e) : l;
}

static void scaleAt(constant Args& a, In ui, bool withUi, In p0, In p1, In p2, Out s0, Out s1, Out s2, uint2 q) {
    if (q.x >= a.outWidth || q.y >= a.outHeight) return;
    float4 u = withUi ? ui.read(q) : float4(0);
    for (uint i = 0; i < a.phases; i++) {
        float4 c = scaledAt(a, i == 0 ? p0 : i == 1 ? p1 : p2, q);
        if (u.a > 0) c.rgb = c.rgb + u.a * (u.rgb - c.rgb);
        store(s0, s1, s2, i, q, float4(c.rgb, 1));
    }
}

kernel void scale(constant Args& a [[buffer(kArgs)]], In cur [[texture(kCurColor)]],
                  In p0 [[texture(kOut0)]], In p1 [[texture(kOut0 + 1)]], In p2 [[texture(kOut0 + 2)]],
                  Out s0 [[texture(kScaled0)]], Out s1 [[texture(kScaled0 + 1)]], Out s2 [[texture(kScaled0 + 2)]],
                  uint2 q [[thread_position_in_grid]]) {
    scaleAt(a, cur, false, p0, p1, p2, s0, s1, s2, q);
}

// The phases scaled with the UI laid over them at the output's size: a layer by its alpha, or a
// composited UI as layUi lays it, told against the colours scaled alike.
kernel void scale_ui(constant Args& a [[buffer(kArgs)]], In cur [[texture(kCurColor)]], In prev [[texture(kPrevColor)]],
                     In ui [[texture(kUi)]],
                     In p0 [[texture(kOut0)]], In p1 [[texture(kOut0 + 1)]], In p2 [[texture(kOut0 + 2)]],
                     Out s0 [[texture(kScaled0)]], Out s1 [[texture(kScaled0 + 1)]], Out s2 [[texture(kScaled0 + 2)]],
                     texture2d<uint, access::read_write> kept [[texture(kUiKept)]],
                     texture2d<uint, access::read_write> estimates [[texture(kUiEstimates)]],
                     texture2d<uint, access::read_write> tiles [[texture(kUiTiles)]],
                     uint2 q [[thread_position_in_grid]], uint2 local [[thread_position_in_threadgroup]],
                     uint2 tile [[threadgroup_position_in_grid]]) {
    threadgroup atomic_uint anyUi;
    if (a.uiComposited == 0) {
        scaleAt(a, ui, true, p0, p1, p2, s0, s1, s2, q);
        return;
    }
    bool in = q.x < a.outWidth && q.y < a.outHeight;
    float3 c2 = in ? ui.read(q).rgb : float3(0), colour = in ? scaledAt(a, cur, q).rgb : float3(0);
    Laid l = layUi(a, in, true, q, tile, all(local == 0), c2, colour, prev, kept, estimates, tiles, &anyUi);
    if (!in) return;
    for (uint i = 0; i < a.phases; i++) {
        float4 c = scaledAt(a, i == 0 ? p0 : i == 1 ? p1 : p2, q);
        if (l.ui) c.rgb = over(l, c.rgb);
        store(s0, s1, s2, i, q, float4(c.rgb, 1));
    }
}

kernel void composite(constant Args& a [[buffer(kArgs)]], In cur [[texture(kCurColor)]], In prev [[texture(kPrevColor)]],
                      In ui [[texture(kUi)]],
                      Out out0 [[texture(kOut0)]], Out out1 [[texture(kOut0 + 1)]], Out out2 [[texture(kOut0 + 2)]],
                      texture2d<uint, access::read_write> kept [[texture(kUiKept)]],
                      texture2d<uint, access::read_write> estimates [[texture(kUiEstimates)]],
                      texture2d<uint, access::read_write> tiles [[texture(kUiTiles)]],
                      uint2 q [[thread_position_in_grid]], uint2 local [[thread_position_in_threadgroup]],
                      uint2 tile [[threadgroup_position_in_grid]]) {
    threadgroup atomic_uint anyUi;
    bool in = inside(a, int2(q));
    if (a.uiComposited != 0) {
        float3 c2 = in ? ui.read(q).rgb : float3(0), s2 = in ? cur.read(q).rgb : float3(0);
        Laid l = layUi(a, in, false, q, tile, all(local == 0), c2, s2, prev, kept, estimates, tiles, &anyUi);
        if (!l.ui) return;
        for (uint i = 0; i < a.phases; i++) store(out0, out1, out2, i, q, float4(over(l, load(out0, out1, out2, i, q).rgb), 1));
        return;
    }
    if (!in) return;
    float4 u = ui.read(q);
    if (u.a <= 0) return;
    for (uint i = 0; i < a.phases; i++) {
        float4 c = load(out0, out1, out2, i, q);
        store(out0, out1, out2, i, q, float4(c.rgb + u.a * (u.rgb - c.rgb), 1));
    }
}

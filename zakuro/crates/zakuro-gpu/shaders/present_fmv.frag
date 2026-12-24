#version 450
// Runtime FMV Edge-Directed Upscaler (FSR 1.0 EASU + Moflex Deblock + Resolution-Scaled RCAS)
// Runs on the 3DS top screen during active 30 FPS Moflex / Y2R video playback when resolution > 1x.
// Written as straight-line inline math (no `inout` helper function calls) so SPIR-V compiles into
// a single SSA function with zero Function-storage pointer spills on strict drivers (e.g. Intel Xe2).
// Compiled via naga (glsl-in -> spv-out) and converted to GLSL 330 for OpenGL via `vulkan_frag_to_gl330`:
//   binding 0: top_screen (SAMPLED_IMAGE)
//   binding 1: bot_screen (SAMPLED_IMAGE, unused)
//   binding 2: screen_sampler (SAMPLER)

layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 colour;

layout(set = 0, binding = 0) uniform texture2D top_screen;
layout(set = 0, binding = 1) uniform texture2D bot_screen;
layout(set = 0, binding = 2) uniform sampler screen_sampler;

layout(push_constant) uniform FmvCrop {
    vec4 top_area;
    vec4 top_bounds;
    vec4 bot_area;
    vec4 bot_bounds;
    float scale;
    float pad0;
    int pad1;
    int mode;
} crop;

#define FMV_LUMA(c) dot((c), vec3(0.25, 0.50, 0.25))
#define FMV_MAX3(c) max((c).r, max((c).g, (c).b))
#define FMV_SAMPLE(ox, oy) textureLod(sampler2D(top_screen, screen_sampler), clamp(crop.top_area.xy + (fp + vec2((ox), (oy)) + 0.5) * step_uv, crop.top_bounds.xy, crop.top_bounds.zw), 0.0).rgb

#define FMV_EASU_SET(w, lB, lD, lE, lF, lH) \
    { \
        float _w = (w); \
        float _dc = (lF) - (lD); \
        float _lenX = max(abs((lF) - (lE)), abs((lE) - (lD))); \
        _lenX = (_lenX > 1e-5) ? clamp(abs(_dc) / _lenX, 0.0, 1.0) : 0.0; \
        _lenX = _lenX * _lenX; \
        float _dy = (lH) - (lB); \
        float _lenY = max(abs((lH) - (lE)), abs((lE) - (lB))); \
        _lenY = (_lenY > 1e-5) ? clamp(abs(_dy) / _lenY, 0.0, 1.0) : 0.0; \
        _lenY = _lenY * _lenY; \
        dir += vec2(_dc, _dy) * _w; \
        len += (_lenX + _lenY) * 0.5 * _w; \
    }

#define FMV_EASU_TAP(ox, oy, c) \
    { \
        vec2 _off = vec2((ox), (oy)) - f; \
        vec2 _v = vec2(_off.x * dir.x + _off.y * dir.y, _off.y * dir.x - _off.x * dir.y) * len2; \
        float _d2 = min(dot(_v, _v), clp); \
        float _wB = (2.0 / 5.0) * _d2 - 1.0; \
        float _wA = lob * _d2 - 1.0; \
        _wB = _wB * _wB; \
        _wA = _wA * _wA; \
        _wB = (25.0 / 16.0) * _wB - (25.0 / 16.0 - 1.0); \
        float _tw = _wB * _wA; \
        aC += (c) * _tw; \
        aW += _tw; \
    }

void main() {
    // 3DS top-screen Moflex FMVs are decoded at 400x240 logical pixels.
    const vec2 MV_SIZE = vec2(400.0, 240.0);
    vec2 step_uv = crop.top_area.zw / MV_SIZE;
    vec2 pp = uv * MV_SIZE - 0.5;
    vec2 fp = floor(pp);
    vec2 f = pp - fp;

    // Exact 12-tap FSR 1.0 EASU stencil on true 400x240 movie pixel centers:
    //       b  c
    //    e  f  g  h
    //    i  j  k  l
    //       n  o
    vec3 b  = FMV_SAMPLE( 0.0, -1.0);
    vec3 c  = FMV_SAMPLE( 1.0, -1.0);
    vec3 e  = FMV_SAMPLE(-1.0,  0.0);
    vec3 f0 = FMV_SAMPLE( 0.0,  0.0);
    vec3 g  = FMV_SAMPLE( 1.0,  0.0);
    vec3 h  = FMV_SAMPLE( 2.0,  0.0);
    vec3 i  = FMV_SAMPLE(-1.0,  1.0);
    vec3 j  = FMV_SAMPLE( 0.0,  1.0);
    vec3 k  = FMV_SAMPLE( 1.0,  1.0);
    vec3 l  = FMV_SAMPLE( 2.0,  1.0);
    vec3 n  = FMV_SAMPLE( 0.0,  2.0);
    vec3 o  = FMV_SAMPLE( 1.0,  2.0);

    float lb = FMV_LUMA(b);
    float lc = FMV_LUMA(c);
    float le = FMV_LUMA(e);
    float lf = FMV_LUMA(f0);
    float lg = FMV_LUMA(g);
    float lh = FMV_LUMA(h);
    float li = FMV_LUMA(i);
    float lj = FMV_LUMA(j);
    float lk = FMV_LUMA(k);
    float ll = FMV_LUMA(l);
    float ln = FMV_LUMA(n);
    float lo = FMV_LUMA(o);

    vec2 dir = vec2(0.0);
    float len = 0.0;
    FMV_EASU_SET((1.0 - f.x) * (1.0 - f.y), lb, le, lf, lg, lj);
    FMV_EASU_SET(f.x * (1.0 - f.y),         lc, lf, lg, lh, lk);
    FMV_EASU_SET((1.0 - f.x) * f.y,         lf, li, lj, lk, ln);
    FMV_EASU_SET(f.x * f.y,                 lg, lj, lk, ll, lo);

    float dir_r = dot(dir, dir);
    if (dir_r < 1e-6) {
        dir = vec2(1.0, 0.0);
        len = 0.0;
    } else {
        dir *= inversesqrt(dir_r);
    }

    vec3 c_min = min(min(f0, g), min(j, k));
    vec3 c_max = max(max(f0, g), max(j, k));
    float contrast = FMV_MAX3(c_max - c_min);

    // Damp directional stretching on flat low-contrast Moflex macroblock areas so skies
    // and smooth gradients stay silky without directional block streaking.
    float flat_gate = smoothstep(0.025, 0.11, contrast);
    len = clamp(len * len * flat_gate, 0.0, 1.0);

    float stretch = dot(dir, dir) / max(abs(dir.x), abs(dir.y));
    vec2 len2 = vec2(1.0 + (stretch - 1.0) * len, 1.0 - 0.5 * len);
    float lob = 0.5 + ((0.25 - 0.04) - 0.5) * len;
    float clp = 1.0 / lob;

    vec3 aC = vec3(0.0);
    float aW = 0.0;
    FMV_EASU_TAP( 0.0, -1.0, b);
    FMV_EASU_TAP( 1.0, -1.0, c);
    FMV_EASU_TAP(-1.0,  0.0, e);
    FMV_EASU_TAP( 0.0,  0.0, f0);
    FMV_EASU_TAP( 1.0,  0.0, g);
    FMV_EASU_TAP( 2.0,  0.0, h);
    FMV_EASU_TAP(-1.0,  1.0, i);
    FMV_EASU_TAP( 0.0,  1.0, j);
    FMV_EASU_TAP( 1.0,  1.0, k);
    FMV_EASU_TAP( 2.0,  1.0, l);
    FMV_EASU_TAP( 0.0,  2.0, n);
    FMV_EASU_TAP( 1.0,  2.0, o);

    vec3 easu_col = clamp(aC / max(aW, 1e-5), c_min, c_max);
    vec3 c_lo = mix(mix(f0, g, f.x), mix(j, k, f.x), f.y);

    // Subtle Moflex deblock in very smooth regions (contrast < 0.055): softly blend
    // toward the wider 8-neighbor surround to smooth 8x8 block seams in skies/gradients.
    vec3 ring_avg = (b + c + e + h + i + l + n + o) * 0.125;
    float deblock_w = (1.0 - smoothstep(0.015, 0.06, contrast)) * 0.28;
    vec3 base_col = mix(easu_col, mix(easu_col, ring_avg, 0.5), deblock_w);

    // Resolution-scaled contrast-adaptive sharpening (RCAS-style), strictly clamped to
    // [c_min, c_max] for zero haloing/ringing and gated off in flat noisy areas.
    float sharp_amt = clamp((crop.scale - 1.0) * 0.24, 0.0, 0.78);
    float sharp_gate = smoothstep(0.035, 0.14, contrast);
    vec3 out_col = clamp(base_col + (easu_col - c_lo) * (sharp_amt * sharp_gate), c_min, c_max);

    // Preserve native high-res (2x..6x) subtitles/UI overlays drawn on top of an FMV:
    // movie pixels (nearest or bilinear) always lie inside [c_min, c_max], while crisp
    // high-res sub-pixel strokes spike outside [c_min, c_max].
    vec2 at_hi = clamp(crop.top_area.xy + uv * crop.top_area.zw, crop.top_bounds.xy, crop.top_bounds.zw);
    vec3 c_hi = textureLod(sampler2D(top_screen, screen_sampler), at_hi, 0.0).rgb;
    vec3 outside = max(c_min - c_hi, c_hi - c_max);
    float overlay_w = smoothstep(0.05, 0.14, FMV_MAX3(outside));
    out_col = mix(out_col, c_hi, overlay_w);

    colour = vec4(clamp(out_col, 0.0, 1.0), 1.0);
}

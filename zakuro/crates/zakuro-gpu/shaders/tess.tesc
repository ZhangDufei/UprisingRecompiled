#version 450

// Adaptive crack-free Phong Tessellation Control Shader for Kid Icarus: Uprising (Zakuro Vulkan).
// Subdivides only genuinely curved 3D lit geometry (characters, weapons, bosses, columns, arches)
// proportionally to surface curvature * screen-space edge length, while bypassing flat walls,
// sharp creases, off-screen edges, and any draw whose `in_view` does not match the 3D projection.

layout(vertices = 3) out;

layout(location = 0) in vec4 in_color[];
layout(location = 1) in vec4 in_texcoords01[];
layout(location = 2) in vec3 in_texcoord2[];
layout(location = 3) in float in_depth[];
layout(location = 4) in vec4 in_quaternion[];
layout(location = 5) in vec3 in_view[];

layout(location = 0) out vec4 tc_color[3];
layout(location = 1) out vec4 tc_texcoords01[3];
layout(location = 2) out vec3 tc_texcoord2[3];
layout(location = 3) out float tc_depth[3];
layout(location = 4) out vec4 tc_quaternion[3];
layout(location = 5) out vec3 tc_view[3];

struct Light {
    vec4 specular0;
    vec4 specular1;
    vec4 diffuse;
    vec4 ambient;
    vec4 position;
    vec4 direction;
    vec4 spot;
    vec4 distance;
    uvec4 flags;
};

layout(std140, set = 0, binding = 3) uniform Draw {
    uvec4 tev[12];
    uvec4 misc;
    uvec4 units[3];
    uvec4 flags;
    uvec4 light_config;
    uvec4 light_flags;
    uvec4 lookups[7];
    vec4 global_ambient;
    Light lights[8];
    uvec4 proctex[2];
    uvec4 fog;
    vec4 pbr_params;
    uvec4 pbr_flags;
    vec4 pbr_light;
    // Row-major 4x4 perspective projection (view -> PICA clip) and Phong tessellation controls:
    // tess_params: x = max_level (0 = off, 4 = balanced, 6 = ultra), y = phong_alpha,
    //              z = crease_cos_lo, w = crease_cos_hi
    vec4 tess_proj[4];
    vec4 tess_params;
};

vec3 quat_normal(vec4 q) {
    float l = length(q);
    if (l < 1e-4) {
        return vec3(0.0);
    }
    vec4 u = q / l;
    vec3 v = vec3(0.0, 0.0, 1.0);
    vec3 inner = cross(u.xyz, v);
    return v + 2.0 * cross(u.xyz, inner + v * u.w);
}

bool proj_matches_clip(vec3 p_view, vec4 clip_pos) {
    if (clip_pos.w <= 1e-4) {
        return false;
    }
    vec4 pv = vec4(p_view, 1.0);
    vec4 pr = vec4(
        dot(tess_proj[0], pv),
        dot(tess_proj[1], pv),
        -dot(tess_proj[2], pv),
        dot(tess_proj[3], pv)
    );
    if (pr.w <= 1e-4) {
        return false;
    }
    vec2 err = pr.xy / pr.w - clip_pos.xy / clip_pos.w;
    return dot(err, err) < 0.004;
}

// Symmetric in (a, b) so shared edges between adjacent triangles ALWAYS get identical tess levels.
float edge_tess_level(int a, int b, vec3 na, vec3 nb, float max_lvl, float vp_max) {
    if (dot(na, na) < 0.25 || dot(nb, nb) < 0.25) {
        return 1.0;
    }
    float d = clamp(dot(na, nb), -1.0, 1.0);
    // Flat edge (< 2.3 deg) or hard crease (> ~81 deg): keep straight with 0 extra triangles.
    if (d > 0.9992 || d < tess_params.z) {
        return 1.0;
    }
    vec4 ca = gl_in[a].gl_Position;
    vec4 cb = gl_in[b].gl_Position;
    if (ca.w <= 1e-4 || cb.w <= 1e-4) {
        return 1.0;
    }
    vec2 ndc_a = ca.xy / ca.w;
    vec2 ndc_b = cb.xy / cb.w;
    // Skip subdividing edges completely outside the viewport frustum.
    if ((ndc_a.x < -1.35 && ndc_b.x < -1.35) || (ndc_a.x > 1.35 && ndc_b.x > 1.35) ||
        (ndc_a.y < -1.35 && ndc_b.y < -1.35) || (ndc_a.y > 1.35 && ndc_b.y > 1.35)) {
        return 1.0;
    }
    float crease_w = smoothstep(tess_params.z, tess_params.w, d);
    float sin_theta = sqrt(max(1.0 - d * d, 0.0));
    float px = length(ndc_b - ndc_a) * 0.5 * vp_max;
    float amount = sin_theta * px * 0.14 * crease_w;
    // Fractional odd spacing clusters new vertices at the ends near level 1.
    // Bring visible curved body edges to level 3 sooner, retaining the budget.
    if (abs(tess_params.y) > 0.70) {
        amount = max(amount, 2.0 * smoothstep(0.18, 1.20, amount));
    }
    return clamp(1.0 + amount, 1.0, max_lvl);
}

void main() {
    gl_out[gl_InvocationID].gl_Position = gl_in[gl_InvocationID].gl_Position;
    tc_color[gl_InvocationID] = in_color[gl_InvocationID];
    tc_texcoords01[gl_InvocationID] = in_texcoords01[gl_InvocationID];
    tc_texcoord2[gl_InvocationID] = in_texcoord2[gl_InvocationID];
    tc_depth[gl_InvocationID] = in_depth[gl_InvocationID];
    tc_quaternion[gl_InvocationID] = in_quaternion[gl_InvocationID];
    tc_view[gl_InvocationID] = in_view[gl_InvocationID];

    if (gl_InvocationID == 0) {
        float max_lvl = tess_params.x;
        if (max_lvl <= 1.01) {
            gl_TessLevelOuter[0] = 1.0;
            gl_TessLevelOuter[1] = 1.0;
            gl_TessLevelOuter[2] = 1.0;
            gl_TessLevelInner[0] = 1.0;
        } else {
            // Check projection self-consistency per vertex so an edge shared between an
            // in-frustum triangle and a near-plane-clipped neighbor ALWAYS gets identical
            // tessellation levels (zero T-junction cracks along camera near-plane borders).
            bool ok0 = proj_matches_clip(-in_view[0], gl_in[0].gl_Position);
            bool ok1 = proj_matches_clip(-in_view[1], gl_in[1].gl_Position);
            bool ok2 = proj_matches_clip(-in_view[2], gl_in[2].gl_Position);
            vec3 n0 = quat_normal(in_quaternion[0]);
            vec3 n1 = quat_normal(in_quaternion[1]);
            vec3 n2 = quat_normal(in_quaternion[2]);
            float vp_w = float((pbr_flags.w >> 16u) & 0xFFFFu);
            float vp_h = float(pbr_flags.w & 0xFFFFu);
            float vp_max = max(max(vp_w, vp_h), 400.0);
            // Vulkan triangle patch edge convention:
            // Outer[0] = edge (1,2) opposite v0; Outer[1] = edge (2,0) opposite v1; Outer[2] = edge (0,1) opposite v2.
            float e0 = (ok1 && ok2) ? edge_tess_level(1, 2, n1, n2, max_lvl, vp_max) : 1.0;
            float e1 = (ok2 && ok0) ? edge_tess_level(2, 0, n2, n0, max_lvl, vp_max) : 1.0;
            float e2 = (ok0 && ok1) ? edge_tess_level(0, 1, n0, n1, max_lvl, vp_max) : 1.0;
            gl_TessLevelOuter[0] = e0;
            gl_TessLevelOuter[1] = e1;
            gl_TessLevelOuter[2] = e2;
            gl_TessLevelInner[0] = max(e0, max(e1, e2));
        }
    }
}

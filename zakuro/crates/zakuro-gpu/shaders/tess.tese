#version 450

// Smooth Crack-Free Edge-Decomposed Phong Tessellation Evaluation Shader (Boubekeur & Alexa 2008).
// Evaluates curved tangent-plane surface positions in view space with crease protection, projects
// the curvature delta exactly through the live PICA200 perspective projection matrix, and keeps
// original triangle corners bit-exact with zero holes or spikes.

layout(triangles, fractional_odd_spacing, cw) in;

layout(location = 0) in vec4 tc_color[];
layout(location = 1) in vec4 tc_texcoords01[];
layout(location = 2) in vec3 tc_texcoord2[];
layout(location = 3) in float tc_depth[];
layout(location = 4) in vec4 tc_quaternion[];
layout(location = 5) in vec3 tc_view[];

layout(location = 0) out vec4 out_color;
layout(location = 1) out vec4 out_texcoords01;
layout(location = 2) out vec3 out_texcoord2;
layout(location = 3) noperspective out float out_depth;
layout(location = 4) out vec4 out_quaternion;
layout(location = 5) out vec3 out_view;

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

// Exact Boubekeur-Alexa Phong edge curvature term; strictly symmetric in (a, b) so shared edges
// across adjacent triangles produce identical curves with zero cracks, while hard creases stay sharp.
vec3 edge_phong_disp(vec3 pa, vec3 na, vec3 pb, vec3 nb) {
    if (dot(na, na) < 0.25 || dot(nb, nb) < 0.25) {
        return vec3(0.0);
    }
    float d = clamp(dot(na, nb), -1.0, 1.0);
    if (d > 0.9992 || d < tess_params.z) {
        return vec3(0.0);
    }
    float crease_w = smoothstep(tess_params.z, tess_params.w, d);
    vec3 e = pb - pa;
    float elen = length(e);
    if (elen < 1e-5) {
        return vec3(0.0);
    }
    vec3 disp = (dot(e, nb) * nb - dot(e, na) * na) * crease_w;
    float dlen = length(disp);
    // For Pit in Ultra, allow more of the Phong arc on curved limbs.
    // Use only shared edge data, with no extra displacement on hard folds.
    float cap = 0.30;
    if (abs(tess_params.y) > 0.70) {
        cap += 0.20 * smoothstep(0.28, 0.53, d);
    }
    float max_d = elen * cap;
    if (dlen > max_d) {
        disp *= max_d / dlen;
    }
    return disp;
}

void main() {
    float u = gl_TessCoord.x;
    float v = gl_TessCoord.y;
    float w = gl_TessCoord.z;

    vec3 p0 = -tc_view[0];
    vec3 p1 = -tc_view[1];
    vec3 p2 = -tc_view[2];
    vec3 p_lin = u * p0 + v * p1 + w * p2;

    vec4 clip_lin = u * gl_in[0].gl_Position + v * gl_in[1].gl_Position + w * gl_in[2].gl_Position;
    vec3 delta_view = vec3(0.0);

    float alpha = abs(tess_params.y);
    if (tess_params.x > 1.01 && alpha > 0.001) {
        // Gate Phong displacement strictly per edge so a shared edge with a near-plane-clipped
        // neighbor triangle stays bit-exact with zero T-junction cracks.
        bool ok0 = proj_matches_clip(p0, gl_in[0].gl_Position);
        bool ok1 = proj_matches_clip(p1, gl_in[1].gl_Position);
        bool ok2 = proj_matches_clip(p2, gl_in[2].gl_Position);
        vec3 n0 = quat_normal(tc_quaternion[0]);
        vec3 n1 = quat_normal(tc_quaternion[1]);
        vec3 n2 = quat_normal(tc_quaternion[2]);
        vec3 d01 = (ok0 && ok1) ? edge_phong_disp(p0, n0, p1, n1) : vec3(0.0);
        vec3 d12 = (ok1 && ok2) ? edge_phong_disp(p1, n1, p2, n2) : vec3(0.0);
        vec3 d20 = (ok2 && ok0) ? edge_phong_disp(p2, n2, p0, n0) : vec3(0.0);
        delta_view = alpha * (u * v * d01 + v * w * d12 + w * u * d20);
    }

    vec4 clip_pos = clip_lin;
    if (clip_lin.w > 1e-4 && dot(delta_view, delta_view) > 1e-10) {
        vec4 dv4 = vec4(delta_view, 0.0);
        vec4 clip_delta = vec4(
            dot(tess_proj[0], dv4),
            dot(tess_proj[1], dv4),
            -dot(tess_proj[2], dv4),
            dot(tess_proj[3], dv4)
        );
        vec4 cand = clip_lin + clip_delta;
        if (cand.w > 1e-4) {
            clip_pos = cand;
        } else {
            delta_view = vec3(0.0);
        }
    } else {
        delta_view = vec3(0.0);
    }

    // Optional coverage view: separate patches only when hardware subdivides them.
    if (tess_params.y < 0.0 && gl_TessLevelInner[0] > 1.0) {
        vec4 center = (gl_in[0].gl_Position + gl_in[1].gl_Position + gl_in[2].gl_Position) / 3.0;
        clip_pos = mix(clip_pos, center, 0.55);
    }
    gl_Position = clip_pos;
    out_color = u * tc_color[0] + v * tc_color[1] + w * tc_color[2];
    out_texcoords01 = u * tc_texcoords01[0] + v * tc_texcoords01[1] + w * tc_texcoords01[2];
    out_texcoord2 = u * tc_texcoord2[0] + v * tc_texcoord2[1] + w * tc_texcoord2[2];
    out_view = -(p_lin + delta_view);

    // Hemisphere-aligned quaternion interpolation so curved normals remain continuous.
    vec4 q0 = tc_quaternion[0];
    vec4 q1 = dot(q0, tc_quaternion[1]) < 0.0 ? -tc_quaternion[1] : tc_quaternion[1];
    vec4 q2 = dot(q0, tc_quaternion[2]) < 0.0 ? -tc_quaternion[2] : tc_quaternion[2];
    vec4 qm = u * q0 + v * q1 + w * q2;
    float ql = length(qm);
    out_quaternion = ql > 1e-5 ? (qm / ql) : q0;

    if (dot(delta_view, delta_view) > 1e-10) {
        float depth_scale = uintBitsToFloat(flags.z);
        float depth_offset = uintBitsToFloat(flags.w);
        out_depth = (-clip_pos.z / clip_pos.w) * depth_scale + depth_offset;
    } else {
        out_depth = u * tc_depth[0] + v * tc_depth[1] + w * tc_depth[2];
    }
}

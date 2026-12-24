#version 450

// the PICA200's fragment stages for one draw, the texture units, fragment
// lighting and the six combiners, then the alpha test. they follow the
// software rasterizer, which follows the hardware.

layout(location = 0) in vec4 in_color;
layout(location = 1) in vec4 in_texcoords01;
layout(location = 2) in vec3 in_texcoord2;
layout(location = 3) noperspective in float in_depth;
layout(location = 4) in vec4 in_quaternion;
layout(location = 5) in vec3 in_view;

layout(location = 0) out vec4 out_color;

// what decides the shape of the fragment stages comes in as specialization
// constants, a pipeline for each combination, so the driver compiles away
// the combiners' switches and the stages a draw does not use. per combiner
// stage the source, operand, combiner and scale registers, then the buffer
// update, the texture units' configuration, whether lighting is on, the
// alpha test's switch and function, and the depth mode
layout(constant_id = 0) const uint SOURCE0 = 0u;
layout(constant_id = 1) const uint SOURCE1 = 0u;
layout(constant_id = 2) const uint SOURCE2 = 0u;
layout(constant_id = 3) const uint SOURCE3 = 0u;
layout(constant_id = 4) const uint SOURCE4 = 0u;
layout(constant_id = 5) const uint SOURCE5 = 0u;
layout(constant_id = 6) const uint OPERAND0 = 0u;
layout(constant_id = 7) const uint OPERAND1 = 0u;
layout(constant_id = 8) const uint OPERAND2 = 0u;
layout(constant_id = 9) const uint OPERAND3 = 0u;
layout(constant_id = 10) const uint OPERAND4 = 0u;
layout(constant_id = 11) const uint OPERAND5 = 0u;
layout(constant_id = 12) const uint COMBINER0 = 0u;
layout(constant_id = 13) const uint COMBINER1 = 0u;
layout(constant_id = 14) const uint COMBINER2 = 0u;
layout(constant_id = 15) const uint COMBINER3 = 0u;
layout(constant_id = 16) const uint COMBINER4 = 0u;
layout(constant_id = 17) const uint COMBINER5 = 0u;
layout(constant_id = 18) const uint SCALE0 = 0u;
layout(constant_id = 19) const uint SCALE1 = 0u;
layout(constant_id = 20) const uint SCALE2 = 0u;
layout(constant_id = 21) const uint SCALE3 = 0u;
layout(constant_id = 22) const uint SCALE4 = 0u;
layout(constant_id = 23) const uint SCALE5 = 0u;
layout(constant_id = 24) const uint UPDATE = 0u;
layout(constant_id = 25) const uint TEXTURE_CONFIG = 0u;
layout(constant_id = 26) const uint LIGHTING = 0u;
layout(constant_id = 27) const uint ALPHA_TEST = 0u;
layout(constant_id = 28) const uint DEPTH_MODE = 0u;
// set, a generic pipeline that reads the above from the draw's registers
// instead, to draw with while the one for its combination compiles. it
// keeps lighting and the procedural texture's switch, a lot of code it goes
// without when they are off. it masks the rest as hardware.rs masks the
// constants, so the two draw the same
layout(constant_id = 29) const uint DYNAMIC = 0u;
// the lighting's shape, see Lighting::shape, zero where the uniforms have it:
// bit 0 set, 1-4 the lights, 5-11 the tables read, 12-18 which take the
// absolute value, 19-22 the configuration, 23 the half vector, 24 the view
// vector, 25-26 the bump mode, 27 the shadow, 28-29 the fresnel into the
// primary and secondary alpha, 30 clamping highlights; then the tables'
// inputs, three bits each
layout(constant_id = 30) const uint LIGHT_SHAPE = 0u;
layout(constant_id = 31) const uint LIGHT_INPUTS = 0u;

layout(set = 0, binding = 0) uniform sampler2D texture0;
layout(set = 0, binding = 1) uniform sampler2D texture1;
layout(set = 0, binding = 2) uniform sampler2D texture2;
layout(set = 0, binding = 9) uniform sampler2D pbr_normal_tex;
layout(set = 0, binding = 10) uniform sampler2D pbr_orm_tex;
layout(set = 0, binding = 11) uniform sampler2D pbr_emissive_tex;

struct Light {
    vec4 specular0;
    vec4 specular1;
    vec4 diffuse;
    vec4 ambient;
    vec4 position;
    vec4 direction;
    vec4 spot;
    // bias and scale into the distance table
    vec4 distance;
    // x, 1 directional, 2 two sided, 4 and 8 geometric factors, 16 distance
    // attenuation, 32 spotlight, 64 shadowed, y, which light it is
    uvec4 flags;
};

layout(std140, set = 0, binding = 3) uniform Draw {
    // per stage the source, operand, combiner, constant and scale registers
    uvec4 tev[12];
    // the buffer update and buffer color registers, the alpha test and the
    // texture unit configuration
    uvec4 misc;
    // per unit the configuration word and the border color
    uvec4 units[3];
    // x, 1 a w-buffer, 2 depth from the fragment's z, y, lighting is on,
    // z and w, the depth map's scale and offset
    uvec4 flags;
    // x, the configuration, y, how many lights, z, bump mapping, w, shadow
    uvec4 light_config;
    // x, fresnel into the primary alpha, y, into the secondary, z, clamp
    // highlights, w, 1 when the half vector is read, 2 the view vector
    uvec4 light_flags;
    // distribution 0 and 1, fresnel, reflection red, green and blue and the
    // spotlight, each whether it is read, its input, abs and scale
    uvec4 lookups[7];
    vec4 global_ambient;
    Light lights[8];
    // the procedural texture's registers, the configuration, the noise's
    // u and v and its frequencies, then its table's configuration and
    // offset
    uvec4 proctex[2];
    // x, the fog's color
    uvec4 fog;
    // Live PBR + POM controls & companion-map flags populated by hardware.rs:
    // pbr_params: x = pbr_strength, y = bump_strength, z = pom_strength, w = specular_strength
    // pbr_flags:  x = bitmask (1: active_3d, 2: has_nrm, 4: has_orm, 8: has_emi,
    //                          16: is_lit, 32: is_indoor, 64: is_blended, 128: is_hd_tex),
    //             y = tex0_w, z = tex0_h, w = packed viewport (vp_w << 16 | vp_h)
    // pbr_light:  xyz = view-space key light direction, w = top_aspect
    vec4 pbr_params;
    uvec4 pbr_flags;
    vec4 pbr_light;
    // Smooth Phong Tessellation parameters (read by tess.tesc / tess.tese on binding 3)
    vec4 tess_proj[4];
    vec4 tess_params;
};

// a combiner stage's source, operand, combiner and scale registers, the
// pipeline's constants or, generic, the draw's
uvec4 stage_registers(uint stage, uvec4 constants) {
    if (DYNAMIC == 0u) {
        return constants;
    }
    uvec4 registers = tev[stage * 2u];
    return uvec4(registers.x & 0x0FFF0FFFu, registers.y & 0x00777FFFu, registers.z & 0x000F000Fu, tev[stage * 2u + 1u].x & 0x00030003u);
}

layout(std430, set = 0, binding = 4) restrict readonly buffer Tables {
    // 24 tables of 256 entries, a value and the step to the next, then the
    // procedural texture's noise, color map and alpha map, 128 entries
    // each, and its 256 colors and their steps, two pairs an entry, then
    // the fog's 128, a value and a step
    vec2 tables[];
};

const uint PROCTEX_MAPS = 24u * 256u;
const uint PROCTEX_COLORS = PROCTEX_MAPS + 3u * 128u;
const uint PROCTEX_STEPS = PROCTEX_COLORS + 2u * 256u;
const uint FOG_TABLE = PROCTEX_STEPS + 2u * 256u;

const uint DISTRIBUTION0 = 0u;
const uint DISTRIBUTION1 = 1u;
const uint FRESNEL = 3u;
const uint REFLECT_BLUE = 4u;
const uint REFLECT_GREEN = 5u;
const uint REFLECT_RED = 6u;
const uint SPOTLIGHT = 8u;
const uint DISTANCE = 16u;

vec4 unpack_color(uint value) {
    return unpackUnorm4x8(value);
}

// a texture unit's sample, with v = 0 at the bottom row as the PICA has it
// and the border color outside the texture where the unit clamps to it
vec4 sample_unit(uint unit, vec2 uv) {
    uint config = units[unit].x;
    uint wrap_t = (config >> 8) & 7u;
    uint wrap_s = (config >> 12) & 7u;
    // precise as the combiners are. the coordinate itself the driver may
    // still interpolate a hair apart from one shader to another
    // a unit reading a surface's own image (units[unit].z) has its rows
    // bottom first already, as the PICA's
    precise vec2 st = vec2(uv.x, units[unit].z != 0u ? uv.y : 1.0 - uv.y);
    // sampled before the border is decided on for each fragment, so that a
    // texture pack's picture picks which of its sizes to draw with from all
    // of a fragment's neighbours
    vec4 sampled;
    if (unit == 0u) {
        sampled = texture(texture0, st);
    } else if (unit == 1u) {
        sampled = texture(texture1, st);
    } else {
        sampled = texture(texture2, st);
    }
    bool border_s = (wrap_s & 3u) == 1u && (st.x < 0.0 || st.x >= 1.0);
    bool border_t = (wrap_t & 3u) == 1u && (st.y < 0.0 || st.y >= 1.0);
    return border_s || border_t ? unpack_color(units[unit].y) : sampled;
}

precise float lookup(uint table, uint entry, float delta) {
    vec2 value = tables[table * 256u + entry];
    return value.x + value.y * delta;
}

// a procedural texture map read at a coordinate from 0 to 1
precise float proctex_lookup(uint map, float coordinate) {
    float at = coordinate * 128.0;
    uint entry = min(uint(max(at, 0.0)), 127u);
    vec2 value = tables[PROCTEX_MAPS + map * 128u + entry];
    return value.x + (at - float(entry)) * value.y;
}

vec4 proctex_color(uint entry, uint base) {
    return vec4(tables[base + entry * 2u], tables[base + entry * 2u + 1u]);
}

// a pseudo-random value from -1 to 1 for a point of the noise's grid
float proctex_random(uint x, uint y) {
    const uint rows[16] = uint[16](0u, 4u, 10u, 8u, 4u, 9u, 7u, 12u, 5u, 15u, 13u, 14u, 11u, 15u, 2u, 11u);
    const uint mixes[16] = uint[16](10u, 2u, 15u, 8u, 0u, 7u, 4u, 5u, 5u, 13u, 2u, 6u, 13u, 9u, 3u, 14u);
    uint u = (((x % 9u + 2u) * 3u) & 0xFu) ^ rows[(x / 9u) & 0xFu];
    uint v = (((y % 9u + 2u) * 3u) & 0xFu) ^ rows[(y / 9u) & 0xFu];
    if ((u & 3u) == 1u) {
        v += 4u;
    }
    v ^= (u & 1u) * 6u;
    v += 10u + u;
    v &= 0xFu;
    v ^= mixes[u];
    return -1.0 + float(v) * 2.0 / 15.0;
}

float proctex_shift(float other, uint mode, uint clamping) {
    float amount = clamping == 3u ? 1.0 : 0.5;
    int o = int(other);
    if (mode == 1u) {
        return amount * float((o / 2) % 2);
    } else if (mode == 2u) {
        return amount * float(((o + 1) / 2) % 2);
    }
    return 0.0;
}

precise float proctex_clamp(float c, uint mode) {
    switch (mode) {
        case 0u: return c > 1.0 ? 0.0 : c;
        case 1u: return min(c, 1.0);
        case 2u: return c - floor(c);
        case 3u: {
            int whole = int(c);
            float part = c - float(whole);
            return (whole % 2) == 0 ? part : 1.0 - part;
        }
        case 4u: return c <= 0.5 ? 0.0 : 1.0;
        default: return clamp(c, 0.0, 1.0);
    }
}

precise float proctex_combine(float u, float v, uint function) {
    float len = sqrt(u * u + v * v);
    switch (function) {
        case 0u: return u;
        case 1u: return u * u;
        case 2u: return v;
        case 3u: return v * v;
        case 4u: return (u + v) * 0.5;
        case 5u: return (u * u + v * v) * 0.5;
        case 6u: return min(len, 1.0);
        case 7u: return min(u, v);
        case 8u: return max(u, v);
        case 9u: return min(((u + v) * 0.5 + len) * 0.5, 1.0);
        default: return 0.0;
    }
}

// texture 3, made up from its coordinates, as the software rasterizer has
// it. precise as the combiners are, as is lighting
precise vec4 procedural(vec2 uv) {
    uint config = proctex[0].x;
    uvec2 clamps = uvec2(config & 7u, (config >> 3) & 7u);
    float u = abs(uv.x);
    float v = abs(uv.y);
    vec2 shifts = vec2(proctex_shift(v, (config >> 16) & 3u, clamps.x), proctex_shift(u, (config >> 18) & 3u, clamps.y));
    if ((config & (1u << 15)) != 0u) {
        uint noise_u = proctex[0].y;
        uint noise_v = proctex[0].z;
        vec2 frequency = unpackHalf2x16(proctex[0].w);
        float x = 9.0 * frequency.x * abs(u + float(noise_u >> 16) / 4096.0);
        float y = 9.0 * frequency.y * abs(v + float(noise_v >> 16) / 4096.0);
        uint xi = uint(x);
        uint yi = uint(y);
        float xf = x - float(xi);
        float yf = y - float(yi);
        float g0 = proctex_random(xi, yi) * (xf + yf);
        float g1 = proctex_random(xi + 1u, yi) * (xf + yf - 1.0);
        float g2 = proctex_random(xi, yi + 1u) * (xf + yf - 1.0);
        float g3 = proctex_random(xi + 1u, yi + 1u) * (xf + yf - 2.0);
        float s = proctex_lookup(0u, xf);
        float t = proctex_lookup(0u, yf);
        float noise = mix(mix(g0, g1, s), mix(g2, g3, s), t);
        u = abs(u + noise * float(int(noise_u << 16) >> 16) / 4095.0);
        v = abs(v + noise * float(int(noise_v << 16) >> 16) / 4095.0);
    }
    u = proctex_clamp(u + shifts.x, clamps.x);
    v = proctex_clamp(v + shifts.y, clamps.y);

    float coordinate = proctex_lookup(1u, proctex_combine(u, v, (config >> 6) & 0xFu));
    uint lut = proctex[1].x;
    float width = float((lut >> 11) & 0xFFu);
    float at = float(proctex[1].y & 0xFFu) + coordinate * max(width - 1.0, 0.0);
    uint filtering = lut & 7u;
    vec4 color;
    if (filtering == 1u || filtering == 3u || filtering == 5u) {
        uint entry = min(uint(max(at, 0.0)), 255u);
        color = proctex_color(entry, PROCTEX_COLORS) + (at - float(entry)) * proctex_color(entry, PROCTEX_STEPS);
    } else {
        color = proctex_color(min(uint(max(round(at), 0.0)), 255u), PROCTEX_COLORS);
    }
    color = clamp(color / 255.0, 0.0, 1.0);
    // alpha of its own skips the color table, the map gives it
    if ((config & (1u << 14)) != 0u) {
        color.a = clamp(proctex_lookup(2u, proctex_combine(u, v, (config >> 10) & 0xFu)), 0.0, 1.0);
    }
    return color;
}

precise vec3 rotate(vec4 q, vec3 v) {
    vec3 inner = cross(q.xyz, v);
    return v + 2.0 * cross(q.xyz, inner + v * q.w);
}

precise float quantize(float c) {
    return floor(clamp(c, 0.0, 1.0) * 255.0) / 255.0;
}

// the lighting's shape from the pipeline's constants when it has them,
// else from the uniforms
// a function rather than a constant of the two, which drivers fold the same
bool light_constant() {
    return DYNAMIC == 0u && (LIGHT_SHAPE & 1u) != 0u;
}
#define LIGHT_CONSTANT light_constant()
bool table_read(uint i) {
    return LIGHT_CONSTANT ? ((LIGHT_SHAPE >> (5u + i)) & 1u) != 0u : lookups[i].x != 0u;
}
uint table_input(uint i) {
    return LIGHT_CONSTANT ? (LIGHT_INPUTS >> (3u * i)) & 7u : lookups[i].y;
}
bool table_absolute(uint i) {
    return LIGHT_CONSTANT ? ((LIGHT_SHAPE >> (12u + i)) & 1u) != 0u : lookups[i].z != 0u;
}
bool light_bit(uint bit, uint dynamic_value) {
    return LIGHT_CONSTANT ? ((LIGHT_SHAPE >> bit) & 1u) != 0u : dynamic_value != 0u;
}

// one lighting table's value for a light, 1 for a table not read
float table_value(
    uint i, uint flags, uint number, uint config, bool two_sided,
    vec3 normal, vec3 half_unit, vec3 norm_view, vec3 light_vector, vec3 spot_direction, vec3 tangent
) {
    if (!table_read(i) || (i == 6u && (flags & 32u) == 0u)) {
        return 1.0;
    }
    float result = 0.0;
    switch (table_input(i)) {
        case 0u: result = dot(normal, half_unit); break;
        case 1u: result = dot(norm_view, half_unit); break;
        case 2u: result = dot(normal, norm_view); break;
        case 3u: result = dot(light_vector, normal); break;
        case 4u: result = dot(light_vector, spot_direction); break;
        case 5u:
            if (config == 8u) {
                float along = dot(normal, half_unit);
                result = dot(half_unit - normal * along, tangent);
            }
            break;
        default: break;
    }
    uint entry;
    float delta;
    if (table_absolute(i)) {
        result = two_sided ? abs(result) : max(result, 0.0);
        float e = clamp(floor(result * 256.0), 0.0, 255.0);
        entry = uint(e);
        delta = result * 256.0 - e;
    } else {
        // the signed index wraps into the upper half of the table
        float e = clamp(floor(result * 128.0), -128.0, 127.0);
        entry = uint(int(e)) & 0xFFu;
        delta = result * 128.0 - e;
    }
    uint table = i == 0u ? DISTRIBUTION0
        : i == 1u ? DISTRIBUTION1
        : i == 2u ? FRESNEL
        : i == 3u ? REFLECT_RED
        : i == 4u ? REFLECT_GREEN
        : i == 5u ? REFLECT_BLUE
        : SPOTLIGHT + number;
    return uintBitsToFloat(lookups[i].w) * lookup(table, entry, delta);
}

// what fragment lighting leaves in the primary and secondary colors
void shade(vec4 textures[4], out vec4 diffuse_out, out vec4 specular_out) {
    uint config = LIGHT_CONSTANT ? (LIGHT_SHAPE >> 19) & 0xFu : light_config.x;
    float length_q = length(in_quaternion);
    vec4 q = length_q > 0.0 ? in_quaternion / length_q : vec4(0.0, 0.0, 0.0, 1.0);

    uint shadow_word = light_config.w;
    vec4 shadow = vec4(1.0);
    bool shadow_on = light_bit(27u, shadow_word & 1u);
    if (shadow_on) {
        shadow = textures[(shadow_word >> 4) & 3u];
        if ((shadow_word & 0x100u) != 0u) {
            shadow = vec4(1.0) - shadow;
        }
    }

    vec3 surface_normal = vec3(0.0, 0.0, 1.0);
    vec3 surface_tangent = vec3(1.0, 0.0, 0.0);
    uint bump = light_config.z;
    uint bump_mode = LIGHT_CONSTANT ? (LIGHT_SHAPE >> 25) & 3u : bump & 3u;
    if (bump_mode == 1u) {
        surface_normal = textures[(bump >> 4) & 3u].xyz * 2.0 - 1.0;
        if ((bump & 0x100u) != 0u) {
            surface_normal.z = sqrt(max(1.0 - dot(surface_normal.xy, surface_normal.xy), 0.0));
        }
    } else if (bump_mode == 2u) {
        surface_tangent = textures[(bump >> 4) & 3u].xyz * 2.0 - 1.0;
    }
    vec3 normal = rotate(q, surface_normal);
    vec3 tangent = config == 8u ? rotate(q, surface_tangent) : surface_tangent;
    bool needs_half = light_bit(23u, light_flags.w & 1u);
    bool needs_view = light_bit(24u, light_flags.w & 2u);
    bool fresnel_primary = light_bit(28u, light_flags.x);
    bool fresnel_secondary = light_bit(29u, light_flags.y);
    bool clamp_highlights = light_bit(30u, light_flags.z);
    vec3 view = in_view;
    vec3 norm_view = needs_view ? normalize(view) : vec3(0.0);

    precise vec4 diffuse_sum = vec4(0.0, 0.0, 0.0, 1.0);
    precise vec4 specular_sum = vec4(0.0, 0.0, 0.0, 1.0);
    uint count = LIGHT_CONSTANT ? (LIGHT_SHAPE >> 1) & 0xFu : light_config.y;
    for (uint slot = 0u; slot < count; slot++) {
        Light light = lights[slot];
        uint flags = light.flags.x;
        uint number = light.flags.y;
        bool two_sided = (flags & 2u) != 0u;
        vec3 light_vector = (flags & 1u) != 0u ? light.direction.xyz : normalize(light.position.xyz + view);
        vec3 half_vector = vec3(0.0);
        vec3 half_unit = vec3(0.0);
        if (needs_half) {
            half_vector = norm_view + light_vector;
            half_unit = normalize(half_vector);
        }

        float distance = 1.0;
        if ((flags & 16u) != 0u) {
            vec3 offset = -view - light.position.xyz;
            float place = clamp(light.distance.y * length(offset) + light.distance.x, 0.0, 1.0);
            float entry = clamp(floor(place * 256.0), 0.0, 255.0);
            distance = lookup(DISTANCE + number, uint(entry), place * 256.0 - entry);
        }

        // each table by its own number, so a pipeline with the lighting's
        // constants drops the ones it does not read, and no array of the
        // values is indexed as the loop goes, which put it in memory
        float values[7];
        values[0] = table_value(0u, flags, number, config, two_sided, normal, half_unit, norm_view, light_vector, light.spot.xyz, tangent);
        values[1] = table_value(1u, flags, number, config, two_sided, normal, half_unit, norm_view, light_vector, light.spot.xyz, tangent);
        values[2] = table_value(2u, flags, number, config, two_sided, normal, half_unit, norm_view, light_vector, light.spot.xyz, tangent);
        values[3] = table_value(3u, flags, number, config, two_sided, normal, half_unit, norm_view, light_vector, light.spot.xyz, tangent);
        values[4] = table_value(4u, flags, number, config, two_sided, normal, half_unit, norm_view, light_vector, light.spot.xyz, tangent);
        values[5] = table_value(5u, flags, number, config, two_sided, normal, half_unit, norm_view, light_vector, light.spot.xyz, tangent);
        values[6] = table_value(6u, flags, number, config, two_sided, normal, half_unit, norm_view, light_vector, light.spot.xyz, tangent);

        float spot = values[6];
        float red = values[3];
        vec3 reflect_color = vec3(red, table_read(4u) ? values[4] : red, table_read(5u) ? values[5] : red);
        vec3 specular0 = light.specular0.rgb * values[0];
        vec3 specular1 = values[1] * reflect_color * light.specular1.rgb;

        // only the last light applies fresnel
        if (slot == count - 1u && table_read(2u)) {
            if (fresnel_primary) {
                diffuse_sum.a = values[2];
            }
            if (fresnel_secondary) {
                specular_sum.a = values[2];
            }
        }

        float facing = dot(light_vector, normal);
        facing = two_sided ? abs(facing) : max(facing, 0.0);
        float highlights = clamp_highlights && facing == 0.0 ? 0.0 : 1.0;
        if ((flags & 12u) != 0u) {
            float length2 = dot(half_vector, half_vector);
            float factor = length2 == 0.0 ? 0.0 : min(facing / length2, 1.0);
            if ((flags & 4u) != 0u) {
                specular0 *= factor;
            }
            if ((flags & 8u) != 0u) {
                specular1 *= factor;
            }
        }

        bool shadowed = (flags & 64u) != 0u && shadow_on;
        vec3 shadow_primary = shadowed && (shadow_word & 0x200u) != 0u ? shadow.rgb : vec3(1.0);
        vec3 shadow_secondary = shadowed && (shadow_word & 0x400u) != 0u ? shadow.rgb : vec3(1.0);
        vec3 diffuse = (light.diffuse.rgb * facing + light.ambient.rgb) * distance * spot;
        vec3 specular = (specular0 + specular1) * highlights * distance * spot;
        diffuse_sum.rgb += diffuse * shadow_primary;
        specular_sum.rgb += specular * shadow_secondary;
    }

    if (shadow_on && (shadow_word & 0x800u) != 0u) {
        if (fresnel_primary) {
            diffuse_sum.a *= shadow.a;
        }
        if (fresnel_secondary) {
            specular_sum.a *= shadow.a;
        }
    }
    diffuse_sum.rgb += global_ambient.rgb;
    diffuse_out = vec4(quantize(diffuse_sum.r), quantize(diffuse_sum.g), quantize(diffuse_sum.b), quantize(diffuse_sum.a));
    specular_out = vec4(quantize(specular_sum.r), quantize(specular_sum.g), quantize(specular_sum.b), quantize(specular_sum.a));
}

precise vec3 color_operand(vec4 s, uint operand) {
    switch (operand) {
        case 0x1u: return vec3(1.0) - s.rgb;
        case 0x2u: return vec3(s.a);
        case 0x3u: return vec3(1.0 - s.a);
        case 0x4u: return vec3(s.r);
        case 0x5u: return vec3(1.0 - s.r);
        case 0x8u: return vec3(s.g);
        case 0x9u: return vec3(1.0 - s.g);
        case 0xCu: return vec3(s.b);
        case 0xDu: return vec3(1.0 - s.b);
        default: return s.rgb;
    }
}

precise float alpha_operand(vec4 s, uint operand) {
    switch (operand) {
        case 0x0u: return s.a;
        case 0x1u: return 1.0 - s.a;
        case 0x2u: return s.r;
        case 0x3u: return 1.0 - s.r;
        case 0x4u: return s.g;
        case 0x5u: return 1.0 - s.g;
        case 0x6u: return s.b;
        default: return 1.0 - s.b;
    }
}

// the operations' results are precise, so the driver fuses no multiply
// into an add, which it would do one way where it knows the operation and
// another where the generic shader does not, rounding differently
vec3 combine_rgb(uint op, vec3 a, vec3 b, vec3 c) {
    precise vec3 result;
    switch (op) {
        case 0u: result = a; break;
        case 1u: result = a * b; break;
        case 2u: result = min(a + b, vec3(1.0)); break;
        case 3u: result = clamp(a + b - 0.5, 0.0, 1.0); break;
        case 4u: result = a * c + b * (vec3(1.0) - c); break;
        case 5u: result = max(a - b, vec3(0.0)); break;
        case 6u:
        case 7u: {
            // both inputs are signed values packed into 0..1
            float d = clamp(dot(a * 2.0 - 1.0, b * 2.0 - 1.0), 0.0, 1.0);
            result = vec3(d);
            break;
        }
        case 8u: result = min(a * b + c, vec3(1.0)); break;
        default: result = min(a + b, vec3(1.0)) * c; break;
    }
    return result;
}

float combine_alpha(uint op, float a, float b, float c) {
    precise float result;
    switch (op) {
        case 0u: result = a; break;
        case 1u: result = a * b; break;
        case 2u: result = min(a + b, 1.0); break;
        case 3u: result = clamp(a + b - 0.5, 0.0, 1.0); break;
        case 4u: result = a * c + b * (1.0 - c); break;
        case 5u: result = max(a - b, 0.0); break;
        case 6u:
        case 7u: result = a; break;
        case 8u: result = min(a * b + c, 1.0); break;
        default: result = min(a + b, 1.0) * c; break;
    }
    return result;
}

uint operation(uint raw) {
    uint op = raw & 0xFu;
    return op > 9u ? 9u : op;
}

float scale_factor(uint raw) {
    uint s = raw & 3u;
    return s == 1u ? 2.0 : s == 2u ? 4.0 : 1.0;
}

bool compare(uint function, float value, float reference) {
    switch (function) {
        case 0u: return false;
        case 1u: return true;
        case 2u: return value == reference;
        case 3u: return value != reference;
        case 4u: return value < reference;
        case 5u: return value <= reference;
        case 6u: return value > reference;
        default: return value >= reference;
    }
}

// a source's value for a combiner stage
vec4 source_value(uint s, vec4 primary, vec4 fragment_primary, vec4 fragment_secondary, vec4 textures[4], vec4 previous, vec4 held, vec4 constant) {
    switch (s) {
        case 0x0u: return primary;
        case 0x1u: return fragment_primary;
        case 0x2u: return fragment_secondary;
        case 0x3u: return textures[0];
        case 0x4u: return textures[1];
        case 0x5u: return textures[2];
        case 0x6u: return textures[3];
        case 0xDu: return held;
        case 0xEu: return constant;
        default: return previous;
    }
}

// one combiner stage, its registers and the buffer update register
// constant in each pipeline but the generic one
void combine_stage(
    uint stage, uvec4 registers, uint update,
    vec4 primary, vec4 fragment_primary, vec4 fragment_secondary, vec4 textures[4],
    inout vec4 previous, inout vec4 held, inout vec4 next_buffer
) {
    uint source = registers.x;
    uint operand = registers.y;
    uint combiner = registers.z;
    uint scale = registers.w;
    // a stage handing the previous color on as it is changes nothing, as
    // the color is between 0 and 1 already. titles leave most stages so,
    // and the generic shader, which cannot drop them as it compiles, skips
    // them as it runs
    bool passes = (source & 0x000F000Fu) == 0x000F000Fu && (operand & 0x700Fu) == 0u
        && (combiner & 0x000F000Fu) == 0u && scale == 0u;
    if (!passes) {
        vec4 constant = unpack_color(tev[stage * 2u].w);
        vec4 rgb_in[3];
        vec4 alpha_in[3];
        for (uint i = 0u; i < 3u; i++) {
            rgb_in[i] = source_value((source >> (i * 4u)) & 0xFu, primary, fragment_primary, fragment_secondary, textures, previous, held, constant);
            alpha_in[i] = source_value((source >> (16u + i * 4u)) & 0xFu, primary, fragment_primary, fragment_secondary, textures, previous, held, constant);
        }
        uint color_op = operation(combiner);
        uint alpha_op = operation(combiner >> 16);
        vec3 rgb = combine_rgb(
            color_op,
            color_operand(rgb_in[0], operand & 0xFu),
            color_operand(rgb_in[1], (operand >> 4) & 0xFu),
            color_operand(rgb_in[2], (operand >> 8) & 0xFu)
        );
        float alpha = color_op == 7u
            ? rgb.r
            : combine_alpha(
                alpha_op,
                alpha_operand(alpha_in[0], (operand >> 12) & 0x7u),
                alpha_operand(alpha_in[1], (operand >> 16) & 0x7u),
                alpha_operand(alpha_in[2], (operand >> 20) & 0x7u)
            );
        precise vec4 scaled = clamp(vec4(rgb * scale_factor(scale), alpha * scale_factor(scale >> 16)), 0.0, 1.0);
        previous = scaled;
    }

    held = next_buffer;
    if (stage < 4u) {
        if ((update & (0x100u << stage)) != 0u) {
            next_buffer.rgb = previous.rgb;
        }
        if ((update & (0x1000u << stage)) != 0u) {
            next_buffer.a = previous.a;
        }
    }
}

// what the GPU shaded maps z/w itself, which the clipper got exactly.
// precise as the combiners are. for a w-buffer whose depth the rasterizer
// handles, fog still takes the PICA's linear w-depth here
float fragment_depth() {
    uint depth_mode = DYNAMIC != 0u ? flags.x : DEPTH_MODE;
#ifndef WRITES_DEPTH
    if ((depth_mode & 1u) == 0u) {
        return gl_FragCoord.z;
    }
#endif
    precise float depth = in_depth;
    if ((depth_mode & 2u) != 0u) {
        depth = -gl_FragCoord.z * uintBitsToFloat(flags.z) + uintBitsToFloat(flags.w);
    }
    if ((depth_mode & 1u) != 0u) {
        depth /= gl_FragCoord.w;
    }
    return clamp(depth, 0.0, 1.0);
}

// --- Real-Time PBR + POM + Companion CHORD Material Shading ---
// Active ONLY on genuine 3D perspective geometry (`(pbr_flags.x & 1u) != 0u`).
// Zero overhead and byte-identical PICA200 output when disabled or on 2D UI/HUD.

const float PBR_PI = 3.14159265359;

vec3 pbr_srgb_to_lin(vec3 c) {
    return pow(max(c, vec3(0.0)), vec3(2.2));
}

vec3 pbr_lin_to_srgb(vec3 c) {
    return pow(clamp(c, vec3(0.0), vec3(1.0)), vec3(1.0 / 2.2));
}

float pbr_luma(vec3 c) {
    return dot(c, vec3(0.2126, 0.7152, 0.0722));
}

// Reconstruct exact view-space position P_v and unit view vector V (surface -> camera)
// in KIU's view coordinate frame for BOTH lit actors (using PICA `in_view`) and unlit
// static architecture (inverting 3DS 90-degree-rotated perspective from `gl_FragCoord`).
void pbr_reconstruct_view(out vec3 p_view, out vec3 v_dir) {
    float view_len2 = dot(in_view, in_view);
    if (LIGHTING != 0u && view_len2 > 1e-6) {
        p_view = -in_view;
        v_dir = in_view * inversesqrt(view_len2);
        return;
    }
    float vp_w = max(float(pbr_flags.w >> 16u), 1.0);
    float vp_h = max(float(pbr_flags.w & 0xFFFFu), 1.0);
    float ndc_x = (gl_FragCoord.x / vp_w) * 2.0 - 1.0;
    float ndc_y = (gl_FragCoord.y / vp_h) * 2.0 - 1.0;
    float z_eye = 1.0 / max(abs(gl_FragCoord.w), 1e-5);
    float top_aspect = max(pbr_light.w, 1.0);
    const float tan_half_vfov = 0.44;
    p_view = vec3(
        -ndc_y * (tan_half_vfov * top_aspect) * z_eye,
        ndc_x * tan_half_vfov * z_eye,
        -z_eye
    );
    v_dir = normalize(-p_view);
}

// Reconstruct geometric surface normal N_geom (facing camera) and Christian Schuler
// cotangent TBN frame aligned to OpenGL/glTF/Ubisoft-CHORD tangent space:
//   +X (T) = right in PNG (+uv.x), +Y (B) = up in PNG (+uv.y), +Z (N) = outward normal.
bool pbr_build_tbn(vec3 p_view, vec3 v_dir, vec2 uv_up, out mat3 tbn, out vec3 n_geom) {
    vec3 dp1 = dFdx(p_view);
    vec3 dp2 = dFdy(p_view);
    vec2 duv1 = dFdx(uv_up);
    vec2 duv2 = dFdy(uv_up);

    float q_len2 = dot(in_quaternion, in_quaternion);
    if (LIGHTING != 0u && q_len2 > 1e-6) {
        vec4 q = in_quaternion * inversesqrt(q_len2);
        n_geom = normalize(rotate(q, vec3(0.0, 0.0, 1.0)));
    } else {
        vec3 face_n = cross(dp1, dp2);
        float fn_len2 = dot(face_n, face_n);
        n_geom = fn_len2 > 1e-12 ? (face_n * inversesqrt(fn_len2)) : v_dir;
    }
    if (dot(n_geom, v_dir) < 0.0) {
        n_geom = -n_geom;
    }

    vec3 dp2perp = cross(dp2, n_geom);
    vec3 dp1perp = cross(n_geom, dp1);
    vec3 t = dp2perp * duv1.x + dp1perp * duv2.x;
    vec3 b = dp2perp * duv1.y + dp1perp * duv2.y;
    float invmax_sq = max(dot(t, t), dot(b, b));
    if (invmax_sq <= 1e-12) {
        tbn = mat3(vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), n_geom);
        return false;
    }
    float invmax = inversesqrt(invmax_sq);
    tbn = mat3(t * invmax, b * invmax, n_geom);
    return true;
}

float pbr_sample_height(vec2 uv_up, bool has_orm) {
    vec2 st = vec2(uv_up.x, units[0].z != 0u ? uv_up.y : 1.0 - uv_up.y);
    if (has_orm) {
        return textureLod(pbr_orm_tex, st, 0.0).a;
    }
    // Procedural height proxy from diffuse texture luminance (gentle bevels on stone/brick/carving)
    return pbr_luma(textureLod(texture0, st, 0.0).rgb);
}

// 8-step Parallax Occlusion Mapping (POM) with smooth linear intersection refinement.
// Adds genuine 3D surface relief and self-occlusion to flat walls/floors without moving vertices!
vec2 pbr_parallax_uv(vec2 uv_up, vec3 v_dir, mat3 tbn, vec3 n_geom, bool has_orm, out float out_height) {
    float pom_strength = pbr_params.z;
    if (pom_strength <= 0.005) {
        out_height = 0.5;
        return uv_up;
    }
    float ndotv = dot(n_geom, v_dir);
    float angle_fade = smoothstep(0.14, 0.44, ndotv);
    if (angle_fade <= 0.005) {
        out_height = 0.5;
        return uv_up;
    }
    // Fade POM smoothly at extreme grazing/far mip distances so thin textures never alias
    float uv_foot = max(length(dFdx(uv_up)), length(dFdy(uv_up)));
    float dist_fade = 1.0 - smoothstep(0.018, 0.068, uv_foot);
    if (dist_fade <= 0.005) {
        out_height = 0.5;
        return uv_up;
    }

    vec3 v_ts = vec3(dot(v_dir, tbn[0]), dot(v_dir, tbn[1]), max(ndotv, 0.24));
    // Real CHORD height maps carry clean architectural depth; procedural height stays conservative
    float depth_scale = (has_orm ? 0.052 : 0.024) * pom_strength * angle_fade * dist_fade;
    // Clamp tangent step so oblique surfaces never shear across texture atlas tiles
    vec2 p_vec = (v_ts.xy / max(v_ts.z, 0.34)) * depth_scale;
    float p_len = length(p_vec);
    float max_shift = has_orm ? 0.036 : 0.018;
    if (p_len > max_shift) {
        p_vec *= (max_shift / p_len);
    }

    const int NUM_LAYERS = 8;
    float layer_depth = 1.0 / float(NUM_LAYERS);
    vec2 delta_uv = p_vec / float(NUM_LAYERS);

    // Center displacement around height = 0.5 so raised bricks protrude and recessed grout sinks
    vec2 cur_uv = uv_up + p_vec * 0.5;
    float cur_layer = 0.0;
    float cur_depth = 1.0 - pbr_sample_height(cur_uv, has_orm);
    vec2 prev_uv = cur_uv;
    float prev_depth = cur_depth;

    for (int i = 0; i < NUM_LAYERS; ++i) {
        if (cur_layer >= cur_depth) {
            break;
        }
        prev_uv = cur_uv;
        prev_depth = cur_depth;
        cur_uv -= delta_uv;
        cur_depth = 1.0 - pbr_sample_height(cur_uv, has_orm);
        cur_layer += layer_depth;
    }

    float after_d = cur_depth - cur_layer;
    float before_d = prev_depth - (cur_layer - layer_depth);
    float weight = clamp((-after_d) / max(before_d - after_d, 1e-4), 0.0, 1.0);
    vec2 final_uv = mix(cur_uv, prev_uv, weight);
    out_height = clamp(1.0 - mix(cur_depth, prev_depth, weight), 0.0, 1.0);
    return final_uv;
}

// 4-step Tangent-Space POM Self-Shadowing: raised stone bricks, wooden beams & carvings
// cast real crisp micro-shadows into adjacent mortar joints and recessed cavities!
float pbr_pom_self_shadow(vec2 uv_up, float h0, vec3 l_dir, mat3 tbn, vec3 n_geom, bool has_orm) {
    float pom_strength = pbr_params.z;
    if (pom_strength <= 0.05) {
        return 1.0;
    }
    float ndotl = dot(n_geom, l_dir);
    if (ndotl <= 0.06) {
        return 1.0;
    }
    float uv_foot = max(length(dFdx(uv_up)), length(dFdy(uv_up)));
    float dist_fade = 1.0 - smoothstep(0.016, 0.060, uv_foot);
    if (dist_fade <= 0.01) {
        return 1.0;
    }
    vec3 l_ts = vec3(dot(l_dir, tbn[0]), dot(l_dir, tbn[1]), max(ndotl, 0.28));
    float scale = (has_orm ? 0.032 : 0.016) * clamp(pom_strength, 0.0, 1.4);
    vec2 step_uv = (l_ts.xy / max(l_ts.z, 0.38)) * (scale * 0.25);
    float max_step = has_orm ? 0.008 : 0.004;
    float slen = length(step_uv);
    if (slen > max_step) {
        step_uv *= (max_step / slen);
    }

    float occ = 0.0;
    vec2 sample_uv = uv_up;
    float h_ray = h0;
    float dh_ray = (1.0 - h0) * 0.24 + 0.06;
    for (int i = 1; i <= 4; ++i) {
        sample_uv += step_uv;
        h_ray += dh_ray;
        float h_s = pbr_sample_height(sample_uv, has_orm);
        float diff = h_s - h_ray;
        if (diff > 0.0) {
            occ = max(occ, diff * (1.25 - 0.18 * float(i)));
        }
    }
    float shadow_amt = clamp(occ * (has_orm ? 2.1 : 1.55), 0.0, 0.52) * dist_fade;
    return 1.0 - shadow_amt;
}

// Cook-Torrance GGX normal distribution + Smith geometry + Schlick Fresnel
float pbr_ggx_d(float ndoth, float rough) {
    float a = rough * rough;
    float a2 = a * a;
    float d = ndoth * ndoth * (a2 - 1.0) + 1.0;
    return a2 / max(PBR_PI * d * d, 1e-5);
}

float pbr_smith_g(float ndotv, float ndotl, float rough) {
    float r = rough + 1.0;
    float k = (r * r) * 0.125;
    float gv = ndotv / max(ndotv * (1.0 - k) + k, 1e-4);
    float gl = ndotl / max(ndotl * (1.0 - k) + k, 1e-4);
    return gv * gl;
}

vec3 pbr_fresnel_schlick(float cos_theta, vec3 f0) {
    float m = clamp(1.0 - cos_theta, 0.0, 1.0);
    float m2 = m * m;
    return f0 + (1.0 - f0) * (m2 * m2 * m);
}

vec3 pbr_fresnel_roughness(float cos_theta, vec3 f0, float rough) {
    float m = clamp(1.0 - cos_theta, 0.0, 1.0);
    float m2 = m * m;
    return f0 + (max(vec3(1.0 - rough), f0) - f0) * (m2 * m2 * m);
}

// Rich procedural HDR Environment Map (IBL) with crisp sky/cathedral reflection lobes
// so metallic weapons, brass doors, marble floors & glass windows visibly reflect light as you move!
vec3 pbr_eval_env(vec3 refl, vec3 l_dir, vec3 key_col, float roughness, bool is_indoor) {
    float y = refl.y;
    float horizon = exp(-abs(y) * mix(5.5, 2.2, roughness));
    if (is_indoor) {
        // Vaulted hall / temple / castle: deep slate floor, warm torch horizon, cool skylight windows
        vec3 floor_col = vec3(0.14, 0.12, 0.20);
        vec3 ceil_col = vec3(0.30, 0.26, 0.52);
        vec3 env = mix(floor_col, ceil_col, smoothstep(-0.35, 0.65, y));
        env += vec3(0.55, 0.42, 0.72) * (horizon * 0.48);
        // Two crisp overhead hall light / stained-glass window reflection lobes
        vec3 win1 = normalize(vec3(0.45, 0.78, 0.42));
        vec3 win2 = normalize(vec3(-0.52, 0.72, 0.45));
        float sharp = mix(24.0, 3.5, roughness);
        float w1 = pow(max(dot(refl, win1), 0.0), sharp);
        float w2 = pow(max(dot(refl, win2), 0.0), sharp);
        env += vec3(1.15, 0.96, 1.30) * (w1 * 0.72) + vec3(1.05, 0.88, 0.72) * (w2 * 0.55);
        float refl_key = pow(max(dot(refl, l_dir), 0.0), mix(36.0, 4.0, roughness));
        env += key_col * (refl_key * 0.95);
        return env;
    } else {
        // Outdoor Mediterranean sky: azure zenith, glowing golden horizon, blazing sun disk, warm bounce
        vec3 ground_col = vec3(0.32, 0.27, 0.20);
        vec3 zenith_col = vec3(0.36, 0.64, 1.05);
        vec3 hor_col = vec3(0.95, 0.92, 0.82);
        vec3 env = mix(ground_col, zenith_col, smoothstep(-0.22, 0.55, y));
        env = mix(env, hor_col, horizon * (0.58 - 0.25 * roughness));
        float sun_sharp = mix(48.0, 4.0, roughness);
        float sun_lobe = pow(max(dot(refl, l_dir), 0.0), sun_sharp);
        env += key_col * (sun_lobe * 1.45);
        return env;
    }
}

// Applies physical PBR 2.0 shading (Sculpted CHORD/2-Octave Normals, POM Self-Shadowing,
// 3D Macro Relighting, High-Contrast GGX Specular/Metallic, Clearcoat Marble/Glass Sheen,
// Multi-Lobe HDR IBL, and companion `_emi` glow) in linear light.
vec3 pbr_shade_surface(
    vec3 base_srgb,
    vec3 tex0_srgb,
    vec2 uv_up,
    float pom_h0,
    float dist_fade,
    vec3 p_view,
    vec3 v_dir,
    mat3 tbn,
    vec3 n_geom,
    bool tbn_valid
) {
    uint pflags = pbr_flags.x;
    bool has_nrm = (pflags & 2u) != 0u;
    bool has_orm = (pflags & 4u) != 0u;
    bool has_emi = (pflags & 8u) != 0u;
    bool is_lit = (pflags & 16u) != 0u;
    bool is_indoor = (pflags & 32u) != 0u;
    bool is_blended = (pflags & 64u) != 0u;
    bool is_hd = (pflags & 128u) != 0u;

    float strength = clamp(pbr_params.x, 0.0, 1.5) * dist_fade;
    float bump_str = clamp(pbr_params.y, 0.0, 1.5) * dist_fade;
    vec2 st = vec2(uv_up.x, units[0].z != 0u ? uv_up.y : 1.0 - uv_up.y);

    // Classify organic anime skin & foliage BEFORE normal/cavity perturbation so
    // character skin and painted cloth NEVER get carved into ugly dark streaks/black lines!
    vec3 col_lin = pbr_srgb_to_lin(base_srgb);
    vec3 tex_lin = pbr_srgb_to_lin(tex0_srgb);
    float base_luma = pbr_luma(col_lin);

    float mx = max(max(tex0_srgb.r, tex0_srgb.g), tex0_srgb.b);
    float mn = min(min(tex0_srgb.r, tex0_srgb.g), tex0_srgb.b);
    float sat = (mx > 1e-4) ? ((mx - mn) / mx) : 0.0;
    float tl = pbr_luma(tex0_srgb);
    bool warm_skin = (tex0_srgb.r > tex0_srgb.g * 1.06)
        && (tex0_srgb.g > tex0_srgb.b * 1.05)
        && (sat > 0.12 && sat < 0.60)
        && (tl > 0.30 && tl < 0.90);
    bool green_foliage = (tex0_srgb.g > tex0_srgb.r * 1.10) && (tex0_srgb.g > tex0_srgb.b * 1.10);

    // 1. Surface Normal (Amplified Ubisoft CHORD `_nrm.png` OR 2-octave Sobel on static architecture).
    // IMPORTANT: Never run procedural Sobel bump or dark cavity carving on lit 3D anime characters
    // (`is_lit && !has_nrm`, e.g., Pit's skin, face, tunic, hair) because raw 3DS UV atlases carry
    // hand-painted gradients & ETC1 blocks that Sobel/cavity turn into vertical black lines!
    // Pit uses a shared first layer. Derive soft material masks from the
    // combined colour, not the tiny first layer or a screen-space pattern.
    bool pit = (pflags & 256u) != 0u;
    float cloth = 0.0, leather = 0.0, trim = 0.0;
    vec2 threadSlope = vec2(0.0);
    if (pit) {
        float hi = max(base_srgb.r, max(base_srgb.g, base_srgb.b));
        float lo = min(base_srgb.r, min(base_srgb.g, base_srgb.b));
        float chroma = (hi-lo) / max(hi,0.01);
        float warm = smoothstep(0.04,0.18,base_srgb.r-base_srgb.b);
        float amber = smoothstep(0.065,0.20,base_srgb.g-base_srgb.b);
        trim = warm * amber * smoothstep(0.38,0.66,chroma) * smoothstep(0.38,0.68,hi);
        leather = warm * (1.0-smoothstep(0.31,0.52,hi)) * smoothstep(0.08,0.20,hi);
        cloth = (1.0-smoothstep(0.12,0.31,chroma)) * smoothstep(0.30,0.61,hi);
        warm_skin = warm > 0.35 && trim < 0.15 && leather < 0.15;
        // Object-locked diagonal threads, band limited before minification.
        vec2 uv = in_texcoords01.zw;
        if (max(length(dFdx(uv)),length(dFdy(uv))) < 0.000001) uv = uv_up;
        vec2 weave = vec2(uv.x+uv.y,uv.x-uv.y) * 58.0;
        vec2 fade = vec2(1.0)-smoothstep(vec2(0.16),vec2(0.42),fwidth(weave));
        threadSlope = sin(weave * 6.2831853) * fade * (cloth*0.062 + leather*0.031);
    }
    vec3 n_world = n_geom;
    float proc_cavity = 1.0;
    float proc_contrast = 0.0;
    if (tbn_valid && bump_str > 0.005) {
        vec3 n_ts = vec3(0.0, 0.0, 1.0);
        if (has_nrm) {
            if (!warm_skin) {
                vec3 raw_n = texture(pbr_normal_tex, st).xyz * 2.0 - 1.0;
                // Strong architectural relief (3.15x) on static world stone/brick; refined (1.35x) on lit weapons/armor
                float ch_gain = is_lit ? 1.35 : 3.15;
                float ch_lim = is_lit ? 1.10 : 1.65;
                vec2 xy = clamp(raw_n.xy * (bump_str * ch_gain), vec2(-ch_lim), vec2(ch_lim));
                n_ts = normalize(vec3(xy, max(raw_n.z, 0.28)));
            }
        } else if (!is_lit) {
            // 2-octave (fine 1-texel + medium 3-texel) central-difference normal on unlit static architecture
            vec2 tex_res = max(vec2(float(pbr_flags.y), float(pbr_flags.z)), vec2(64.0));
            vec2 step1 = max(1.0 / tex_res, vec2(length(dFdx(st)), length(dFdy(st))) * 0.65);
            step1 = min(step1, vec2(1.0 / 32.0));
            vec2 step2 = min(step1 * 2.8, vec2(1.0 / 16.0));

            float h_c = pbr_luma(tex0_srgb);
            float h_r1 = pbr_luma(texture(texture0, st + vec2(step1.x, 0.0)).rgb);
            float h_l1 = pbr_luma(texture(texture0, st - vec2(step1.x, 0.0)).rgb);
            float h_u1 = pbr_luma(texture(texture0, st - vec2(0.0, step1.y)).rgb);
            float h_d1 = pbr_luma(texture(texture0, st + vec2(0.0, step1.y)).rgb);

            float h_r2 = pbr_luma(texture(texture0, st + vec2(step2.x, 0.0)).rgb);
            float h_l2 = pbr_luma(texture(texture0, st - vec2(step2.x, 0.0)).rgb);
            float h_u2 = pbr_luma(texture(texture0, st - vec2(0.0, step2.y)).rgb);
            float h_d2 = pbr_luma(texture(texture0, st + vec2(0.0, step2.y)).rgb);

            float dh_dx = (h_r1 - h_l1) * 0.62 + (h_r2 - h_l2) * 0.38;
            float dh_dy = (h_u1 - h_d1) * 0.62 + (h_u2 - h_d2) * 0.38;
            float avg_n = 0.125 * (h_r1 + h_l1 + h_u1 + h_d1 + h_r2 + h_l2 + h_u2 + h_d2);
            proc_cavity = clamp(1.0 - max(avg_n - h_c, 0.0) * (2.25 * bump_str), 0.56, 1.0);
            proc_contrast = abs(dh_dx) + abs(dh_dy);
            float gain = (is_hd ? 4.85 : 3.65) * bump_str;
            n_ts = normalize(vec3(clamp(-dh_dx * gain, -1.5, 1.5), clamp(-dh_dy * gain, -1.5, 1.5), 1.0));
        } else {
            // Lit actor/weapon without CHORD map: keep smooth geometric normal & zero dark cavity scratches!
            proc_contrast = 0.10;
        }
        if (pit) n_ts.xy += threadSlope * bump_str;
        n_world = normalize(tbn * n_ts);
        // Prevent extreme perturbed normals from flipping behind the camera hemisphere
        if (dot(n_world, v_dir) < 0.05) {
            n_world = normalize(mix(n_geom, n_world, 0.55));
        }
    }

    // 2. Material Parameters (AO, Roughness, Metallic, Organic/Skin/Foliage Protection)
    float ao = proc_cavity;
    float roughness = 0.68;
    float metallic = 0.0;

    if (has_orm) {
        vec4 orm = texture(pbr_orm_tex, st);
        ao = is_lit
            ? pow(clamp(orm.r, 0.28, 1.0), 0.72)
            : pow(clamp(orm.r, 0.16, 1.0), 1.55);
        roughness = clamp(orm.g, 0.10, 0.95);
        metallic = clamp(orm.b, 0.0, 1.0);
        if (warm_skin) {
            ao = 1.0;
            metallic = 0.0;
            roughness = max(roughness, 0.78);
        } else if (green_foliage) {
            metallic = 0.0;
            roughness = max(roughness, 0.80);
        }
    } else {
        // Upgraded real-time material classifier calibrated for KIU's art palette:
        // Clearly separates burnished gold/brass, brushed steel, smooth glazed marble/tiles,
        // rough brick/masonry/wood, and matte skin/foliage!
        float gold_score = smoothstep(0.30, 0.68, sat)
            * smoothstep(0.28, 0.62, tex0_srgb.r)
            * smoothstep(0.20, 0.52, tex0_srgb.g)
            * (1.0 - smoothstep(0.24, 0.52, tex0_srgb.b))
            * (is_lit ? 1.0 : 0.65);
        float steel_score = (1.0 - smoothstep(0.10, 0.28, sat))
            * smoothstep(0.28, 0.65, tl)
            * smoothstep(0.05, 0.20, proc_contrast)
            * (is_lit ? 0.88 : 0.35);

        float raw_metal = max(gold_score * 0.88, steel_score * 0.68);
        if (warm_skin || green_foliage || is_blended) {
            raw_metal = 0.0;
        }
        metallic = clamp(raw_metal, 0.0, 0.90);

        // Smooth glazed marble/floors vs. rough stone masonry & cloth
        float smooth_hint = smoothstep(0.28, 0.78, tl) * (1.0 - smoothstep(0.14, 0.38, proc_contrast));
        roughness = mix(0.76, 0.28, smooth_hint * (is_indoor ? 0.85 : 0.52));
        roughness = mix(roughness, 0.20, metallic);
        if (warm_skin) {
            roughness = 0.78;
        } else if (green_foliage) {
            roughness = 0.84;
        }
        roughness = clamp(roughness, 0.14, 0.94);
    }

    if (pit && !has_orm) {
        metallic = 0.65 * trim;
        roughness = mix(mix(0.69 + 0.13 * cloth, 0.46, leather), 0.31, trim);
    }
    // 3. Key Light Vector
    vec3 l_dir = normalize(pbr_light.xyz);
    vec3 key_col = is_indoor ? vec3(0.96, 0.88, 1.12) : vec3(1.10, 1.03, 0.92);
    if (LIGHTING != 0u) {
        uint lcount = LIGHT_CONSTANT ? (LIGHT_SHAPE >> 1) & 0xFu : light_config.y;
        if (lcount > 0u) {
            Light l0 = lights[0];
            vec3 lv = (l0.flags.x & 1u) != 0u ? l0.direction.xyz : (l0.position.xyz - p_view);
            float lv_len = length(lv);
            if (lv_len > 1e-4) {
                l_dir = lv / lv_len;
            }
            float l0_mag = pbr_luma(l0.diffuse.rgb);
            if (l0_mag > 0.05) {
                key_col = mix(key_col, clamp(l0.diffuse.rgb / max(l0_mag, 0.2), vec3(0.75), vec3(1.38)), 0.65);
            }
        }
    }

    // Guard pitch-black crevices & dark backgrounds from receiving artificial specular/IBL lift
    float lit_gate = smoothstep(0.010, 0.075, base_luma);
    float ndotv = max(dot(n_world, v_dir), 0.02);
    float ndotl_bump = max(dot(n_world, l_dir), 0.0);
    float ndotl_flat = max(dot(n_geom, l_dir), 0.0);

    // 4. Sculpted 3D Macro + Micro Relighting & POM Self-Shadowing
    // Unlit static 3DS architecture gets true directional warm-sun vs cool-shade volume
    // without blowing out bright stone or flat meadows!
    vec3 out_lin = col_lin;
    if (pit) out_lin *= 1.0 + strength * 0.48 * (threadSlope.x + threadSlope.y);
    float organic_relief = (warm_skin || green_foliage) ? 0.46 : 1.0;
    if (!is_lit && !is_blended) {
        float signed_ndotl = dot(n_geom, l_dir);
        float macro_t = smoothstep(-0.45, 0.85, signed_ndotl);
        vec3 shade_tint = is_indoor ? vec3(0.70, 0.68, 0.86) : vec3(0.68, 0.75, 0.90);
        vec3 sun_tint = is_indoor ? vec3(1.06, 1.02, 1.12) : vec3(1.08, 1.04, 0.96);
        vec3 macro_mod = mix(shade_tint, sun_tint, macro_t);
        // Never shade smooth untextured sky gradients / glowing flare cards into flat square seams
        float tex_detail_gate = has_nrm ? 1.0 : smoothstep(0.015, 0.065, proc_contrast);
        float macro_amt = clamp(strength * 0.78, 0.0, 1.0) * lit_gate * tex_detail_gate * (green_foliage ? 0.45 : 1.0);
        out_lin *= mix(vec3(1.0), macro_mod, macro_amt);
    }

    // Asymmetric shadow-rich normal-mapped bevel contrast:
    // carves deep shadowed mortar grooves & reliefs without clipping sunlit stone/grass to white!
    float bump_delta = clamp((ndotl_bump - ndotl_flat) * 2.25, -0.68, 0.40);
    // Secondary cross-grazing light component so normal relief pops even when surface faces the sun dead-on
    vec3 l_cross = normalize(vec3(-l_dir.z, max(l_dir.y * 0.4 + 0.35, 0.25), l_dir.x));
    float cross_delta = clamp((max(dot(n_world, l_cross), 0.0) - max(dot(n_geom, l_cross), 0.0)) * 0.78, -0.24, 0.16);
    float relief_gain = (has_nrm ? 1.24 : 0.98) * clamp(strength, 0.0, 1.5) * organic_relief;
    out_lin *= max(1.0 + (bump_delta + cross_delta) * relief_gain, 0.28);

    // 4-step Tangent-Space POM micro self-shadowing inside mortar grooves & carvings
    // (pom_h0 < 0.0 signals alpha-tested cutout/foliage where POM is skipped to prevent atlas bleed)
    if (tbn_valid && !is_blended && pom_h0 >= 0.0 && pbr_params.z > 0.05) {
        float pom_vis = pbr_pom_self_shadow(uv_up, pom_h0, l_dir, tbn, n_geom, has_orm);
        out_lin *= mix(1.0, pom_vis, clamp(strength, 0.0, 1.2) * lit_gate * organic_relief);
    }

    // Deep physical cavity AO in crevices & brick mortar joints
    out_lin *= mix(1.0, ao, clamp(strength * (has_orm ? 1.0 : 0.92), 0.0, 1.0));

    // True metallic diffuse darkening (energy conservation: real gold/chrome reflects, doesn't diffuse!)
    out_lin *= mix(1.0, 1.0 - 0.62 * metallic, clamp(strength * 0.95, 0.0, 1.0));

    // 5. High-Contrast Cook-Torrance GGX Specular + Opposite Sculpting Rim
    vec3 albedo_lin = max(mix(col_lin, tex_lin, 0.52), vec3(0.02));
    vec3 f0 = mix(vec3(0.045), albedo_lin, metallic);
    float organic_spec = warm_skin ? 0.24 : (green_foliage ? 0.14 : 1.0);
    float spec_scale = clamp(strength, 0.0, 1.5) * lit_gate * organic_spec * (is_blended ? (pit ? 0.70 : 0.35) : 1.0);

    vec3 h_vec = normalize(l_dir + v_dir);
    float ndoth = max(dot(n_world, h_vec), 0.0);
    float hdotv = max(dot(h_vec, v_dir), 0.0);
    float d_term = pbr_ggx_d(ndoth, roughness);
    float g_term = pbr_smith_g(ndotv, max(ndotl_bump, 0.02), roughness);
    vec3 f_term = pbr_fresnel_schlick(hdotv, f0);
    vec3 direct_spec = (d_term * g_term * f_term) / max(4.0 * ndotv * max(ndotl_bump, 0.05), 0.07);
    // Smooth photographic highlight rolloff (no 1-pixel fireflies, rich bright gleam!)
    direct_spec = direct_spec / (1.0 + direct_spec * 0.32);
    float key_intensity = is_indoor ? 1.20 : 1.65;
    out_lin += direct_spec * key_col * (ndotl_bump * key_intensity * spec_scale);

    // Opposite sky/hall fill specular so shadow-side armor/columns/bricks keep razor-sharp sculpted bevels
    vec3 l_fill = normalize(vec3(-l_dir.x, max(l_dir.y * 0.35 + 0.42, 0.28), max(-l_dir.z * 0.35 + 0.48, 0.28)));
    float ndotl_fill = max(dot(n_world, l_fill), 0.0);
    vec3 h_fill = normalize(l_fill + v_dir);
    float ndoth_fill = max(dot(n_world, h_fill), 0.0);
    float d_fill = pbr_ggx_d(ndoth_fill, clamp(roughness + 0.08, 0.14, 0.96));
    vec3 fill_spec = (d_fill * f_term) / max(4.0 * ndotv * max(ndotl_fill, 0.08), 0.12);
    fill_spec = fill_spec / (1.0 + fill_spec * 0.45);
    vec3 fill_col = is_indoor ? vec3(0.84, 0.72, 1.15) : vec3(0.75, 0.90, 1.16);
    out_lin += fill_spec * fill_col * (ndotl_fill * 0.32 * spec_scale);

    // 6. Energy-Conserved Gloss/Metallic HDR Environment Reflection (IBL) + Marble/Glass Clearcoat
    // Strictly suppressed on rough matte stone/grass/sand (zero milky sky veil!), strong on metal & marble!
    vec3 refl = reflect(-v_dir, n_world);
    vec3 env_col = pbr_eval_env(refl, l_dir, key_col, roughness, is_indoor);
    vec3 f_ibl = pbr_fresnel_roughness(ndotv, f0, roughness);
    float gloss = (1.0 - roughness) * (1.0 - roughness);
    float ibl_weight = mix(0.14, 1.85, metallic) * (0.04 + 0.96 * gloss * gloss) * ao;
    out_lin += env_col * f_ibl * (ibl_weight * spec_scale);

    // Physical clearcoat glaze on genuinely smooth non-metal surfaces (marble tiles, glass windows, polished stone)
    if (!warm_skin && !green_foliage && roughness < 0.44) {
        float coat_mask = smoothstep(0.44, 0.18, roughness) * (1.0 - metallic);
        float f_coat = 0.03 + 0.97 * pow(1.0 - ndotv, 4.5);
        vec3 env_coat = pbr_eval_env(refl, l_dir, key_col, 0.10, is_indoor);
        out_lin += env_coat * (f_coat * coat_mask * (is_indoor ? 0.46 : 0.34) * ao * spec_scale);
    }

    // 7. Optional Companion Self-Emissive Map (`_emi.png` from custom packs)
    // Strictly gated on visible base-surface brightness so dark/faded quad corners NEVER turn into glowing squares!
    if (has_emi) {
        vec3 emi_lin = pbr_srgb_to_lin(texture(pbr_emissive_tex, st).rgb);
        float emi_vis = smoothstep(0.05, 0.25, base_luma);
        out_lin += emi_lin * (1.25 * clamp(strength, 0.5, 1.5) * emi_vis);
    }

    return pbr_lin_to_srgb(out_lin);
}

void main() {
    vec4 primary = clamp(in_color, 0.0, 1.0);

    // the units the configuration turns on, unit 2 can read coordinate
    // set 1 instead of its own
    uint texture_config = DYNAMIC != 0u ? (misc.w & 0x2307u) | (TEXTURE_CONFIG & 0x400u) : TEXTURE_CONFIG;
    vec4 textures[4] = vec4[4](vec4(0.0, 0.0, 0.0, 1.0), vec4(0.0, 0.0, 0.0, 1.0), vec4(0.0, 0.0, 0.0, 1.0), vec4(0.0, 0.0, 0.0, 1.0));
    vec2 uv0 = in_texcoords01.xy;
    if (((units[0].x >> 28) & 7u) == 3u && in_texcoord2.z != 0.0) {
        uv0 /= in_texcoord2.z;
    }

    // Prepare 3D view/TBN frame & optional Parallax Occlusion Mapping (POM) BEFORE sampling texture0
    uint alpha_test = DYNAMIC != 0u ? misc.z & 0x71u : ALPHA_TEST;
    // Smoothly fade PBR to zero on distant skybox cylinders / far cloud horizons in BOTH
    // PICA200 W-buffer (linear z / 40000) and hyperbolic Z-buffer modes so skybox panels
    // around suns/clouds NEVER show rectangular seams while close-up Pit/weapons stay 100% active!
    uint pbr_dmode = DYNAMIC != 0u ? flags.x : DEPTH_MODE;
    bool pbr_is_wbuf = (pbr_dmode & 1u) != 0u;
    float pbr_dist_fade = pbr_is_wbuf
        ? (1.0 - smoothstep(0.08, 0.22, fragment_depth()))
        : (1.0 - smoothstep(0.990, 0.997, gl_FragCoord.z));
    bool pbr_on = ((pbr_flags.x & 1u) != 0u)
        && (pbr_params.x > 0.005)
        && ((texture_config & 1u) != 0u)
        && (pbr_dist_fade > 0.005);
    vec3 pbr_p_view = vec3(0.0);
    vec3 pbr_v_dir = vec3(0.0, 0.0, 1.0);
    mat3 pbr_tbn = mat3(1.0);
    vec3 pbr_n_geom = vec3(0.0, 0.0, 1.0);
    bool pbr_tbn_valid = false;
    vec2 uv0_pbr = uv0;
    float pbr_pom_h0 = -1.0;
    if (pbr_on) {
        pbr_reconstruct_view(pbr_p_view, pbr_v_dir);
        pbr_tbn_valid = pbr_build_tbn(pbr_p_view, pbr_v_dir, uv0, pbr_tbn, pbr_n_geom);
        // Never run POM UV shift on alpha-tested cutouts OR lit 3D characters (`(pbr_flags.x & 16u) != 0u`,
        // whose tight anime UV atlases tear into vertical dark lines under tangent-space POM raymarching!)
        bool allow_pom = pbr_tbn_valid
            && (pbr_flags.x & 16u) == 0u
            && (pbr_flags.x & 64u) == 0u
            && ((alpha_test & 1u) == 0u)
            && pbr_params.z > 0.005;
        if (allow_pom) {
            uv0_pbr = pbr_parallax_uv(uv0, pbr_v_dir, pbr_tbn, pbr_n_geom, (pbr_flags.x & 4u) != 0u, pbr_pom_h0);
        }
    }

    if ((texture_config & 1u) != 0u) {
        textures[0] = sample_unit(0u, uv0_pbr);
    }
    if ((texture_config & 2u) != 0u) {
        textures[1] = sample_unit(1u, in_texcoords01.zw);
    }
    if ((texture_config & 4u) != 0u) {
        textures[2] = sample_unit(2u, (texture_config & (1u << 13)) != 0u ? in_texcoords01.zw : in_texcoord2.xy);
    }
    if ((texture_config & (1u << 10)) != 0u) {
        uint set = min((texture_config >> 8) & 3u, 2u);
        textures[3] = procedural(set == 0u ? uv0 : (set == 1u ? in_texcoords01.zw : in_texcoord2.xy));
    }

    // Without fragment lighting (GPUREG_LIGHTING_ENABLE == 0), PICA200 leaves
    // both primary and secondary fragment lighting colors at zero, NOT the
    // vertex primary color.
    vec4 fragment_primary = vec4(0.0);
    vec4 fragment_secondary = vec4(0.0);
    if (LIGHTING != 0u) {
        shade(textures, fragment_primary, fragment_secondary);
    }

    vec4 previous = primary;
    // the buffer lags a stage behind, the first stage reads zero, the second
    // the configured buffer color
    vec4 held = vec4(0.0);
    vec4 next_buffer = unpack_color(misc.y);
    uint update = DYNAMIC != 0u ? misc.x & 0xFF00u : UPDATE;
    combine_stage(0u, stage_registers(0u, uvec4(SOURCE0, OPERAND0, COMBINER0, SCALE0)), update, primary, fragment_primary, fragment_secondary, textures, previous, held, next_buffer);
    combine_stage(1u, stage_registers(1u, uvec4(SOURCE1, OPERAND1, COMBINER1, SCALE1)), update, primary, fragment_primary, fragment_secondary, textures, previous, held, next_buffer);
    combine_stage(2u, stage_registers(2u, uvec4(SOURCE2, OPERAND2, COMBINER2, SCALE2)), update, primary, fragment_primary, fragment_secondary, textures, previous, held, next_buffer);
    combine_stage(3u, stage_registers(3u, uvec4(SOURCE3, OPERAND3, COMBINER3, SCALE3)), update, primary, fragment_primary, fragment_secondary, textures, previous, held, next_buffer);
    combine_stage(4u, stage_registers(4u, uvec4(SOURCE4, OPERAND4, COMBINER4, SCALE4)), update, primary, fragment_primary, fragment_secondary, textures, previous, held, next_buffer);
    combine_stage(5u, stage_registers(5u, uvec4(SOURCE5, OPERAND5, COMBINER5, SCALE5)), update, primary, fragment_primary, fragment_secondary, textures, previous, held, next_buffer);

    // the color leaves as whole bytes, the way the software path truncates.
    // precise, as everything from the operands on is, or where the driver
    // knows the operands it works 1 - a times 255 out as 255 - 255a, which
    // rounds to the other side of a byte
    precise vec4 color = floor(previous * 255.0);
    if ((alpha_test & 1u) != 0u && !compare((alpha_test >> 4) & 7u, color.a, float((misc.z >> 8) & 0xFFu))) {
        discard;
    }
    // the fog, by the fragment's depth through its table, the table's factor
    // of the color and the rest of the fog's, which the alpha test came
    // before. 5 turns it on, 7 is gas
    if ((misc.x & 7u) == 5u) {
        float depth = fragment_depth();
        precise float index = ((misc.x & 0x10000u) != 0u ? 1.0 - depth : depth) * 128.0;
        precise float entry = clamp(floor(index), 0.0, 127.0);
        vec2 lookup = tables[FOG_TABLE + uint(entry)];
        precise float factor = clamp(lookup.x + lookup.y * (index - entry), 0.0, 1.0);
        vec3 fog_color = vec3(fog.x & 0xFFu, (fog.x >> 8) & 0xFFu, (fog.x >> 16) & 0xFFu);
        color.rgb = floor(factor * color.rgb + (1.0 - factor) * fog_color);
    }
    precise vec4 written = color / 255.0;
    if (pbr_on) {
        written.rgb = pbr_shade_surface(
            written.rgb,
            textures[0].rgb,
            uv0_pbr,
            pbr_pom_h0,
            pbr_dist_fade,
            pbr_p_view,
            pbr_v_dir,
            pbr_tbn,
            pbr_n_geom,
            pbr_tbn_valid
        );
    }
    out_color = written;

#ifdef WRITES_DEPTH
    gl_FragDepth = fragment_depth();
#endif
}

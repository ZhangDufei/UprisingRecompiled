#version 450
// Unified 16:9 Single-Screen Frontend Hub Presenter:
//   layout_kind == 0 (ModeSelect):
//     Lifts KIU's native bottom-screen interlocking mode buttons (`Solo / StreetPass /
//     Vault / Together / Options / Back / AR / Manual`) at 1:1 pixel aspect over its
//     full-width pastel backdrop, and composites KIU's native top-screen undulating
//     black-wave description banner along the bottom.
//   layout_kind == 1 (SoloHub — Option B Perimeter Frame):
//     Displays the full-bleed 16:9 3D Sanctuary camera (with KIU's native Total Hearts
//     pouch relocated at 1:1 aspect to top-left and lower-right black swirl omitted),
//     framed around the perimeter by KIU's 7 repurposed bottom-screen station sprites.
//   layout_kind == 2 (FileSelect — Option A Vertical Connected Speech-Bubble Stack):
//     Displays KIU's full-bleed lined rainbow parchment + outer ink filigree + centered
//     1:1 Speech-Bubble Summary above the 3 leather-bound Tomes (`I / II / III`), with
//     KIU's native speech-bubble pointer tail connecting into the selected Tome.
//   layout_kind == 3 (WeaponSelect — Unified 16:9 Gear Hub, Category Select, & Armory):
//     Displays KIU's full-bleed 16:9 rose-damask & crimson-thorn stage with right-aligned
//     weapon inspector / showcase and left-aligned 1:1 interactive Armory panel (`pad0` =
//     `bot_x0`, `pad1` = `bot_scale`), analytically chroma-keyed from `#FF00FF`.
//   layout_kind == 4 (Pause):
//     In-battle Pause menu / Options / Photo mode.
//   layout_kind == 5 (NewFileProfile — 16:9 Side-by-Side Profile Card + Controls):
//     Displays KIU's full-bleed lined rainbow parchment with the Profile Card anchored
//     on the left (`wx ≈ 6..228`) and either chroma-keyed `#00FFFF` `YES / NO` pills +
//     bottom-left `Back` (`pad0 < 1.5`) or a gilded 4:3 framed card (`180x135` at
//     `(238, 37)`) for Birthday Entry (`pad0 == 2`) & Notice dialogs (`pad0 == 3`).
//   layout_kind == 7 (UnifiedMenu — Modern 16:9 Single-Screen Stage for all remaining menus):
//     pad0 < 0.5  -> Unified Split Stage: smooth bilinearly-interpolated 16:9 ambient palette
//                    backdrop with aligned 5:3 Top Showcase (`229.0x137.4`) and 4:3 Bottom
//                    Control Deck (`183.2x137.4`) in matching gilded Kid Icarus frames.
//     pad0 < 1.5  -> Focus Overlay: full-bleed 16:9 Top Screen (dimmed softly in the center
//                    while keeping top header and bottom description strip bright) with a
//                    centered gilded 4:3 interactive card (`236x177` at `(95.33, 22)`).
//     pad0 >= 1.5 -> Peek Top (`H` key): unobstructed full-bleed 16:9 Top Screen.
// Compiled via naga (glsl-in -> spv-out):
//   binding 0: top_screen (SAMPLED_IMAGE)
//   binding 1: bot_screen (SAMPLED_IMAGE)
//   binding 2: screen_sampler (SAMPLER)

layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 colour;

layout(set = 0, binding = 0) uniform texture2D top_screen;
layout(set = 0, binding = 1) uniform texture2D bot_screen;
layout(set = 0, binding = 2) uniform sampler screen_sampler;

layout(push_constant) uniform HubCrop {
    vec4 top_area;
    vec4 top_bounds;
    vec4 bot_area;
    vec4 bot_bounds;
    float pad0;
    float pad1;
    int layout_kind;
    int mode;
} crop;

vec3 sample_top(vec2 local_uv, vec2 local_duv) {
    vec2 at = crop.top_area.xy + local_uv * crop.top_area.zw;
    vec2 size = vec2(textureSize(sampler2D(top_screen, screen_sampler), 0));
    vec2 covered = abs(local_duv * crop.top_area.zw) * size;
    if (max(covered.x, covered.y) <= 1.001) {
        vec2 texel = at * size;
        if (crop.mode == 1) {
            at = (floor(texel) + 0.5) / size;
        } else if (crop.mode == 2) {
            vec2 scale = 1.0 / max(covered, vec2(1e-6));
            vec2 centred = texel - 0.5;
            vec2 blend = clamp((fract(centred) - 0.5) * scale + 0.5, 0.0, 1.0);
            at = (floor(centred) + 0.5 + blend) / size;
        }
        return textureLod(sampler2D(top_screen, screen_sampler), clamp(at, crop.top_bounds.xy, crop.top_bounds.zw), 0.0).rgb;
    }
    vec2 smooth_taps = vec2(
        covered.x > 1.001 ? clamp(ceil(covered.x * 0.5), 2.0, 4.0) : 1.0,
        covered.y > 1.001 ? clamp(ceil(covered.y * 0.5), 2.0, 4.0) : 1.0
    );
    ivec2 taps = (crop.mode == 0)
        ? ivec2(smooth_taps)
        : ivec2(clamp(ceil(covered), 1.0, 4.0));
    if (taps == ivec2(1, 1)) {
        return textureLod(sampler2D(top_screen, screen_sampler), clamp(at, crop.top_bounds.xy, crop.top_bounds.zw), 0.0).rgb;
    }
    vec3 sum = vec3(0.0);
    for (int y = 0; y < taps.y; y++) {
        for (int x = 0; x < taps.x; x++) {
            vec2 offset = ((vec2(x, y) + 0.5) / vec2(taps) - 0.5) * covered / size;
            sum += textureLod(sampler2D(top_screen, screen_sampler), clamp(at + offset, crop.top_bounds.xy, crop.top_bounds.zw), 0.0).rgb;
        }
    }
    return sum / float(taps.x * taps.y);
}

vec3 sample_bot(vec2 local_uv, vec2 local_duv) {
    vec2 at = crop.bot_area.xy + local_uv * crop.bot_area.zw;
    vec2 size = vec2(textureSize(sampler2D(bot_screen, screen_sampler), 0));
    vec2 covered = abs(local_duv * crop.bot_area.zw) * size;
    if (max(covered.x, covered.y) <= 1.001) {
        vec2 texel = at * size;
        if (crop.mode == 1) {
            at = (floor(texel) + 0.5) / size;
        } else if (crop.mode == 2) {
            vec2 scale = 1.0 / max(covered, vec2(1e-6));
            vec2 centred = texel - 0.5;
            vec2 blend = clamp((fract(centred) - 0.5) * scale + 0.5, 0.0, 1.0);
            at = (floor(centred) + 0.5 + blend) / size;
        }
        return textureLod(sampler2D(bot_screen, screen_sampler), clamp(at, crop.bot_bounds.xy, crop.bot_bounds.zw), 0.0).rgb;
    }
    vec2 smooth_taps = vec2(
        covered.x > 1.001 ? clamp(ceil(covered.x * 0.5), 2.0, 4.0) : 1.0,
        covered.y > 1.001 ? clamp(ceil(covered.y * 0.5), 2.0, 4.0) : 1.0
    );
    ivec2 taps = (crop.mode == 0)
        ? ivec2(smooth_taps)
        : ivec2(clamp(ceil(covered), 1.0, 4.0));
    if (taps == ivec2(1, 1)) {
        return textureLod(sampler2D(bot_screen, screen_sampler), clamp(at, crop.bot_bounds.xy, crop.bot_bounds.zw), 0.0).rgb;
    }
    vec3 sum = vec3(0.0);
    for (int y = 0; y < taps.y; y++) {
        for (int x = 0; x < taps.x; x++) {
            vec2 offset = ((vec2(x, y) + 0.5) / vec2(taps) - 0.5) * covered / size;
            sum += textureLod(sampler2D(bot_screen, screen_sampler), clamp(at + offset, crop.bot_bounds.xy, crop.bot_bounds.zw), 0.0).rgb;
        }
    }
    return sum / float(taps.x * taps.y);
}

vec3 sample_top_fast(vec2 local_uv) {
    vec2 at = clamp(crop.top_area.xy + local_uv * crop.top_area.zw, crop.top_bounds.xy, crop.top_bounds.zw);
    return textureLod(sampler2D(top_screen, screen_sampler), at, 0.0).rgb;
}

vec3 sample_bot_fast(vec2 local_uv) {
    vec2 at = clamp(crop.bot_area.xy + local_uv * crop.bot_area.zw, crop.bot_bounds.xy, crop.bot_bounds.zw);
    return textureLod(sampler2D(bot_screen, screen_sampler), at, 0.0).rgb;
}

float rounded_box_sdf(vec2 p, vec2 bmin, vec2 bsize, float r) {
    vec2 center = bmin + 0.5 * bsize;
    vec2 half_sz = 0.5 * bsize;
    vec2 q = abs(p - center) - (half_sz - vec2(r));
    return length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - r;
}


float max3(vec3 c) {
    return max(c.r, max(c.g, c.b));
}

void main() {
    const float W = 426.66666;
    const float H = 240.0;
    vec2 p = uv * vec2(W, H);
    vec2 dp = max(fwidth(p), vec2(0.05));
    vec2 duv = dp / vec2(W, H);

    if (crop.layout_kind == 0) {
        // ModeSelect:
        // 1. Native Top-Screen lined parchment + color-shifting wings/vines + undulating
        //    black bottom wave + 1:1 white description blurb (with redundant top-left
        //    header omitted in `adjust_mode_top`).
        vec3 col = sample_top(uv, duv);

        // 2. Superimpose KIU's lifted 1:1 bottom-screen mode buttons keyed from `#0000FF`,
        //    normalized against `(4, 4)` so full-screen fades transition seamlessly.
        vec3 ref_bg = sample_bot_fast(vec2(4.0 / W, 4.0 / H));
        float ref_blue = ref_bg.b - max(ref_bg.r, ref_bg.g);
        if (ref_blue > 0.05 && p.y < 202.0) {
            vec3 b_col = sample_bot(uv, duv);
            vec3 c_norm = clamp((b_col - ref_bg) / ref_blue + vec3(0.0, 0.0, 1.0), 0.0, 1.0);
            float bg_amt = clamp(
                (c_norm.b - max(1.45 * c_norm.r, 1.65 * c_norm.g) - 0.06) / 0.94,
                0.0,
                1.0
            );
            float fg_a = (1.0 - bg_amt) * clamp(ref_blue, 0.0, 1.0);
            vec3 premul_fg = clamp(c_norm - bg_amt * vec3(0.0, 0.0, 1.0), 0.0, 1.0) * clamp(ref_blue, 0.0, 1.0);
            col = clamp(col * (1.0 - fg_a) + premul_fg, 0.0, 1.0);
        }
        colour = vec4(clamp(col, 0.0, 1.0), 1.0);
        return;
    }

    if (crop.layout_kind == 2) {
        // FileSelect (Option A — Vertical Connected Speech-Bubble Stack):
        // 1. Native Top-Screen lined rainbow parchment + outer corner vines/wings/wave +
        //    1:1 Speech-Bubble Save Summary in the upper half.
        vec3 col = sample_top(uv, duv);
        bool file_modal = crop.pad0 > 0.5;
        if (file_modal) {
            col *= 0.55;
        }

        // 2. Superimpose KIU's 3 leather-bound Tomes (`I / II / III`), connected speech-bubble
        //    pointer tail (`p.y >= 114.0`, emerging from the black Speech Bubble below text),
        //    `Back`, `How to Play`, and centered sub-prompt modals (`file_modal` unclips `p.y`)
        //    keyed analytically from `#00FFFF` (`0, 1, 1`).
        vec3 ref_bg = sample_bot_fast(vec2(4.0 / W, 4.0 / H));
        float ref_cyan = min(ref_bg.g, ref_bg.b) - ref_bg.r;
        if (ref_cyan > 0.05 && (file_modal || p.y >= 114.0)) {
            vec3 b_col = sample_bot(uv, duv);
            vec3 c_norm = clamp((b_col - ref_bg) / ref_cyan + vec3(0.0, 1.0, 1.0), 0.0, 1.0);
            float bg_amt = clamp(
                min(c_norm.g, c_norm.b) - c_norm.r - 1.2 * abs(c_norm.g - c_norm.b),
                0.0,
                1.0
            );
            float fg_a = (1.0 - bg_amt) * clamp(ref_cyan, 0.0, 1.0);
            vec3 premul_fg = clamp(c_norm - bg_amt * vec3(0.0, 1.0, 1.0), 0.0, 1.0) * clamp(ref_cyan, 0.0, 1.0);
            col = clamp(col * (1.0 - fg_a) + premul_fg, 0.0, 1.0);
        }
        colour = vec4(clamp(col, 0.0, 1.0), 1.0);
        return;
    }

    if (crop.layout_kind == 3) {
        // WeaponSelect (Gear Hub, Weapon Category Select, Weapon List, Power Configurator, & Convert to Hearts):
        vec3 col = sample_top(uv, duv);
        float bot_x0 = crop.pad0;
        bool is_modal = bot_x0 > 50.0;
        bool is_power = !is_modal && crop.pad1 < 0.0;
        bool is_list = !is_modal && crop.pad1 > 0.0 && crop.pad1 < 0.775;
        float bot_s = max(abs(crop.pad1), 0.01);
        float bot_w = 320.0 * bot_s;
        float bot_h = 240.0 * bot_s;
        float bot_y0 = is_modal ? 0.5 * (240.0 - bot_h) : (240.0 - bot_h);
        if (is_modal) {
            col *= 0.26;
        }
        vec3 ref_bg = sample_bot_fast(vec2(318.5 / 320.0, 238.5 / 240.0));
        float ref_mag = min(ref_bg.r, ref_bg.b) - ref_bg.g;
        const vec2 probes[3] = vec2[3](
            vec2(318.5 / 320.0, 2.0 / 240.0),
            vec2(72.0 / 320.0, 234.0 / 240.0),
            vec2(1.5 / 320.0, 2.0 / 240.0)
        );
        for (int i = 0; i < 3; i++) {
            vec3 cand = sample_bot_fast(probes[i]);
            float m = min(cand.r, cand.b) - cand.g;
            if (m > ref_mag) {
                ref_bg = cand;
                ref_mag = m;
            }
        }
        if (ref_mag > 0.04 && p.x >= bot_x0 && p.x <= bot_x0 + bot_w && p.y >= bot_y0 && p.y <= bot_y0 + bot_h) {
            vec2 local_uv = (p - vec2(bot_x0, bot_y0)) / vec2(bot_w, bot_h);
            vec2 local_duv = dp / vec2(bot_w, bot_h);
            vec3 b_col = sample_bot(local_uv, local_duv);
            vec3 c_norm = clamp((b_col - ref_bg) / ref_mag + vec3(1.0, 0.0, 1.0), 0.0, 1.0);
            vec2 bp = local_uv * vec2(320.0, 240.0);
            bool in_opaque_well = (is_power && (
                (bp.x >= 1.0 && bp.x <= 148.0 && bp.y >= 50.0 && bp.y <= 200.0) ||
                (bp.x >= 147.0 && bp.x <= 307.0 && bp.y >= 26.0 && bp.y <= 200.0)
            )) || (is_list && bp.x >= 3.5 && bp.x <= 314.5 && bp.y >= 31.0 && bp.y <= 192.0);
            float rb_penalty = is_modal ? 0.55 : 3.2;
            float raw_mag = min(c_norm.r, c_norm.b) - c_norm.g - rb_penalty * abs(c_norm.r - c_norm.b);
            float bg_amt = in_opaque_well
                ? smoothstep(0.90, 0.97, raw_mag)
                : clamp((raw_mag - 0.03) / 0.97, 0.0, 1.0);
            float fg_a = 1.0 - bg_amt;
            vec3 premul_fg = clamp(b_col - bg_amt * ref_bg, 0.0, 1.0);
            col = clamp(col * (1.0 - fg_a) + premul_fg, 0.0, 1.0);
        }
        colour = vec4(clamp(col, 0.0, 1.0), 1.0);
        return;
    }

    if (crop.layout_kind == 4) {
        // Pause (In-Battle Pause Menu, Training Mode Pause, Options/Controls/Sound, Quit Modal, & Photo Mode):
        //   pad0 = PauseMenu state:
        //     1, 2, 3, 4 -> Full uncropped 320x240 bottom screen centered (256x192, exact 4:3) with gilded border
        //     5, 6, 7    -> Options / Controls / Volume (full uncropped 320x240 centered above 54px bottom help bar)
        //     9          -> Remove Display / Photo Mode (clean 16:9 view + bottom-right DISPLAY tab only)
        //     10+        -> Hidden via H key (clean 16:9 top screen only)
        vec3 col = sample_top(uv, duv);

        if (crop.pad0 >= 9.5) {
            colour = vec4(clamp(col, 0.0, 1.0), 1.0);
            return;
        }

        bool is_photo = crop.pad0 >= 8.5;
        bool is_options = !is_photo && crop.pad0 >= 4.5;

        if (is_photo) {
            // Clean 16:9 screenshot view: show only KIU's bottom-right `DISPLAY` tab
            // (`bx = 222..320, by = 207..240` = 98x33) anchored cleanly at bottom-right.
            vec2 tab_min = vec2(W - 88.0, H - 30.0);
            vec2 tab_max = vec2(W, H);
            if (p.x >= tab_min.x && p.x <= tab_max.x && p.y >= tab_min.y && p.y <= tab_max.y) {
                vec2 local = (p - tab_min) / (tab_max - tab_min);
                vec2 buv = vec2(mix(222.0 / 320.0, 1.0, local.x), mix(207.0 / 240.0, 1.0, local.y));
                vec2 bduv = dp / (tab_max - tab_min) * vec2(98.0 / 320.0, 33.0 / 240.0);
                col = sample_bot(buv, bduv);
            }
            colour = vec4(clamp(col, 0.0, 1.0), 1.0);
            return;
        }

        // Composite the FULL uncropped 320x240 bottom screen (exact 4:3) so Training Mode's
        // exit arrow and all edge buttons are always completely visible and clickable.
        vec2 card_size = is_options ? vec2(224.0, 168.0) : vec2(256.0, 192.0);
        float card_y0 = is_options ? 10.0 : (H - 192.0) * 0.5;
        vec2 card_min = vec2((W - card_size.x) * 0.5, card_y0);
        vec2 card_max = card_min + card_size;
        float radius = 4.0;

        // Signed distance to the rounded screen rectangle (`<= 0` inside the 320x240 screen).
        vec2 card_center = 0.5 * (card_min + card_max);
        vec2 card_half = 0.5 * card_size;
        vec2 q = abs(p - card_center) - (card_half - vec2(radius));
        float dist = length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - radius;

        // Soft drop shadow behind the bordered frame (offset +3px downward).
        vec2 qs = abs((p - vec2(0.0, 3.0)) - card_center) - (card_half - vec2(radius));
        float sdist = length(max(qs, vec2(0.0))) + min(max(qs.x, qs.y), 0.0) - radius - 3.0;
        if (sdist > 0.0 && sdist < 12.0) {
            float shadow = (1.0 - smoothstep(0.0, 12.0, sdist)) * 0.62;
            col *= (1.0 - shadow);
        }

        // Layered Kid Icarus frame wrapped outside `dist <= 0`:
        // dark outer ink rim -> gilded warm-gold metallic border -> dark inner bezel -> full 320x240 screen.
        float aa = max(dp.x, dp.y) * 0.75;
        float rim_mask = 1.0 - smoothstep(3.0 - aa, 3.0 + aa, dist);
        if (rim_mask > 0.0) {
            col = mix(col, vec3(0.09, 0.06, 0.05), rim_mask * 0.94);
        }
        float gold_mask = 1.0 - smoothstep(2.1 - aa, 2.1 + aa, dist);
        if (gold_mask > 0.0) {
            float sheen = clamp((p.y - card_min.y) / card_size.y, 0.0, 1.0);
            vec3 gold_col = mix(vec3(0.96, 0.86, 0.54), vec3(0.74, 0.58, 0.25), sheen);
            col = mix(col, gold_col, gold_mask);
        }
        float inset_mask = 1.0 - smoothstep(0.65 - aa, 0.65 + aa, dist);
        if (inset_mask > 0.0) {
            col = mix(col, vec3(0.11, 0.08, 0.06), inset_mask);
        }
        float card_mask = 1.0 - smoothstep(-aa, aa, dist);
        if (card_mask > 0.0) {
            vec2 buv = clamp((p - card_min) / card_size, vec2(0.0), vec2(1.0));
            vec2 bduv = dp / card_size;
            vec3 card_col = sample_bot(buv, bduv);
            col = mix(col, card_col, card_mask);
        }

        colour = vec4(clamp(col, 0.0, 1.0), 1.0);
        return;
    }

    if (crop.layout_kind == 5) {
        // NewFileProfile (New File Profile Confirmation, Notice Dialogs, Name/Mii, & Birthday Entry):
        //   pad0 < 1.5 -> Chroma-keyed `#00FFFF` `YES / NO` pills on right + bottom-left `Back`
        //                 (blank pastel screens during Name/Mii entry key out cleanly to transparent).
        //   pad0 >= 1.5 -> Uncropped `320x240` Birthday Entry picker (`2`) or Notice dialog (`3`)
        //                  framed cleanly at exact 4:3 (`180x135`) at `(238, 37)` beside the Profile Card.
        vec3 col = sample_top(uv, duv);

        if (crop.pad0 < 1.5) {
            vec3 ref_bg = sample_bot_fast(vec2(4.0 / W, 4.0 / H));
            float ref_cyan = min(ref_bg.g, ref_bg.b) - ref_bg.r;
            if (ref_cyan > 0.05) {
                vec3 b_col = sample_bot(uv, duv);
                vec3 c_norm = clamp((b_col - ref_bg) / ref_cyan + vec3(0.0, 1.0, 1.0), 0.0, 1.0);
                float bg_amt = clamp(
                    min(c_norm.g, c_norm.b) - c_norm.r - 1.2 * abs(c_norm.g - c_norm.b),
                    0.0,
                    1.0
                );
                float fg_a = (1.0 - bg_amt) * clamp(ref_cyan, 0.0, 1.0);
                vec3 premul_fg = clamp(c_norm - bg_amt * vec3(0.0, 1.0, 1.0), 0.0, 1.0) * clamp(ref_cyan, 0.0, 1.0);
                col = clamp(col * (1.0 - fg_a) + premul_fg, 0.0, 1.0);
            }
            colour = vec4(clamp(col, 0.0, 1.0), 1.0);
            return;
        }

        vec2 card_min = vec2(238.0, 37.0);
        vec2 card_size = vec2(180.0, 135.0);
        vec2 card_max = card_min + card_size;
        float radius = 4.0;

        vec2 card_center = 0.5 * (card_min + card_max);
        vec2 card_half = 0.5 * card_size;
        vec2 q = abs(p - card_center) - (card_half - vec2(radius));
        float dist = length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - radius;

        // Fade border/shadow smoothly to zero during full-screen black transitions.
        float fade = smoothstep(0.02, 0.14, max3(sample_bot_fast(vec2(0.5, 0.5))));

        vec2 qs = abs((p - vec2(0.0, 2.5)) - card_center) - (card_half - vec2(radius));
        float sdist = length(max(qs, vec2(0.0))) + min(max(qs.x, qs.y), 0.0) - radius - 2.5;
        if (sdist > 0.0 && sdist < 10.0) {
            float shadow = (1.0 - smoothstep(0.0, 10.0, sdist)) * 0.45 * fade;
            col *= (1.0 - shadow);
        }

        float aa = max(dp.x, dp.y) * 0.75;
        float rim_mask = (1.0 - smoothstep(2.6 - aa, 2.6 + aa, dist)) * fade;
        if (rim_mask > 0.0) {
            col = mix(col, vec3(0.10, 0.07, 0.06), rim_mask * 0.92);
        }
        float gold_mask = (1.0 - smoothstep(1.8 - aa, 1.8 + aa, dist)) * fade;
        if (gold_mask > 0.0) {
            float sheen = clamp((p.y - card_min.y) / card_size.y, 0.0, 1.0);
            vec3 gold_col = mix(vec3(0.95, 0.85, 0.54), vec3(0.75, 0.60, 0.28), sheen);
            col = mix(col, gold_col, gold_mask);
        }
        float inset_mask = (1.0 - smoothstep(0.55 - aa, 0.55 + aa, dist)) * fade;
        if (inset_mask > 0.0) {
            col = mix(col, vec3(0.14, 0.10, 0.08), inset_mask);
        }
        float card_mask = 1.0 - smoothstep(-aa, aa, dist);
        if (card_mask > 0.0) {
            vec2 local = clamp((p - card_min) / card_size, vec2(0.0), vec2(1.0));
            vec2 buv = (crop.pad0 >= 2.5)
                ? vec2(mix(16.0 / 320.0, 304.0 / 320.0, local.x), mix(18.0 / 240.0, 222.0 / 240.0, local.y))
                : local;
            vec2 bduv = (crop.pad0 >= 2.5)
                ? (dp / card_size) * vec2(288.0 / 320.0, 204.0 / 240.0)
                : (dp / card_size);
            vec3 card_col = sample_bot(buv, bduv);
            col = mix(col, card_col, card_mask);
        }

        colour = vec4(clamp(col, 0.0, 1.0), 1.0);
        return;
    }

    if (crop.layout_kind == 7) {
        // UnifiedMenu (Modern 16:9 Single-Screen Stage replacing dual-screen LargeTop fallback):
        //   pad0 < 0.5  -> Split Stage (unobstructed Top Showcase + Bottom Control Deck)
        //   pad0 < 1.5  -> Focus Overlay (full-bleed 16:9 Top + centered gilded Bottom modal)
        //   pad0 >= 1.5 -> Peek Top (unobstructed full-bleed 16:9 Top Screen via H key)
        if (crop.pad0 >= 1.5) {
            colour = vec4(clamp(sample_top(uv, duv), 0.0, 1.0), 1.0);
            return;
        }

        float top_luma = max(
            max3(sample_top_fast(vec2(0.5, 0.5))),
            max(max3(sample_top_fast(vec2(0.18, 0.22))), max3(sample_top_fast(vec2(0.82, 0.78))))
        );
        float bot_luma = max(
            max3(sample_bot_fast(vec2(0.5, 0.5))),
            max(max3(sample_bot_fast(vec2(0.18, 0.22))), max3(sample_bot_fast(vec2(0.82, 0.78))))
        );
        float fade = smoothstep(0.015, 0.11, max(top_luma, bot_luma));
        float aa = max(dp.x, dp.y) * 0.75;

        if (crop.pad0 >= 0.5) {
            // Focus Overlay: full-bleed 16:9 top screen gently dimmed in the mid-band behind a huge
            // 4:3 interactive card (`236x177`), keeping both the top header (`y < 20`) and KIU's
            // bottom description bar (`y >= 200`) crisp and legible.
            vec3 col = sample_top(uv, duv);
            float top_keep = 1.0 - smoothstep(15.0, 22.0, p.y);
            float desc_keep = smoothstep(198.0, 204.0, p.y);
            float dim_factor = mix(0.60, 0.88, top_keep);
            dim_factor = mix(dim_factor, 0.96, desc_keep);
            col = mix(col, col * dim_factor, fade);

            vec2 card_size = vec2(236.0, 177.0);
            vec2 card_min = vec2((W - card_size.x) * 0.5, 22.0);
            float radius = 4.0;
            float dist = rounded_box_sdf(p, card_min, card_size, radius);
            float sdist = rounded_box_sdf(p - vec2(0.0, 3.0), card_min, card_size, radius) - 3.0;
            if (sdist > 0.0 && sdist < 12.0) {
                float shadow = (1.0 - smoothstep(0.0, 12.0, sdist)) * 0.62 * fade;
                col *= (1.0 - shadow);
            }

            float rim_mask = (1.0 - smoothstep(2.8 - aa, 2.8 + aa, dist)) * fade;
            if (rim_mask > 0.0) {
                col = mix(col, vec3(0.09, 0.06, 0.05), rim_mask * 0.94);
            }
            float gold_mask = (1.0 - smoothstep(2.0 - aa, 2.0 + aa, dist)) * fade;
            if (gold_mask > 0.0) {
                float sheen = clamp((p.y - card_min.y) / card_size.y, 0.0, 1.0);
                vec3 gold_col = mix(vec3(0.96, 0.86, 0.54), vec3(0.74, 0.58, 0.25), sheen);
                col = mix(col, gold_col, gold_mask);
            }
            float inset_mask = (1.0 - smoothstep(0.65 - aa, 0.65 + aa, dist)) * fade;
            if (inset_mask > 0.0) {
                col = mix(col, vec3(0.11, 0.08, 0.06), inset_mask);
            }
            float card_mask = 1.0 - smoothstep(-aa, aa, dist);
            if (card_mask > 0.0) {
                vec2 buv = clamp((p - card_min) / card_size, vec2(0.0), vec2(1.0));
                vec2 bduv = dp / card_size;
                col = mix(col, sample_bot(buv, bduv), card_mask);
            }
            colour = vec4(clamp(col, 0.0, 1.0), 1.0);
            return;
        }

        // Split Stage: velvety zero-echo ambient 16:9 gradient derived from a 3x3 macro
        // palette sample of the active menu + aligned unstretched 5:3 Top Showcase (`229.0x137.4`)
        // and 4:3 Interactive Deck (`183.2x137.4`) with crisp center filigree divider.
        vec3 p_tl = sample_top_fast(vec2(0.16, 0.18));
        vec3 p_tc = sample_top_fast(vec2(0.50, 0.18));
        vec3 p_tr = sample_top_fast(vec2(0.84, 0.18));
        vec3 p_ml = sample_top_fast(vec2(0.16, 0.50));
        vec3 p_mc = sample_top_fast(vec2(0.50, 0.50));
        vec3 p_mr = sample_top_fast(vec2(0.84, 0.50));
        vec3 p_bl = sample_top_fast(vec2(0.16, 0.80));
        vec3 p_bc = sample_top_fast(vec2(0.50, 0.80));
        vec3 p_br = sample_top_fast(vec2(0.84, 0.80));
        float wx0 = clamp(1.0 - uv.x * 2.0, 0.0, 1.0);
        float wx2 = clamp(uv.x * 2.0 - 1.0, 0.0, 1.0);
        float wx1 = 1.0 - wx0 - wx2;
        vec3 row_t = p_tl * wx0 + p_tc * wx1 + p_tr * wx2;
        vec3 row_m = p_ml * wx0 + p_mc * wx1 + p_mr * wx2;
        vec3 row_b = p_bl * wx0 + p_bc * wx1 + p_br * wx2;
        float wy0 = clamp(1.0 - uv.y * 2.0, 0.0, 1.0);
        float wy2 = clamp(uv.y * 2.0 - 1.0, 0.0, 1.0);
        float wy1 = 1.0 - wy0 - wy2;
        vec3 ambient = row_t * wy0 + row_m * wy1 + row_b * wy2;
        vec3 global_avg = (p_tl + p_tc + p_tr + p_ml + p_mc + p_mr + p_bl + p_bc + p_br) / 9.0;
        vec3 smooth_amb = mix(global_avg, ambient, 0.58);
        float amb_luma = dot(smooth_amb, vec3(0.299, 0.587, 0.114));
        vec3 bg_tinted = mix(vec3(amb_luma), smooth_amb, 0.80) * 0.34 + vec3(0.032, 0.025, 0.020);
        vec2 vig_d = (uv - vec2(0.5)) * vec2(1.15, 1.10);
        float vig = clamp(1.0 - 0.44 * dot(vig_d, vig_d), 0.38, 1.0);
        vec3 col = bg_tinted * vig * fade;

        // Subtle antique-gold horizontal stage filigree rails, diamond nodes, & vertical divider.
        float seam_x = 236.25;
        float horiz_fade = smoothstep(0.0, 0.12, uv.x) * (1.0 - smoothstep(0.88, 1.0, uv.x));
        float rail_top = (1.0 - smoothstep(0.0, 0.70 + aa, abs(p.y - 40.5))) * horiz_fade * 0.40 * fade;
        float rail_bot = (1.0 - smoothstep(0.0, 0.70 + aa, abs(p.y - 199.5))) * horiz_fade * 0.40 * fade;
        float vert_fade = smoothstep(51.3, 70.0, p.y) * (1.0 - smoothstep(170.0, 188.7, p.y));
        float rail_mid = (1.0 - smoothstep(0.0, 0.55 + aa, abs(p.x - seam_x))) * vert_fade * 0.50 * fade;
        float d_top = abs(p.x - seam_x) + abs(p.y - 40.5);
        float d_bot = abs(p.x - seam_x) + abs(p.y - 199.5);
        float node_accent = (1.0 - smoothstep(2.3 - aa, 2.3 + aa, min(d_top, d_bot))) * 0.75 * fade;
        vec3 filigree = vec3(0.90, 0.77, 0.44);
        col = mix(col, filigree, clamp(rail_top + rail_bot + rail_mid + node_accent, 0.0, 0.78));

        // Left Pane: native 5:3 Top Showcase (`229.0 x 137.4` at `(4.0, 51.3)`).
        vec2 top_min = vec2(4.0, 51.3);
        vec2 top_size = vec2(229.0, 137.4);
        float radius = 3.5;
        float tdist = rounded_box_sdf(p, top_min, top_size, radius);
        float tsdist = rounded_box_sdf(p - vec2(0.0, 2.5), top_min, top_size, radius) - 2.5;
        if (tsdist > 0.0 && tsdist < 10.0) {
            float shadow = (1.0 - smoothstep(0.0, 10.0, tsdist)) * 0.54 * fade;
            col *= (1.0 - shadow);
        }
        float trim_mask = (1.0 - smoothstep(2.1 - aa, 2.1 + aa, tdist)) * fade;
        if (trim_mask > 0.0) {
            col = mix(col, vec3(0.08, 0.06, 0.05), trim_mask * 0.94);
        }
        float tgold_mask = (1.0 - smoothstep(1.45 - aa, 1.45 + aa, tdist)) * fade;
        if (tgold_mask > 0.0) {
            float sheen = clamp((p.y - top_min.y) / top_size.y, 0.0, 1.0);
            vec3 gold_col = mix(vec3(0.95, 0.84, 0.52), vec3(0.70, 0.54, 0.24), sheen);
            col = mix(col, gold_col, tgold_mask);
        }
        float tinset_mask = (1.0 - smoothstep(0.45 - aa, 0.45 + aa, tdist)) * fade;
        if (tinset_mask > 0.0) {
            col = mix(col, vec3(0.10, 0.08, 0.06), tinset_mask);
        }
        float tcard_mask = 1.0 - smoothstep(-aa, aa, tdist);
        if (tcard_mask > 0.0) {
            vec2 tuv = clamp((p - top_min) / top_size, vec2(0.0), vec2(1.0));
            vec2 tduv = dp / top_size;
            col = mix(col, sample_top(tuv, tduv), tcard_mask);
        }

        // Right Pane: native 4:3 Interactive Bottom Deck (`183.2 x 137.4` at `(239.5, 51.3)`).
        vec2 bot_min = vec2(239.5, 51.3);
        vec2 bot_size = vec2(183.2, 137.4);
        float bdist = rounded_box_sdf(p, bot_min, bot_size, radius);
        float bsdist = rounded_box_sdf(p - vec2(0.0, 2.5), bot_min, bot_size, radius) - 2.5;
        if (bsdist > 0.0 && bsdist < 10.0) {
            float shadow = (1.0 - smoothstep(0.0, 10.0, bsdist)) * 0.54 * fade;
            col *= (1.0 - shadow);
        }
        float brim_mask = (1.0 - smoothstep(2.1 - aa, 2.1 + aa, bdist)) * fade;
        if (brim_mask > 0.0) {
            col = mix(col, vec3(0.08, 0.06, 0.05), brim_mask * 0.94);
        }
        float bgold_mask = (1.0 - smoothstep(1.45 - aa, 1.45 + aa, bdist)) * fade;
        if (bgold_mask > 0.0) {
            float sheen = clamp((p.y - bot_min.y) / bot_size.y, 0.0, 1.0);
            vec3 gold_col = mix(vec3(0.98, 0.89, 0.58), vec3(0.77, 0.61, 0.28), sheen);
            col = mix(col, gold_col, bgold_mask);
        }
        float binset_mask = (1.0 - smoothstep(0.45 - aa, 0.45 + aa, bdist)) * fade;
        if (binset_mask > 0.0) {
            col = mix(col, vec3(0.10, 0.08, 0.06), binset_mask);
        }
        float bcard_mask = 1.0 - smoothstep(-aa, aa, bdist);
        if (bcard_mask > 0.0) {
            vec2 buv = clamp((p - bot_min) / bot_size, vec2(0.0), vec2(1.0));
            vec2 bduv = dp / bot_size;
            col = mix(col, sample_bot(buv, bduv), bcard_mask);
        }

        colour = vec4(clamp(col, 0.0, 1.0), 1.0);
        return;
    }

    // SoloHub (Option B — Perimeter Sanctuary Frame):
    // 1. Live 3D Sanctuary camera + relocated top-left Total Hearts + bottom-center blurb
    vec3 col = sample_top(uv, duv);

    // 2. Repurposed 1:1 bottom-screen station sprites keyed cleanly from `#FF00FF`,
    //    normalized against the top-center reference pixel so full-screen black/white
    //    transitions fade seamlessly with zero tint.
    vec3 ref_bg = sample_bot_fast(vec2(0.5, 8.0 / H));
    float ref_mag = min(ref_bg.r, ref_bg.b) - ref_bg.g;
    if (ref_mag > 0.05) {
        vec3 b_col = sample_bot(uv, duv);
        vec3 c_norm = clamp((b_col - ref_bg) / ref_mag + vec3(1.0, 0.0, 1.0), 0.0, 1.0);
        float bg_amt = clamp(
            min(c_norm.r, c_norm.b) - c_norm.g - 1.2 * abs(c_norm.r - c_norm.b),
            0.0,
            1.0
        );
        float fg_a = (1.0 - bg_amt) * clamp(ref_mag, 0.0, 1.0);
        vec3 premul_fg = clamp(c_norm - bg_amt * vec3(1.0, 0.0, 1.0), 0.0, 1.0) * clamp(ref_mag, 0.0, 1.0);
        col = clamp(col * (1.0 - fg_a) + premul_fg, 0.0, 1.0);
    }

    colour = vec4(clamp(col, 0.0, 1.0), 1.0);
}

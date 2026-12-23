//! OpenGL presentation backend.

use std::collections::HashMap;

use glow::HasContext;

use super::{place_slices, stereo_fuse_backdrops, stereo_stage_viewports, Overlay, OverlayVertex, PresentError, Presenter, ScreenFilter, ScreenImage, ScreenLayout, Shown, Stereo, StereoMode, Viewport};

/// Converts a Vulkan GLSL 450 single-screen menu fragment shader into GLSL 330 core
/// without duplicating shader logic.
pub fn vulkan_frag_to_gl330(src: &str, crop_struct: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let push_constant_header = format!("layout(push_constant) uniform {crop_struct} {{");
    let struct_header = format!("struct {crop_struct} {{\n");
    let uniform_decl = format!("}};\nuniform {crop_struct} crop;\n");
    for line in src.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") {
            continue;
        }
        if trimmed == "#version 450" {
            out.push_str("#version 330 core\n");
            continue;
        }
        if trimmed == "layout(location = 0) in vec2 uv;" {
            out.push_str("in vec2 uv;\n");
            continue;
        }
        if trimmed == "layout(location = 0) out vec4 colour;" {
            out.push_str("out vec4 colour;\n");
            continue;
        }
        if trimmed == "layout(set = 0, binding = 0) uniform texture2D top_screen;" {
            out.push_str("uniform sampler2D top_screen;\n");
            continue;
        }
        if trimmed == "layout(set = 0, binding = 1) uniform texture2D bot_screen;" {
            out.push_str("uniform sampler2D bot_screen;\n");
            continue;
        }
        if trimmed == "layout(set = 0, binding = 2) uniform sampler screen_sampler;" {
            continue;
        }
        if trimmed == push_constant_header {
            out.push_str(&struct_header);
            continue;
        }
        if trimmed == "} crop;" {
            out.push_str(&uniform_decl);
            continue;
        }
        let rewritten = line
            .replace("sampler2D(top_screen, screen_sampler)", "top_screen")
            .replace("sampler2D(bot_screen, screen_sampler)", "bot_screen");
        out.push_str(&rewritten);
        out.push('\n');
    }
    out
}

const VERTEX_SHADER: &str = r#"#version 330 core
// a single oversized triangle covers the viewport with no vertex buffer.
out vec2 uv;
void main() {
    vec2 position = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
    uv = vec2(position.x, 1.0 - position.y);
    gl_Position = vec4(position * 2.0 - 1.0, 0.0, 1.0);
}
"#;

// a screen bigger than the window shows it is averaged over every texel a
// pixel covers, the way the Vulkan presenter does it. shown samples one of
// the pictures, the shaders put together from it draw one screen, or the
// top screen's two pictures in one for 3D.
const SAMPLE: &str = r#"#version 330 core
in vec2 uv;
out vec4 color;
uniform sampler2D screen;
// how a screen drawn bigger than its pixels is filtered: 0 smooth, 1
// pixels, 2 sharp, as in the Vulkan presenter's shader.
uniform int mode;
uniform vec4 uv_rect;
vec3 shown(sampler2D image) {
    vec2 sample_uv = uv_rect.xy + uv * uv_rect.zw;
    vec2 size = vec2(textureSize(image, 0));
    vec2 covered = fwidth(sample_uv) * size;
    vec2 half_texel = 0.5 / size;
    vec2 uv_min = uv_rect.xy + half_texel;
    vec2 uv_max = uv_rect.xy + uv_rect.zw - half_texel;
    if (max(covered.x, covered.y) <= 1.001) {
        vec2 texel = sample_uv * size;
        vec2 at = sample_uv;
        if (mode == 1) {
            at = (floor(texel) + 0.5) / size;
        } else if (mode == 2) {
            vec2 scale = 1.0 / max(covered, vec2(1e-6));
            vec2 centred = texel - 0.5;
            vec2 blend = clamp((fract(centred) - 0.5) * scale + 0.5, 0.0, 1.0);
            at = (floor(centred) + 0.5 + blend) / size;
        }
        return texture(image, clamp(at, uv_min, uv_max)).rgb;
    }
    ivec2 taps = ivec2(clamp(ceil(covered), 1.0, 4.0));
    vec3 sum = vec3(0.0);
    for (int y = 0; y < taps.y; y++) {
        for (int x = 0; x < taps.x; x++) {
            vec2 offset = ((vec2(x, y) + 0.5) / vec2(taps) - 0.5) * covered / size;
            sum += texture(image, clamp(sample_uv + offset, uv_min, uv_max)).rgb;
        }
    }
    return sum / float(taps.x * taps.y);
}
"#;

const SCREEN_MAIN: &str = r#"
void main() {
    color = vec4(shown(screen), 1.0);
}
"#;

// as the Vulkan presenter's shader does it, with rows counted from the top
// of the window, which OpenGL counts from the bottom.
const STEREO_MAIN: &str = r#"
uniform sampler2D right_eye;
// 1 red and cyan, 2 alternate rows, whether the eyes swap, and the
// window's height
uniform int stereo;
uniform int swap;
uniform float height;
void main() {
    vec3 left = shown(screen);
    vec3 right = shown(right_eye);
    if (swap != 0) {
        vec3 other = left;
        left = right;
        right = other;
    }
    if (stereo == 1) {
        vec3 red = vec3(dot(left, vec3(0.437, 0.449, 0.164)), dot(left, vec3(-0.062, -0.062, -0.024)), dot(left, vec3(-0.048, -0.050, -0.017)));
        vec3 cyan = vec3(dot(right, vec3(-0.011, -0.032, -0.007)), dot(right, vec3(0.377, 0.761, 0.009)), dot(right, vec3(-0.026, -0.093, 1.234)));
        color = vec4(clamp(red + cyan, 0.0, 1.0), 1.0);
    } else {
        color = vec4((int(height - gl_FragCoord.y) & 1) == 0 ? left : right, 1.0);
    }
}
"#;

const OVERLAY_VERTEX_SHADER: &str = r#"#version 330 core
// the overlay's triangles, given in window pixels from the top left.
uniform vec2 size;
layout(location = 0) in vec2 position;
layout(location = 1) in vec2 uv;
layout(location = 2) in vec4 color;
out vec2 frag_uv;
out vec4 frag_color;
void main() {
    frag_uv = uv;
    frag_color = color;
    gl_Position = vec4(position.x / size.x * 2.0 - 1.0, 1.0 - position.y / size.y * 2.0, 0.0, 1.0);
}
"#;

const OVERLAY_FRAGMENT_SHADER: &str = r#"#version 330 core
in vec2 frag_uv;
in vec4 frag_color;
out vec4 color;
uniform sampler2D image;
void main() {
    color = frag_color * texture(image, frag_uv);
}
"#;

/// what draws the overlay.
struct GlOverlay {
    program: glow::Program,
    vertex_array: glow::VertexArray,
    vertices: glow::Buffer,
    indices: glow::Buffer,
    textures: HashMap<u64, glow::Texture>,
}

pub struct GlPresenter {
    gl: glow::Context,
    program: glow::Program,
    /// what draws the top screen's two pictures in one, for 3D.
    stereo_program: glow::Program,
    cauldron_program: glow::Program,
    chapter_program: glow::Program,
    hub_program: glow::Program,
    together_program: glow::Program,
    fmv_program: glow::Program,
    vertex_array: glow::VertexArray,
    overlay: GlOverlay,
    /// index 0 is the top screen, 1 the bottom, 2 the top one's picture
    /// for the right eye.
    textures: [glow::Texture; 3],
    /// dimensions each texture was last allocated at, so uploads can use
    /// tex_sub_image_2d when nothing changed.
    sizes: [(u32, u32); 3],
    window: (u32, u32),
    arrangement: ScreenLayout,
    top_width: f32,
    filter: ScreenFilter,
    integer: bool,
    stereo: Stereo,
    safe_area: f32,
    cauldron_state: (f32, f32, u32),
    chapter_title_right: f32,
    chapter_palutena: bool,
    weapon_sub: u8,
    pause_sub: u8,
    together_sub: u8,
    together_flags: u8,
    together_teams_slide: f32,
    together_teams_anim_last: Option<std::time::Instant>,
    profile_sub: u8,
    unified_sub: u8,
    file_modal: bool,
    fmv_upscale: u8,
}

impl GlPresenter {
    /// loader resolves OpenGL function names, as the windowing library
    /// provides.
    ///
    /// # Safety
    ///
    /// A current OpenGL 3.3 context must be bound on this thread.
    pub unsafe fn new(
        loader: impl FnMut(&str) -> *const std::ffi::c_void,
        window: (u32, u32),
    ) -> Result<GlPresenter, PresentError> {
        let gl = unsafe { glow::Context::from_loader_function(loader) };

        let version = unsafe { gl.get_parameter_string(glow::VERSION) };
        let renderer = unsafe { gl.get_parameter_string(glow::RENDERER) };
        log::info!("OpenGL {version} on {renderer}");

        let program = unsafe { link_program(&gl, VERTEX_SHADER, &format!("{SAMPLE}{SCREEN_MAIN}"))? };
        let stereo_program = unsafe { link_program(&gl, VERTEX_SHADER, &format!("{SAMPLE}{STEREO_MAIN}"))? };
        let cauldron_frag = vulkan_frag_to_gl330(
            include_str!("../../shaders/present_cauldron.frag"),
            "CauldronCrop",
        );
        let chapter_frag = vulkan_frag_to_gl330(
            include_str!("../../shaders/present_chapter.frag"),
            "ChapterCrop",
        );
        let hub_frag = vulkan_frag_to_gl330(
            include_str!("../../shaders/present_hub.frag"),
            "HubCrop",
        );
        let together_frag = vulkan_frag_to_gl330(
            include_str!("../../shaders/present_together.frag"),
            "HubCrop",
        );
        let fmv_frag = vulkan_frag_to_gl330(
            include_str!("../../shaders/present_fmv.frag"),
            "FmvCrop",
        );
        let cauldron_program = unsafe { link_program(&gl, VERTEX_SHADER, &cauldron_frag)? };
        let chapter_program = unsafe { link_program(&gl, VERTEX_SHADER, &chapter_frag)? };
        let hub_program = unsafe { link_program(&gl, VERTEX_SHADER, &hub_frag)? };
        let together_program = unsafe { link_program(&gl, VERTEX_SHADER, &together_frag)? };
        let fmv_program = unsafe { link_program(&gl, VERTEX_SHADER, &fmv_frag)? };
        let vertex_array = unsafe { gl.create_vertex_array() }
            .map_err(PresentError::Backend)?;

        let mut textures = Vec::with_capacity(3);
        for _ in 0..3 {
            let texture = unsafe { gl.create_texture() }.map_err(PresentError::Backend)?;
            unsafe {
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                // linear, the screens come drawn at up to four times the
                // console's resolution and get shrunk as often as grown
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MIN_FILTER,
                    glow::LINEAR as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MAG_FILTER,
                    glow::LINEAR as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_WRAP_S,
                    glow::CLAMP_TO_EDGE as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_WRAP_T,
                    glow::CLAMP_TO_EDGE as i32,
                );
            }
            textures.push(texture);
        }

        let overlay = unsafe { GlOverlay::new(&gl)? };
        Ok(GlPresenter {
            gl,
            program,
            stereo_program,
            cauldron_program,
            chapter_program,
            hub_program,
            together_program,
            fmv_program,
            vertex_array,
            overlay,
            textures: [textures[0], textures[1], textures[2]],
            sizes: [(0, 0); 3],
            window,
            arrangement: ScreenLayout::default(),
            top_width: super::TOP_WIDTH,
            filter: ScreenFilter::default(),
            integer: false,
            stereo: Stereo::default(),
            safe_area: 1.0,
            cauldron_state: (237.4, 0.48, 1),
            chapter_title_right: 302.0,
            chapter_palutena: false,
            weapon_sub: 1,
            pause_sub: 2,
            together_sub: 0,
            together_flags: 0,
            together_teams_slide: 0.0,
            together_teams_anim_last: None,
            profile_sub: 1,
            unified_sub: 0,
            file_modal: false,
            fmv_upscale: 0,
        })
    }

    /// active safe-area rectangle `(x, y, width, height)` inside `self.window`,
    /// centered inside black borders when `safe_area < 1.0` for TVs with overscan.
    pub fn safe_rect(&self) -> (u32, u32, u32, u32) {
        let f = self.safe_area.clamp(0.80, 1.0);
        if (f - 1.0).abs() < 1e-4 || self.window.0 == 0 || self.window.1 == 0 {
            return (0, 0, self.window.0, self.window.1);
        }
        let w = (((self.window.0 as f32 * f).round() as u32) & !1).clamp(1, self.window.0);
        let h = (((self.window.1 as f32 * f).round() as u32) & !1).clamp(1, self.window.1);
        let ox = (self.window.0 - w) / 2;
        let oy = (self.window.1 - h) / 2;
        (ox, oy, w, h)
    }

    fn upload(&mut self, index: usize, image: &ScreenImage<'_>) {
        if image.width == 0
            || image.height == 0
            || image.pixels.len() < (image.width * image.height * 4) as usize
        {
            return;
        }
        let gl = &self.gl;
        unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(self.textures[index]));
            if self.sizes[index] != (image.width, image.height) {
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    image.width as i32,
                    image.height as i32,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(image.pixels)),
                );
                self.sizes[index] = (image.width, image.height);
            } else {
                gl.tex_sub_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    0,
                    0,
                    image.width as i32,
                    image.height as i32,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(image.pixels)),
                );
            }
        }
    }

    /// the program, and the uniforms the two programs share.
    fn use_program(&self, program: glow::Program, uv: [f32; 4]) {
        let gl = &self.gl;
        unsafe {
            set_uniform_i32(gl, program, "screen", 0);
            set_uniform_i32(gl, program, "mode", self.filter.mode());
            set_uniform_vec4(gl, program, "uv_rect", uv);
        }
    }

    fn set_viewport(&self, viewport: Viewport) {
        // OpenGL's origin is the bottom left, so the y coordinate flips.
        let y = self.window.1 as f32 - viewport.y - viewport.height;
        unsafe { self.gl.viewport(viewport.x as i32, y as i32, viewport.width as i32, viewport.height as i32) };
    }

    fn draw_screen(&self, index: usize, viewport: Viewport, uv: [f32; 4]) {
        if self.fmv_upscale >= 2 && (index == 0 || index == 2) {
            let (tw, th) = (self.sizes[index].0 as f32, self.sizes[index].1 as f32);
            let bounds = [
                uv[0] + 0.5 / tw,
                uv[1] + 0.5 / th,
                uv[0] + uv[2] - 0.5 / tw,
                uv[1] + uv[3] - 0.5 / th,
            ];
            let gl = &self.gl;
            self.set_viewport(viewport);
            unsafe {
                gl.use_program(Some(self.fmv_program));
                set_uniform_i32(gl, self.fmv_program, "top_screen", 0);
                set_uniform_vec4(gl, self.fmv_program, "crop.top_area", uv);
                set_uniform_vec4(gl, self.fmv_program, "crop.top_bounds", bounds);
                set_uniform_f32(gl, self.fmv_program, "crop.scale", self.fmv_upscale as f32);
                set_uniform_i32(gl, self.fmv_program, "crop.mode", self.filter.mode());
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.textures[index]));
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
            return;
        }
        let gl = &self.gl;
        unsafe { gl.use_program(Some(self.program)) };
        self.use_program(self.program, uv);
        self.set_viewport(viewport);
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.textures[index]));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
    }

    /// the top screen's two pictures in one, as the stereo mode mixes them.
    fn draw_both(&self, viewport: Viewport, uv: [f32; 4]) {
        let gl = &self.gl;
        let program = self.stereo_program;
        unsafe { gl.use_program(Some(program)) };
        self.use_program(program, uv);
        self.set_viewport(viewport);
        unsafe {
            set_uniform_i32(gl, program, "right_eye", 1);
            set_uniform_i32(gl, program, "stereo", if self.stereo.mode == StereoMode::Anaglyph { 1 } else { 2 });
            set_uniform_i32(gl, program, "swap", self.stereo.swap as i32);
            set_uniform_f32(gl, program, "height", self.window.1 as f32);
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.textures[2]));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.textures[0]));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
    }

    fn draw_merged(
        &self,
        program: glow::Program,
        stage_vp: Viewport,
        top_index: usize,
        set_extra: impl FnOnce(&glow::Context, glow::Program),
    ) {
        let top_idx = if top_index == 2 && self.sizes[2].0 > 0 && self.sizes[2].1 > 0 { 2 } else { 0 };
        let (tw, th) = (self.sizes[top_idx].0 as f32, self.sizes[top_idx].1 as f32);
        let (bw, bh) = (self.sizes[1].0 as f32, self.sizes[1].1 as f32);
        let top_bounds = [0.5 / tw, 0.5 / th, 1.0 - 0.5 / tw, 1.0 - 0.5 / th];
        let bot_bounds = [0.5 / bw, 0.5 / bh, 1.0 - 0.5 / bw, 1.0 - 0.5 / bh];
        let gl = &self.gl;
        self.set_viewport(stage_vp);
        unsafe {
            gl.use_program(Some(program));
            set_uniform_i32(gl, program, "top_screen", 0);
            set_uniform_i32(gl, program, "bot_screen", 1);
            set_uniform_vec4(gl, program, "crop.top_area", [0.0, 0.0, 1.0, 1.0]);
            set_uniform_vec4(gl, program, "crop.top_bounds", top_bounds);
            set_uniform_vec4(gl, program, "crop.bot_area", [0.0, 0.0, 1.0, 1.0]);
            set_uniform_vec4(gl, program, "crop.bot_bounds", bot_bounds);
            set_uniform_i32(gl, program, "crop.mode", self.filter.mode());
            set_extra(gl, program);
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.textures[1]));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.textures[top_idx]));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
    }
}

impl Presenter for GlPresenter {
    fn name(&self) -> &'static str {
        "opengl"
    }

    fn present(
        &mut self,
        top: ScreenImage<'_>,
        bottom: ScreenImage<'_>,
        right: ScreenImage<'_>,
        overlay: &Overlay,
    ) -> Result<(), PresentError> {
        if !top.is_empty() {
            self.upload(0, &top);
        }
        if !bottom.is_empty() {
            self.upload(1, &bottom);
        }
        let has_right = !right.is_empty();
        if has_right {
            self.upload(2, &right);
        }

        let gl = &self.gl;
        unsafe {
            gl.viewport(0, 0, self.window.0 as i32, self.window.1 as i32);
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.bind_vertex_array(Some(self.vertex_array));
        }

        let (ox, oy, safe_w, safe_h) = self.safe_rect();
        let shift = |vp: Viewport| Viewport {
            x: vp.x + ox as f32,
            y: vp.y + oy as f32,
            ..vp
        };
        if self.arrangement == ScreenLayout::FuseSplitDeck {
            unsafe { gl.enable(glow::SCISSOR_TEST) };
            for (vp, [r, g, b, a]) in stereo_fuse_backdrops(safe_w, safe_h, self.integer, self.stereo) {
                let vp = shift(vp);
                let x0 = vp.x.max(0.0) as i32;
                let y0 = vp.y.max(0.0) as i32;
                let x1 = (vp.x + vp.width).max(0.0).min(self.window.0 as f32) as i32;
                let y1 = (vp.y + vp.height).max(0.0).min(self.window.1 as f32) as i32;
                if x1 <= x0 || y1 <= y0 {
                    continue;
                }
                let y0_gl = self.window.1 as i32 - y1;
                unsafe {
                    gl.scissor(x0, y0_gl, x1 - x0, y1 - y0);
                    gl.clear_color(r, g, b, a);
                    gl.clear(glow::COLOR_BUFFER_BIT);
                }
            }
            unsafe { gl.disable(glow::SCISSOR_TEST) };
        }

        let both_ready = !top.is_empty()
            && !bottom.is_empty()
            && self.sizes[0].0 > 0
            && self.sizes[0].1 > 0
            && self.sizes[1].0 > 0
            && self.sizes[1].1 > 0;

        if self.arrangement == ScreenLayout::FiendsCauldron {
            if both_ready {
                let (cursor_x, opacity, hud_flags) = self.cauldron_state;
                for (stage_vp, use_right) in stereo_stage_viewports(
                    safe_w,
                    safe_h,
                    ScreenLayout::FiendsCauldron,
                    self.top_width,
                    self.integer,
                    self.stereo,
                    has_right,
                ) {
                    self.draw_merged(
                        self.cauldron_program,
                        shift(stage_vp),
                        if use_right { 2 } else { 0 },
                        |gl, program| unsafe {
                            set_uniform_f32(gl, program, "crop.cursor_x", cursor_x);
                            set_uniform_f32(gl, program, "crop.cursor_opacity", opacity);
                            set_uniform_i32(gl, program, "crop.hud_visible", hud_flags as i32);
                        },
                    );
                }
            }
        } else if self.arrangement == ScreenLayout::ChapterSelect {
            if both_ready {
                let title_right = self.chapter_title_right;
                let palutena = i32::from(self.chapter_palutena);
                for (stage_vp, use_right) in stereo_stage_viewports(
                    safe_w,
                    safe_h,
                    ScreenLayout::ChapterSelect,
                    self.top_width,
                    self.integer,
                    self.stereo,
                    has_right,
                ) {
                    self.draw_merged(
                        self.chapter_program,
                        shift(stage_vp),
                        if use_right { 2 } else { 0 },
                        |gl, program| unsafe {
                            set_uniform_f32(gl, program, "crop.title_right", title_right);
                            set_uniform_f32(gl, program, "crop.pad0", 0.0);
                            set_uniform_i32(gl, program, "crop.pad1", palutena);
                        },
                    );
                }
            }
        } else if matches!(
            self.arrangement,
            ScreenLayout::ModeSelect
                | ScreenLayout::SoloHub
                | ScreenLayout::FileSelect
                | ScreenLayout::WeaponSelect
                | ScreenLayout::Pause
                | ScreenLayout::Together
                | ScreenLayout::NewFileProfile
                | ScreenLayout::UnifiedMenu
        ) {
            if both_ready {
                let kind: i32 = match self.arrangement {
                    ScreenLayout::SoloHub => 1,
                    ScreenLayout::FileSelect => 2,
                    ScreenLayout::WeaponSelect => 3,
                    ScreenLayout::Pause => 4,
                    ScreenLayout::NewFileProfile => 5,
                    ScreenLayout::Together => 6,
                    ScreenLayout::UnifiedMenu => 7,
                    _ => 0,
                };
                let (pad0, pad1): (f32, f32) = if self.arrangement == ScreenLayout::WeaponSelect {
                    match self.weapon_sub {
                        2 => (0.0, 0.78),
                        3 => (4.0, 0.78),
                        4 => (4.0, -0.80),
                        6 => (85.33333, 0.80),
                        _ => (4.0, 0.77),
                    }
                } else if self.arrangement == ScreenLayout::Pause {
                    (self.pause_sub as f32, 0.0)
                } else if self.arrangement == ScreenLayout::NewFileProfile {
                    (self.profile_sub as f32, 0.0)
                } else if self.arrangement == ScreenLayout::UnifiedMenu {
                    (self.unified_sub as f32, 0.0)
                } else if self.arrangement == ScreenLayout::FileSelect {
                    (if self.file_modal { 1.0 } else { 0.0 }, 0.0)
                } else if self.arrangement == ScreenLayout::Together {
                    let pad1 = super::step_together_teams_slide(
                        &mut self.together_teams_slide,
                        &mut self.together_teams_anim_last,
                        self.together_sub,
                        self.together_flags,
                    );
                    (self.together_sub as f32, pad1)
                } else {
                    self.together_teams_anim_last = None;
                    (0.0, 0.0)
                };
                for (stage_vp, use_right) in stereo_stage_viewports(
                    safe_w,
                    safe_h,
                    self.arrangement,
                    self.top_width,
                    self.integer,
                    self.stereo,
                    has_right,
                ) {
                    let program = if self.arrangement == ScreenLayout::Together {
                        self.together_program
                    } else {
                        self.hub_program
                    };
                    self.draw_merged(
                        program,
                        shift(stage_vp),
                        if use_right { 2 } else { 0 },
                        |gl, program| unsafe {
                            set_uniform_f32(gl, program, "crop.pad0", pad0);
                            set_uniform_f32(gl, program, "crop.pad1", pad1);
                            set_uniform_i32(gl, program, "crop.layout_kind", kind);
                        },
                    );
                }
            }
        } else {
            for slice in place_slices(safe_w, safe_h, self.arrangement, self.top_width, self.integer, self.stereo, has_right) {
                let vp = shift(slice.viewport);
                match slice.shown {
                    Shown::Top if !top.is_empty() && self.sizes[0].0 > 0 && self.sizes[0].1 > 0 => {
                        self.draw_screen(0, vp, slice.uv);
                    }
                    Shown::Bottom if !bottom.is_empty() && self.sizes[1].0 > 0 && self.sizes[1].1 > 0 => {
                        self.draw_screen(1, vp, slice.uv);
                    }
                    Shown::Right if has_right && self.sizes[2].0 > 0 && self.sizes[2].1 > 0 => {
                        self.draw_screen(2, vp, slice.uv);
                    }
                    Shown::Both if !top.is_empty() && self.sizes[0].0 > 0 && self.sizes[0].1 > 0 && has_right && self.sizes[2].0 > 0 && self.sizes[2].1 > 0 => {
                        self.draw_both(vp, slice.uv);
                    }
                    _ => {}
                }
            }
        }

        unsafe {
            self.gl.bind_vertex_array(None);
            self.overlay.draw(&self.gl, overlay, self.window);
        }
        Ok(())
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.window = (width.max(1), height.max(1));
    }

    fn set_layout(&mut self, arrangement: ScreenLayout) {
        self.arrangement = arrangement;
    }

    fn set_top_width(&mut self, width: f32) {
        self.top_width = width;
    }

    fn set_scaling(&mut self, filter: ScreenFilter, integer: bool) {
        self.filter = filter;
        self.integer = integer;
    }

    fn set_stereo(&mut self, stereo: Stereo) {
        self.stereo = stereo;
    }

    fn set_cauldron_state(&mut self, cursor_x: f32, opacity: f32, hud_flags: u32) {
        self.cauldron_state = (cursor_x, opacity, hud_flags);
    }

    fn set_chapter_state(&mut self, title_right: f32) {
        self.chapter_title_right = title_right;
    }

    fn set_chapter_palutena(&mut self, palutena: bool) {
        self.chapter_palutena = palutena;
    }

    fn set_weapon_state(&mut self, sub: u8) {
        self.weapon_sub = sub;
    }

    fn set_pause_state(&mut self, sub: u8) {
        self.pause_sub = sub;
    }

    fn set_together_state(&mut self, sub: u8, flags: u8) {
        self.together_sub = sub;
        self.together_flags = flags;
    }

    fn set_profile_state(&mut self, sub: u8) {
        self.profile_sub = sub;
    }

    fn set_file_modal(&mut self, active: bool) {
        self.file_modal = active;
    }

    fn set_unified_state(&mut self, sub: u8) {
        self.unified_sub = sub;
    }

    fn set_fmv_upscale(&mut self, scale: u8) {
        self.fmv_upscale = scale;
    }

    fn set_safe_area(&mut self, factor: f32) {
        self.safe_area = factor.clamp(0.80, 1.0);
    }
}

impl Drop for GlPresenter {
    fn drop(&mut self) {
        unsafe {
            self.gl.delete_program(self.program);
            self.gl.delete_program(self.stereo_program);
            self.gl.delete_program(self.cauldron_program);
            self.gl.delete_program(self.chapter_program);
            self.gl.delete_program(self.hub_program);
            self.gl.delete_program(self.together_program);
            self.gl.delete_program(self.fmv_program);
            self.gl.delete_vertex_array(self.vertex_array);
            self.gl.delete_program(self.overlay.program);
            self.gl.delete_vertex_array(self.overlay.vertex_array);
            self.gl.delete_buffer(self.overlay.vertices);
            self.gl.delete_buffer(self.overlay.indices);
            for (_, texture) in self.overlay.textures.drain() {
                self.gl.delete_texture(texture);
            }
            for texture in self.textures {
                self.gl.delete_texture(texture);
            }
        }
    }
}

impl GlOverlay {
    /// # Safety
    ///
    /// the context has to be current.
    unsafe fn new(gl: &glow::Context) -> Result<GlOverlay, PresentError> {
        unsafe {
            let program = link_program(gl, OVERLAY_VERTEX_SHADER, OVERLAY_FRAGMENT_SHADER)?;
            let vertex_array = gl.create_vertex_array().map_err(PresentError::Backend)?;
            let vertices = gl.create_buffer().map_err(PresentError::Backend)?;
            let indices = gl.create_buffer().map_err(PresentError::Backend)?;
            gl.bind_vertex_array(Some(vertex_array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vertices));
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(indices));
            let stride = size_of::<OverlayVertex>() as i32;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, stride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 2, glow::FLOAT, false, stride, 8);
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(2, 4, glow::UNSIGNED_BYTE, true, stride, 16);
            gl.bind_vertex_array(None);
            Ok(GlOverlay { program, vertex_array, vertices, indices, textures: HashMap::new() })
        }
    }

    /// # Safety
    ///
    /// the context has to be current.
    unsafe fn draw(&mut self, gl: &glow::Context, overlay: &Overlay, window: (u32, u32)) {
        unsafe {
            for texture in &overlay.textures {
                let [width, height] = texture.size;
                if texture.pixels.len() < (width * height * 4) as usize {
                    continue;
                }
                let pixels = glow::PixelUnpackData::Slice(Some(&texture.pixels));
                match texture.offset {
                    None => {
                        let Ok(made) = gl.create_texture() else { continue };
                        if let Some(old) = self.textures.insert(texture.id, made) {
                            gl.delete_texture(old);
                        }
                        gl.bind_texture(glow::TEXTURE_2D, Some(made));
                        let filter = if texture.linear { glow::LINEAR } else { glow::NEAREST } as i32;
                        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, filter);
                        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, filter);
                        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
                        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
                        gl.tex_image_2d(
                            glow::TEXTURE_2D,
                            0,
                            glow::RGBA8 as i32,
                            width as i32,
                            height as i32,
                            0,
                            glow::RGBA,
                            glow::UNSIGNED_BYTE,
                            pixels,
                        );
                    }
                    Some([x, y]) => {
                        let Some(&target) = self.textures.get(&texture.id) else { continue };
                        gl.bind_texture(glow::TEXTURE_2D, Some(target));
                        gl.tex_sub_image_2d(
                            glow::TEXTURE_2D,
                            0,
                            x as i32,
                            y as i32,
                            width as i32,
                            height as i32,
                            glow::RGBA,
                            glow::UNSIGNED_BYTE,
                            pixels,
                        );
                    }
                }
            }

            if !overlay.meshes.is_empty() {
                gl.viewport(0, 0, window.0 as i32, window.1 as i32);
                gl.enable(glow::BLEND);
                // premultiplied alpha over what is already drawn
                gl.blend_equation(glow::FUNC_ADD);
                gl.blend_func_separate(glow::ONE, glow::ONE_MINUS_SRC_ALPHA, glow::ONE_MINUS_DST_ALPHA, glow::ONE);
                gl.enable(glow::SCISSOR_TEST);
                gl.use_program(Some(self.program));
                if let Some(location) = gl.get_uniform_location(self.program, "size") {
                    gl.uniform_2_f32(Some(&location), window.0 as f32, window.1 as f32);
                }
                if let Some(location) = gl.get_uniform_location(self.program, "image") {
                    gl.uniform_1_i32(Some(&location), 0);
                }
                gl.active_texture(glow::TEXTURE0);
                gl.bind_vertex_array(Some(self.vertex_array));
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vertices));
                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.indices));
                for mesh in &overlay.meshes {
                    let Some(&texture) = self.textures.get(&mesh.texture) else { continue };
                    let [left, top, right, bottom] = mesh.clip;
                    let (right, bottom) = (right.min(window.0), bottom.min(window.1));
                    if left >= right || top >= bottom || mesh.indices.is_empty() {
                        continue;
                    }
                    // OpenGL counts rows from the bottom
                    gl.scissor(left as i32, (window.1 - bottom) as i32, (right - left) as i32, (bottom - top) as i32);
                    gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                    let vertex_bytes = std::slice::from_raw_parts(
                        mesh.vertices.as_ptr() as *const u8,
                        mesh.vertices.len() * size_of::<OverlayVertex>(),
                    );
                    let index_bytes = std::slice::from_raw_parts(mesh.indices.as_ptr() as *const u8, mesh.indices.len() * 4);
                    gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, vertex_bytes, glow::STREAM_DRAW);
                    gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, index_bytes, glow::STREAM_DRAW);
                    gl.draw_elements(glow::TRIANGLES, mesh.indices.len() as i32, glow::UNSIGNED_INT, 0);
                }
                gl.bind_vertex_array(None);
                gl.disable(glow::SCISSOR_TEST);
                gl.disable(glow::BLEND);
            }

            for id in &overlay.free {
                if let Some(texture) = self.textures.remove(id) {
                    gl.delete_texture(texture);
                }
            }
        }
    }
}

unsafe fn link_program(
    gl: &glow::Context,
    vertex: &str,
    fragment: &str,
) -> Result<glow::Program, PresentError> {
    let program = unsafe { gl.create_program() }.map_err(PresentError::Backend)?;

    let mut shaders = Vec::new();
    for (kind, source) in [
        (glow::VERTEX_SHADER, vertex),
        (glow::FRAGMENT_SHADER, fragment),
    ] {
        let shader = unsafe { gl.create_shader(kind) }.map_err(PresentError::Backend)?;
        unsafe {
            gl.shader_source(shader, source);
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                let log = gl.get_shader_info_log(shader);
                return Err(PresentError::Backend(format!(
                    "shader failed to compile: {log}"
                )));
            }
            gl.attach_shader(program, shader);
        }
        shaders.push(shader);
    }

    unsafe {
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            let log = gl.get_program_info_log(program);
            return Err(PresentError::Backend(format!(
                "program failed to link: {log}"
            )));
        }
        for shader in shaders {
            gl.detach_shader(program, shader);
            gl.delete_shader(shader);
        }
    }
    Ok(program)
}

unsafe fn set_uniform_i32(gl: &glow::Context, program: glow::Program, name: &str, value: i32) {
    if let Some(location) = unsafe { gl.get_uniform_location(program, name) } {
        unsafe { gl.uniform_1_i32(Some(&location), value) };
    }
}

unsafe fn set_uniform_f32(gl: &glow::Context, program: glow::Program, name: &str, value: f32) {
    if let Some(location) = unsafe { gl.get_uniform_location(program, name) } {
        unsafe { gl.uniform_1_f32(Some(&location), value) };
    }
}

unsafe fn set_uniform_vec4(gl: &glow::Context, program: glow::Program, name: &str, value: [f32; 4]) {
    if let Some(location) = unsafe { gl.get_uniform_location(program, name) } {
        unsafe { gl.uniform_4_f32(Some(&location), value[0], value[1], value[2], value[3]) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_common_gl330(gl330: &str, crop_struct: &str) {
        assert!(gl330.starts_with("#version 330 core\n"), "must start with #version 330 core");
        assert!(!gl330.contains("#version 450"));
        assert!(!gl330.contains("push_constant"));
        assert!(!gl330.contains("screen_sampler"));
        assert!(!gl330.contains("layout("));
        assert!(!gl330.contains("gl_FragCoord"));
        assert!(gl330.contains("in vec2 uv;"));
        assert!(gl330.contains("out vec4 colour;"));
        assert!(gl330.contains("uniform sampler2D top_screen;"));
        assert!(gl330.contains("uniform sampler2D bot_screen;"));
        assert!(gl330.contains(&format!("struct {crop_struct} {{")));
        assert!(gl330.contains(&format!("}};\nuniform {crop_struct} crop;")));
        assert!(gl330.contains("vec4 top_area;"));
        assert!(gl330.contains("vec4 top_bounds;"));
        assert!(gl330.contains("vec4 bot_area;"));
        assert!(gl330.contains("vec4 bot_bounds;"));
        assert!(gl330.contains("int mode;"));
    }

    #[test]
    fn vulkan_frag_to_gl330_transforms_all_menu_shaders() {
        let cauldron = vulkan_frag_to_gl330(
            include_str!("../../shaders/present_cauldron.frag"),
            "CauldronCrop",
        );
        assert_common_gl330(&cauldron, "CauldronCrop");
        assert!(cauldron.contains("float cursor_x;"));
        assert!(cauldron.contains("float cursor_opacity;"));
        assert!(cauldron.contains("int hud_visible;"));

        let chapter = vulkan_frag_to_gl330(
            include_str!("../../shaders/present_chapter.frag"),
            "ChapterCrop",
        );
        assert_common_gl330(&chapter, "ChapterCrop");
        assert!(chapter.contains("float title_right;"));
        assert!(chapter.contains("float pad0;"));
        assert!(chapter.contains("int pad1;"));

        let hub = vulkan_frag_to_gl330(
            include_str!("../../shaders/present_hub.frag"),
            "HubCrop",
        );
        assert_common_gl330(&hub, "HubCrop");
        assert!(hub.contains("float pad0;"));
        assert!(hub.contains("float pad1;"));
        assert!(hub.contains("int layout_kind;"));
    }

    /// Every shader the OpenGL backend compiles, as it compiles them.
    fn gl_shader_sources() -> Vec<(&'static str, String)> {
        vec![
            ("vertex", VERTEX_SHADER.to_owned()),
            ("screen", format!("{SAMPLE}{SCREEN_MAIN}")),
            ("stereo", format!("{SAMPLE}{STEREO_MAIN}")),
            ("overlay vertex", OVERLAY_VERTEX_SHADER.to_owned()),
            ("overlay fragment", OVERLAY_FRAGMENT_SHADER.to_owned()),
            ("cauldron", vulkan_frag_to_gl330(include_str!("../../shaders/present_cauldron.frag"), "CauldronCrop")),
            ("chapter", vulkan_frag_to_gl330(include_str!("../../shaders/present_chapter.frag"), "ChapterCrop")),
            ("hub", vulkan_frag_to_gl330(include_str!("../../shaders/present_hub.frag"), "HubCrop")),
            ("together", vulkan_frag_to_gl330(include_str!("../../shaders/present_together.frag"), "HubCrop")),
            ("fmv", vulkan_frag_to_gl330(include_str!("../../shaders/present_fmv.frag"), "FmvCrop")),
        ]
    }

    /// GLSL without its comments.
    fn strip_comments(src: &str) -> String {
        let mut out = String::with_capacity(src.len());
        let mut rest = src;
        while !rest.is_empty() {
            if let Some(after) = rest.strip_prefix("//") {
                rest = after.find('\n').map_or("", |end| &after[end..]);
            } else if let Some(after) = rest.strip_prefix("/*") {
                rest = after.find("*/").map_or("", |end| &after[end + 2..]);
                out.push(' ');
            } else {
                let c = rest.chars().next().unwrap();
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
        out
    }

    /// Words GLSL reserves for future use (an error in every version, though NVIDIA lets
    /// them pass) and the 4.x keywords drivers reject as names even in `#version 330`
    /// shaders. Mesa (AMD / Intel on Linux, Steam Deck) and AMD on Windows refuse them, so
    /// one in any shader stops the whole OpenGL presenter from starting.
    const GLSL_RESERVED: &[&str] = &[
        "common", "partition", "active", "asm", "class", "union", "enum", "typedef", "template", "this",
        "resource", "goto", "inline", "noinline", "public", "static", "extern", "external", "interface",
        "long", "short", "half", "fixed", "unsigned", "superp", "input", "output", "hvec2", "hvec3", "hvec4",
        "fvec2", "fvec3", "fvec4", "sampler3DRect", "filter", "sizeof", "cast", "namespace", "using",
        "sample", "patch", "subroutine", "precise", "coherent", "volatile", "restrict", "readonly",
        "writeonly", "buffer", "shared", "atomic_uint", "double", "dvec2", "dvec3", "dvec4", "dmat2",
        "dmat3", "dmat4", "image2D", "iimage2D", "uimage2D",
    ];

    #[test]
    fn gl_shaders_avoid_words_strict_drivers_reject() {
        for (name, src) in gl_shader_sources() {
            let code = strip_comments(&src);
            for word in code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
                assert!(!GLSL_RESERVED.contains(&word), "the {name} shader uses the reserved word `{word}`");
            }
            for statement in code.split(';') {
                let statement = statement.trim();
                let is_uniform = statement.starts_with("uniform ") || statement.contains("\nuniform ");
                assert!(
                    !(is_uniform && statement.contains('=')),
                    "the {name} shader initializes a uniform (GLSL 4.20, AMD Windows refuses it): {statement}"
                );
            }
        }
    }

    /// Runs the headless presenter test again on Mesa when it is installed beside another
    /// vendor's driver, so a machine with an NVIDIA card also checks the strict compiler AMD
    /// and Intel use on Linux.
    #[cfg(target_os = "linux")]
    #[test]
    fn headless_gl33_runs_on_mesa_too() {
        let mesa = "/usr/share/glvnd/egl_vendor.d/50_mesa.json";
        if std::env::var_os("__EGL_VENDOR_LIBRARY_FILENAMES").is_some() || !std::path::Path::new(mesa).exists() {
            return;
        }
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "backend::gl::tests::headless_surfaceless_gl33_compiles_shaders_and_presents_all_layouts",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("__EGL_VENDOR_LIBRARY_FILENAMES", mesa)
            .output()
            .expect("run the headless test on Mesa");
        let log = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "the OpenGL presenter fails on Mesa:\n{}{log}", String::from_utf8_lossy(&output.stdout));
    }

    #[test]
    fn sample_shader_supports_uv_rect_clamping() {
        assert!(SAMPLE.contains("uniform vec4 uv_rect;"));
        assert!(!SAMPLE.contains("uniform vec4 uv_rect ="), "GLSL 330 core forbids uniform initializers");
        assert!(SAMPLE.contains("vec2 sample_uv = uv_rect.xy + uv * uv_rect.zw;"));
        assert!(SAMPLE.contains("fwidth(sample_uv)"));
        assert!(SAMPLE.contains("clamp(at, uv_min, uv_max)"));
    }

    #[test]
    fn glslang_validates_transformed_shaders_when_installed() {
        use std::io::Write;
        use std::process::{Command, Stdio};
        if Command::new("glslangValidator").arg("--version").output().is_err() {
            return;
        }
        for (src, crop) in [
            (include_str!("../../shaders/present_cauldron.frag"), "CauldronCrop"),
            (include_str!("../../shaders/present_chapter.frag"), "ChapterCrop"),
            (include_str!("../../shaders/present_hub.frag"), "HubCrop"),
            (include_str!("../../shaders/present_together.frag"), "HubCrop"),
        ] {
            let gl330 = vulkan_frag_to_gl330(src, crop);
            let mut child = Command::new("glslangValidator")
                .args(["-S", "frag", "--stdin"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("spawn glslangValidator");
            child.stdin.as_mut().unwrap().write_all(gl330.as_bytes()).unwrap();
            let output = child.wait_with_output().unwrap();
            assert!(
                output.status.success(),
                "glslangValidator failed for {crop}: {}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn headless_surfaceless_gl33_compiles_shaders_and_presents_all_layouts() {
        use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};

        type EglDisplay = *mut c_void;
        type EglContext = *mut c_void;
        type EglSurface = *mut c_void;
        type EglConfig = *mut c_void;

        const RTLD_LAZY: c_int = 1;
        const EGL_PLATFORM_SURFACELESS_MESA: c_uint = 0x31DD;
        const EGL_OPENGL_API: c_uint = 0x30A2;
        const EGL_NONE: c_int = 0x3038;
        const EGL_SURFACE_TYPE: c_int = 0x3033;
        const EGL_PBUFFER_BIT: c_int = 0x0001;
        const EGL_RENDERABLE_TYPE: c_int = 0x3040;
        const EGL_OPENGL_BIT: c_int = 0x0008;
        const EGL_CONTEXT_MAJOR_VERSION: c_int = 0x3098;
        const EGL_CONTEXT_MINOR_VERSION: c_int = 0x30FB;
        const EGL_CONTEXT_OPENGL_PROFILE_MASK: c_int = 0x30FD;
        const EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT: c_int = 0x00000001;

        unsafe extern "C" {
            fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
            fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        }

        let lib = unsafe { dlopen(c"libEGL.so.1".as_ptr(), RTLD_LAZY) };
        if lib.is_null() {
            return;
        }

        unsafe {
            let get_proc: extern "C" fn(*const c_char) -> *const c_void = {
                let p = dlsym(lib, c"eglGetProcAddress".as_ptr());
                if p.is_null() {
                    return;
                }
                std::mem::transmute(p)
            };
            let egl_initialize: extern "C" fn(EglDisplay, *mut c_int, *mut c_int) -> c_uint = {
                let p = dlsym(lib, c"eglInitialize".as_ptr());
                if p.is_null() {
                    return;
                }
                std::mem::transmute(p)
            };
            let egl_terminate: extern "C" fn(EglDisplay) -> c_uint = {
                let p = dlsym(lib, c"eglTerminate".as_ptr());
                if p.is_null() {
                    return;
                }
                std::mem::transmute(p)
            };
            let egl_bind_api: extern "C" fn(c_uint) -> c_uint = {
                let p = dlsym(lib, c"eglBindAPI".as_ptr());
                if p.is_null() {
                    return;
                }
                std::mem::transmute(p)
            };
            let egl_choose_config: extern "C" fn(EglDisplay, *const c_int, *mut EglConfig, c_int, *mut c_int) -> c_uint = {
                let p = dlsym(lib, c"eglChooseConfig".as_ptr());
                if p.is_null() {
                    return;
                }
                std::mem::transmute(p)
            };
            let egl_create_context: extern "C" fn(EglDisplay, EglConfig, EglContext, *const c_int) -> EglContext = {
                let p = dlsym(lib, c"eglCreateContext".as_ptr());
                if p.is_null() {
                    return;
                }
                std::mem::transmute(p)
            };
            let egl_destroy_context: extern "C" fn(EglDisplay, EglContext) -> c_uint = {
                let p = dlsym(lib, c"eglDestroyContext".as_ptr());
                if p.is_null() {
                    return;
                }
                std::mem::transmute(p)
            };
            let egl_make_current: extern "C" fn(EglDisplay, EglSurface, EglSurface, EglContext) -> c_uint = {
                let p = dlsym(lib, c"eglMakeCurrent".as_ptr());
                if p.is_null() {
                    return;
                }
                std::mem::transmute(p)
            };
            let egl_get_platform_display_ext_ptr = get_proc(c"eglGetPlatformDisplayEXT".as_ptr());
            if egl_get_platform_display_ext_ptr.is_null() {
                return;
            }
            let egl_get_platform_display_ext: extern "C" fn(c_uint, *mut c_void, *const c_int) -> EglDisplay =
                std::mem::transmute(egl_get_platform_display_ext_ptr);

            let dpy = egl_get_platform_display_ext(EGL_PLATFORM_SURFACELESS_MESA, std::ptr::null_mut(), std::ptr::null());
            if dpy.is_null() || egl_initialize(dpy, std::ptr::null_mut(), std::ptr::null_mut()) == 0 {
                return;
            }
            if egl_bind_api(EGL_OPENGL_API) == 0 {
                egl_terminate(dpy);
                return;
            }
            let cfg_attrs = [
                EGL_SURFACE_TYPE,
                EGL_PBUFFER_BIT,
                EGL_RENDERABLE_TYPE,
                EGL_OPENGL_BIT,
                EGL_NONE,
            ];
            let mut cfg: EglConfig = std::ptr::null_mut();
            let mut n_cfg: c_int = 0;
            if egl_choose_config(dpy, cfg_attrs.as_ptr(), &mut cfg, 1, &mut n_cfg) == 0 || n_cfg == 0 {
                eprintln!("skipping headless EGL test: eglChooseConfig returned n_cfg={n_cfg}");
                egl_terminate(dpy);
                return;
            }
            let ctx_attrs = [
                EGL_CONTEXT_MAJOR_VERSION,
                3,
                EGL_CONTEXT_MINOR_VERSION,
                3,
                EGL_CONTEXT_OPENGL_PROFILE_MASK,
                EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT,
                EGL_NONE,
            ];
            let ctx = egl_create_context(dpy, cfg, std::ptr::null_mut(), ctx_attrs.as_ptr());
            if ctx.is_null() || egl_make_current(dpy, std::ptr::null_mut(), std::ptr::null_mut(), ctx) == 0 {
                if !ctx.is_null() {
                    egl_destroy_context(dpy, ctx);
                }
                egl_terminate(dpy);
                return;
            }

            let loader = |name: &str| {
                let cname = CString::new(name).unwrap();
                let addr = get_proc(cname.as_ptr());
                if !addr.is_null() {
                    return addr;
                }
                let raw = CStr::from_bytes_with_nul(cname.as_bytes_with_nul()).unwrap();
                dlsym(lib, raw.as_ptr())
            };

            let gl = glow::Context::from_loader_function(loader);
            let ver = gl.get_parameter_string(glow::VERSION);
            let ren = gl.get_parameter_string(glow::RENDERER);
            eprintln!("headless EGL OpenGL context: {ver} on {ren}");
            let win = (1280u32, 720u32);
            let fbo = gl.create_framebuffer().unwrap();
            let rbo_tex = gl.create_texture().unwrap();
            gl.bind_texture(glow::TEXTURE_2D, Some(rbo_tex));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                win.0 as i32,
                win.1 as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(rbo_tex), 0);
            assert_eq!(gl.check_framebuffer_status(glow::FRAMEBUFFER), glow::FRAMEBUFFER_COMPLETE);

            let mut presenter = GlPresenter::new(loader, win).expect("GlPresenter::new must link all shaders");
            // Drain any pre-existing error state before testing draws.
            while gl.get_error() != glow::NO_ERROR {}

            // Verify every expected uniform resolved on each shader program.
            for name in ["screen", "mode", "uv_rect"] {
                assert!(gl.get_uniform_location(presenter.program, name).is_some(), "missing program uniform {name}");
                assert!(gl.get_uniform_location(presenter.stereo_program, name).is_some(), "missing stereo uniform {name}");
            }
            for name in [
                "top_screen", "bot_screen", "crop.top_area", "crop.top_bounds",
                "crop.bot_area", "crop.bot_bounds", "crop.cursor_x", "crop.cursor_opacity",
                "crop.hud_visible", "crop.mode",
            ] {
                assert!(gl.get_uniform_location(presenter.cauldron_program, name).is_some(), "missing cauldron uniform {name}");
            }
            for name in [
                "top_screen", "bot_screen", "crop.top_area", "crop.top_bounds",
                "crop.bot_area", "crop.bot_bounds", "crop.title_right", "crop.mode",
            ] {
                assert!(gl.get_uniform_location(presenter.chapter_program, name).is_some(), "missing chapter uniform {name}");
            }
            for name in [
                "top_screen", "bot_screen", "crop.top_area", "crop.top_bounds",
                "crop.bot_area", "crop.bot_bounds", "crop.pad0", "crop.pad1",
                "crop.layout_kind", "crop.mode",
            ] {
                assert!(gl.get_uniform_location(presenter.hub_program, name).is_some(), "missing hub uniform {name}");
            }
            for name in [
                "top_screen", "bot_screen", "crop.top_area", "crop.top_bounds",
                "crop.bot_area", "crop.bot_bounds", "crop.pad0", "crop.pad1",
                "crop.mode",
            ] {
                assert!(gl.get_uniform_location(presenter.together_program, name).is_some(), "missing together uniform {name}");
            }

            let top_pixels = vec![160u8; 400 * 240 * 4];
            let bot_pixels = vec![96u8; 320 * 240 * 4];
            let right_pixels = vec![128u8; 400 * 240 * 4];
            let top = ScreenImage { width: 400, height: 240, pixels: &top_pixels, gpu: None };
            let bot = ScreenImage { width: 320, height: 240, pixels: &bot_pixels, gpu: None };
            let right = ScreenImage { width: 400, height: 240, pixels: &right_pixels, gpu: None };
            let empty = ScreenImage { width: 0, height: 0, pixels: &[], gpu: None };
            let overlay = Overlay::default();

            presenter.set_safe_area(0.85);
            let (_, _, safe_w, safe_h) = presenter.safe_rect();
            assert!(safe_w < win.0 && safe_h < win.1);

            for layout_mode in [
                ScreenLayout::Stacked,
                ScreenLayout::FuseSplitDeck,
                ScreenLayout::FiendsCauldron,
                ScreenLayout::ChapterSelect,
                ScreenLayout::ModeSelect,
                ScreenLayout::SoloHub,
                ScreenLayout::FileSelect,
                ScreenLayout::WeaponSelect,
                ScreenLayout::Pause,
                ScreenLayout::Together,
                ScreenLayout::NewFileProfile,
            ] {
                presenter.set_layout(layout_mode);
                presenter.set_cauldron_state(210.0, 0.85, 1 | (0x201010 << 8));
                presenter.set_chapter_state(290.0);
                presenter.set_weapon_state(3);
                presenter.set_pause_state(3);
                presenter.set_profile_state(2);
                for filter in [ScreenFilter::Smooth, ScreenFilter::Pixels, ScreenFilter::Sharp] {
                    presenter.set_scaling(filter, false);
                    presenter.present(
                        ScreenImage { ..top },
                        ScreenImage { ..bot },
                        ScreenImage { ..empty },
                        &overlay,
                    ).unwrap();
                    assert_eq!(gl.get_error(), glow::NO_ERROR, "GL error in {layout_mode:?} / {filter:?}");
                }
            }

            // Exercise WeaponSelect & Pause sub-states and Cauldron launch state
            presenter.set_layout(ScreenLayout::WeaponSelect);
            for sub in [1, 2, 3, 4] {
                presenter.set_weapon_state(sub);
                presenter.present(ScreenImage { ..top }, ScreenImage { ..bot }, ScreenImage { ..empty }, &overlay).unwrap();
                assert_eq!(gl.get_error(), glow::NO_ERROR);
            }
            presenter.set_layout(ScreenLayout::Pause);
            for sub in [1, 3, 5, 9] {
                presenter.set_pause_state(sub);
                presenter.present(ScreenImage { ..top }, ScreenImage { ..bot }, ScreenImage { ..empty }, &overlay).unwrap();
                assert_eq!(gl.get_error(), glow::NO_ERROR);
            }
            presenter.set_layout(ScreenLayout::Together);
            for sub in 0..=11 {
                presenter.set_together_state(sub, 0);
                presenter.present(ScreenImage { ..top }, ScreenImage { ..bot }, ScreenImage { ..empty }, &overlay).unwrap();
                assert_eq!(gl.get_error(), glow::NO_ERROR);
            }
            presenter.set_together_state(10, 1);
            presenter.present(ScreenImage { ..top }, ScreenImage { ..bot }, ScreenImage { ..empty }, &overlay).unwrap();
            assert_eq!(gl.get_error(), glow::NO_ERROR);
            presenter.set_layout(ScreenLayout::NewFileProfile);
            for sub in [1, 2, 3] {
                presenter.set_profile_state(sub);
                presenter.present(ScreenImage { ..top }, ScreenImage { ..bot }, ScreenImage { ..empty }, &overlay).unwrap();
                assert_eq!(gl.get_error(), glow::NO_ERROR);
            }
            presenter.set_layout(ScreenLayout::FiendsCauldron);
            presenter.set_cauldron_state(160.0, 0.48, 0);
            presenter.present(ScreenImage { ..top }, ScreenImage { ..bot }, ScreenImage { ..empty }, &overlay).unwrap();
            assert_eq!(gl.get_error(), glow::NO_ERROR);

            // Safe area keeps outer overscan border black while inner stage draws non-black
            let mut border_px = [0u8; 4];
            gl.read_pixels(2, 2, 1, 1, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut border_px)));
            assert_eq!(&border_px[..3], &[0, 0, 0], "expected black overscan border, got {border_px:?}");
            let mut center_px = [0u8; 4];
            gl.read_pixels((win.0 / 2) as i32, (win.1 / 2) as i32, 1, 1, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut center_px)));
            assert!(center_px[0] > 0 || center_px[1] > 0 || center_px[2] > 0, "expected rendered stage at center");

            // FuseSplitDeck: verify obsidian backdrop AND that sub-crop uv_rect clamping prevents bleeding
            // across row 211 (top=red rows 0..211, guard=green row 211, banner=blue rows 212..240)
            let mut seam_top = vec![0u8; 400 * 240 * 4];
            for y in 0..240usize {
                let rgb = if y < 211 { [255, 0, 0, 255] } else if y == 211 { [0, 255, 0, 255] } else { [0, 0, 255, 255] };
                for x in 0..400usize {
                    let i = (y * 400 + x) * 4;
                    seam_top[i..i + 4].copy_from_slice(&rgb);
                }
            }
            presenter.set_safe_area(1.0);
            presenter.set_layout(ScreenLayout::FuseSplitDeck);
            presenter.set_scaling(ScreenFilter::Smooth, false);
            presenter.set_stereo(Stereo::default());
            presenter.present(
                ScreenImage { width: 400, height: 240, pixels: &seam_top, gpu: None },
                ScreenImage { ..bot },
                ScreenImage { ..empty },
                &overlay,
            ).unwrap();
            assert_eq!(gl.get_error(), glow::NO_ERROR);

            let slices = place_slices(win.0, win.1, ScreenLayout::FuseSplitDeck, super::super::TOP_WIDTH, false, Stereo::default(), false);
            // Sample just inside bottom edge of L1 (should be pure red, zero green bleed from row 211)
            let l1 = slices[0].viewport;
            let l1_x = (l1.x + l1.width * 0.5) as i32;
            let l1_y_gl = win.1 as i32 - (l1.y + l1.height) as i32 + 1;
            let mut l1_px = [0u8; 4];
            gl.read_pixels(l1_x, l1_y_gl, 1, 1, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut l1_px)));
            assert!(l1_px[0] > 200 && l1_px[1] < 5 && l1_px[2] < 5, "L1 leaked across seam: {l1_px:?}");

            // Sample just inside top edge of R0 (should be pure blue, zero green bleed from row 211)
            let r0 = slices[1].viewport;
            let r0_x = (r0.x + r0.width * 0.5) as i32;
            let r0_y_gl = win.1 as i32 - r0.y as i32 - 2;
            let mut r0_px = [0u8; 4];
            gl.read_pixels(r0_x, r0_y_gl, 1, 1, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut r0_px)));
            assert!(r0_px[2] > 200 && r0_px[1] < 5 && r0_px[0] < 5, "R0 leaked across seam: {r0_px:?}");

            // Backdrop pixel at (20, 20) from bottom-left is inside obsidian canvas
            let mut px = [0u8; 4];
            gl.read_pixels(20, 20, 1, 1, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut px)));
            assert!(px[0] > 0 || px[1] > 0 || px[2] > 0, "expected obsidian FuseSplitDeck backdrop, got {px:?}");

            // Exercise stereo anaglyph on FuseSplitDeck
            presenter.set_stereo(Stereo { mode: StereoMode::Anaglyph, swap: false });
            presenter.present(
                ScreenImage { ..top },
                ScreenImage { ..bot },
                ScreenImage { ..right },
                &overlay,
            ).unwrap();
            assert_eq!(gl.get_error(), glow::NO_ERROR);

            // Guard check: empty screens must not error or divide by zero
            presenter.set_layout(ScreenLayout::FiendsCauldron);
            presenter.present(
                ScreenImage { ..empty },
                ScreenImage { ..empty },
                ScreenImage { ..empty },
                &overlay,
            ).unwrap();
            assert_eq!(gl.get_error(), glow::NO_ERROR);

            // Optional real-frame Together shader visual QA dump when `KIU_TOGETHER_QA_DIR` is set.
            if let Ok(qa_dir) = std::env::var("KIU_TOGETHER_QA_DIR") {
                let out_dir = std::path::Path::new("/tmp/kiu-together-live");
                let _ = std::fs::create_dir_all(out_dir);
                presenter.set_safe_area(1.0);
                presenter.set_layout(ScreenLayout::Together);
                presenter.set_scaling(ScreenFilter::Smooth, false);
                let cases: &[(&str, u8, u8, &str)] = &[
                    ("02_nearby_menu", 0, 0, "00_root.png"),
                    ("01c_together_root_stats", 0, 0, "00b_stats.png"),
                    ("10a_connlist_populated", 1, 0, "01_connlist.png"),
                    ("10b_joiner_lobby", 1, 0, "01b_modal_join.png"),
                    ("03b_create_step2", 2, 0, "02_mode_lvd.png"),
                    ("02_mode_ffa", 2, 0, "02b_mode_ffa.png"),
                    ("07f_ffa_lobby", 2, 0, "02b_modal_players.png"),
                    ("06b_host_lobby_1960", 3, 0, "03_lobby.png"),
                    ("03b_lobby_open", 3, 4, "03b_lobby_open.png"),
                    ("01f2_gear_set_menu", 4, 0, "04_gear_sets.png"),
                    ("04b_gear_sets_open", 4, 4, "04b_gear_sets_open.png"),
                    ("08a_players_screen", 5, 0, "05_players.png"),
                    ("08b_rules_stage_art", 6, 0, "06_rules.png"),
                    ("09a_move_out_2020", 7, 0, "07_practice.png"),
                    ("12_postmatch_7050", 8, 0, "08_podium.png"),
                    ("12_postmatch_7650", 9, 0, "09_bonus.png"),
                    ("09f_match_hud_3050", 10, 0, "10_match_hud.png"),
                    ("phase_a_timeup", 10, 0, "phase_a_timeup.png"),
                    ("phase_b_podium", 8, 0, "phase_b_podium.png"),
                    ("phase_c_bonus", 9, 0, "phase_c_bonus.png"),
                    ("phase_d_results", 11, 0, "phase_d_results.png"),
                    ("phase_d_exit", 11, 0, "phase_d_exit.png"),
                ];
                let load_rgba = |path: String| -> Option<(u32, u32, Vec<u8>)> {
                    let file = std::fs::File::open(path).ok()?;
                    let mut dec = png::Decoder::new(std::io::BufReader::new(file));
                    dec.set_transformations(png::Transformations::ALPHA | png::Transformations::EXPAND);
                    let mut reader = dec.read_info().ok()?;
                    let mut buf = vec![0u8; reader.output_buffer_size()?];
                    let info = reader.next_frame(&mut buf).ok()?;
                    buf.truncate(info.buffer_size());
                    let rgba = match info.color_type {
                        png::ColorType::Rgba => buf,
                        png::ColorType::Rgb => buf.chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
                        _ => return None,
                    };
                    Some((info.width, info.height, rgba))
                };
                for &(stem, sub, flags, out_name) in cases {
                    let Some((tw, th, tpx)) = load_rgba(format!("{qa_dir}/{stem}_top.png")) else { continue };
                    let Some((bw, bh, bpx)) = load_rgba(format!("{qa_dir}/{stem}_bot.png")) else { continue };
                    presenter.set_together_state(sub, flags);
                    presenter.present(
                        ScreenImage { width: tw, height: th, pixels: &tpx, gpu: None },
                        ScreenImage { width: bw, height: bh, pixels: &bpx, gpu: None },
                        ScreenImage { ..empty },
                        &overlay,
                    ).unwrap();
                    assert_eq!(gl.get_error(), glow::NO_ERROR);
                    let mut out_px = vec![0u8; (win.0 * win.1 * 4) as usize];
                    gl.read_pixels(0, 0, win.0 as i32, win.1 as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut out_px)));
                    // Flip vertically from GL bottom-left origin to top-left PNG rows
                    let stride = (win.0 * 4) as usize;
                    let mut flipped = vec![0u8; out_px.len()];
                    for y in 0..win.1 as usize {
                        let src_y = win.1 as usize - 1 - y;
                        flipped[y * stride..(y + 1) * stride].copy_from_slice(&out_px[src_y * stride..(src_y + 1) * stride]);
                    }
                    let f = std::fs::File::create(out_dir.join(out_name)).unwrap();
                    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), win.0, win.1);
                    enc.set_color(png::ColorType::Rgba);
                    enc.set_depth(png::BitDepth::Eight);
                    let mut writer = enc.write_header().unwrap();
                    writer.write_image_data(&flipped).unwrap();
                }
            }

            drop(presenter);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.delete_framebuffer(fbo);
            gl.delete_texture(rbo_tex);
            egl_make_current(dpy, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
            egl_destroy_context(dpy, ctx);
            egl_terminate(dpy);
        }
    }
}
